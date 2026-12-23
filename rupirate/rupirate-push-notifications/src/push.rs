use std::collections::HashMap;
use std::sync::Arc;

use crate::error::{ProviderKind, PushError, Result};
use crate::message::PushMessage;
use crate::providers::{DeliveryReceipt, PushProvider};
use crate::target::{PushTarget, MAX_TARGETS};

/// The outcome for one target of a multi-target send. Sends are
/// per-target: one dead token never blocks the rest, and every
/// outcome names its target by identity so the caller can prune.
#[derive(Debug)]
pub struct TargetOutcome {
    /// The target identity. Safe to log.
    pub target_identity: String,
    /// The provider that handled it.
    pub provider: ProviderKind,
    /// The receipt, or the error that target produced.
    pub result: Result<DeliveryReceipt>,
}

impl TargetOutcome {
    /// Whether this target should be pruned from the store.
    #[must_use]
    pub fn should_prune(&self) -> bool {
        matches!(&self.result, Err(error) if error.should_prune())
    }
}

/// The push service: the configured drivers behind one send API.
///
/// Register [`PushServiceProvider`](crate::PushServiceProvider) and
/// resolve this from the container, or build one directly with
/// [`Push::new`] and [`Push::with_provider`]. A target whose
/// provider has no driver is an error naming the provider, never a
/// silent skip.
#[derive(Default)]
pub struct Push {
    providers: HashMap<ProviderKind, Arc<dyn PushProvider>>,
}

impl std::fmt::Debug for Push {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut kinds: Vec<&str> = self.providers.keys().map(|kind| kind.name()).collect();
        kinds.sort_unstable();
        f.debug_struct("Push").field("providers", &kinds).finish()
    }
}

impl Push {
    /// A service with no drivers yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a driver. One driver per provider; adding a second for
    /// the same provider replaces the first.
    #[must_use]
    pub fn with_provider(mut self, provider: Arc<dyn PushProvider>) -> Self {
        self.providers.insert(provider.kind(), provider);
        self
    }

    /// Which providers have drivers configured.
    #[must_use]
    pub fn configured_providers(&self) -> Vec<ProviderKind> {
        let mut kinds: Vec<ProviderKind> = self.providers.keys().copied().collect();
        kinds.sort_by_key(|kind| kind.name());
        kinds
    }

    /// Whether a driver is configured for this provider.
    #[must_use]
    pub fn has_provider(&self, kind: ProviderKind) -> bool {
        self.providers.contains_key(&kind)
    }

    /// Send one message to one target.
    ///
    /// # Errors
    ///
    /// [`PushError::ProviderNotConfigured`] when no driver covers
    /// the target, otherwise the driver's error.
    pub async fn send(
        &self,
        target: &PushTarget,
        message: &PushMessage,
    ) -> Result<DeliveryReceipt> {
        let provider =
            self.providers
                .get(&target.provider())
                .ok_or(PushError::ProviderNotConfigured {
                    provider: target.provider(),
                })?;
        provider.send(target, message).await
    }

    /// Send one message to many targets, in order, collecting one
    /// outcome per target. At most [`MAX_TARGETS`] targets; the
    /// message is validated once before anything is sent.
    ///
    /// Sends are sequential: push providers rate-limit per project,
    /// and a bounded, predictable rate beats a burst that earns a
    /// quota refusal for the whole batch. For large audiences,
    /// chunk targets across queue jobs.
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] for an invalid message or too
    /// many targets, before anything is sent. Per-target failures
    /// are outcomes, not errors of the whole send.
    pub async fn send_many(
        &self,
        targets: &[PushTarget],
        message: &PushMessage,
    ) -> Result<Vec<TargetOutcome>> {
        message.validate()?;
        if targets.len() > MAX_TARGETS {
            return Err(PushError::invalid(format!(
                "one send carries at most {MAX_TARGETS} targets; chunk the audience across queue jobs"
            )));
        }
        let mut outcomes = Vec::with_capacity(targets.len());
        for target in targets {
            let result = self.send(target, message).await;
            outcomes.push(TargetOutcome {
                target_identity: target.identity(),
                provider: target.provider(),
                result,
            });
        }
        Ok(outcomes)
    }
}

/// A recording provider for tests: it accepts every message and
/// records what it was asked to send, per provider kind. Use it to
/// test application code without provider credentials.
pub struct PushProviderFake {
    kind: ProviderKind,
    sent: std::sync::Mutex<Vec<(PushTarget, PushMessage)>>,
    failure: std::sync::Mutex<Option<PushError>>,
}

impl PushProviderFake {
    /// A fake for one provider kind.
    #[must_use]
    pub fn new(kind: ProviderKind) -> Self {
        Self {
            kind,
            sent: std::sync::Mutex::new(Vec::new()),
            failure: std::sync::Mutex::new(None),
        }
    }

    /// Make every send fail with this error, such as a
    /// [`PushError::Gone`] to test pruning.
    pub fn fail_with(&self, error: PushError) {
        *self.failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
    }

    /// Everything the fake was asked to send, in order.
    #[must_use]
    pub fn sent(&self) -> Vec<(PushTarget, PushMessage)> {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl PushProvider for PushProviderFake {
    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn send<'a>(
        &'a self,
        target: &'a PushTarget,
        message: &'a PushMessage,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<DeliveryReceipt>> + Send + 'a>>
    {
        Box::pin(async move {
            self.sent
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((target.clone(), message.clone()));
            if let Some(error) = self
                .failure
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
            {
                return Err(error);
            }
            Ok(DeliveryReceipt {
                provider: self.kind,
                message_id: Some("fake-message".to_string()),
                target_identity: target.identity(),
            })
        })
    }
}
