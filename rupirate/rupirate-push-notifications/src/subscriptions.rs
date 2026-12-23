use std::collections::HashMap;
use std::sync::Mutex;

use crate::error::{PushError, Result};
use crate::message::PushMessage;
use crate::push::{Push, TargetOutcome};
use crate::target::PushTarget;

/// The most targets one owner may register. A person has a handful
/// of devices; a registration endpoint without a cap is a storage
/// and send-amplification hole.
pub const MAX_TARGETS_PER_OWNER: usize = 32;

/// Where subscriptions live. The bundled implementation is
/// in-memory; an application with a database implements this trait
/// over its own table (owner id, provider, token or subscription
/// JSON, identity for dedupe) and hands it to
/// [`Subscriptions::with_store`].
///
/// Targets contain device tokens and subscription keys. Store them
/// as credentials: not in logs, and encrypted at rest if your
/// threat model asks for it.
pub trait SubscriptionStore: Send + Sync {
    /// Every target registered for an owner.
    fn targets_for(&self, owner: &str) -> Vec<PushTarget>;
    /// Register a target for an owner, replacing any existing
    /// target with the same identity.
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] when the owner is at the
    /// per-owner cap.
    fn register(&self, owner: &str, target: PushTarget) -> Result<()>;
    /// Remove one target by identity. Returns whether it existed.
    fn remove(&self, owner: &str, identity: &str) -> bool;
    /// Remove every target for an owner, such as on account
    /// deletion. Returns how many were removed.
    fn remove_all(&self, owner: &str) -> usize;
}

/// The in-memory store: right for tests and single-process
/// applications, wrong for anything that restarts or scales out.
#[derive(Default)]
pub struct InMemorySubscriptions {
    owners: Mutex<HashMap<String, Vec<PushTarget>>>,
}

impl InMemorySubscriptions {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl SubscriptionStore for InMemorySubscriptions {
    fn targets_for(&self, owner: &str) -> Vec<PushTarget> {
        self.owners
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(owner)
            .cloned()
            .unwrap_or_default()
    }

    fn register(&self, owner: &str, target: PushTarget) -> Result<()> {
        target.validate()?;
        let mut owners = self.owners.lock().unwrap_or_else(|e| e.into_inner());
        let targets = owners.entry(owner.to_string()).or_default();
        let identity = target.identity();
        if let Some(existing) = targets
            .iter_mut()
            .find(|existing| existing.identity() == identity)
        {
            *existing = target;
            return Ok(());
        }
        if targets.len() >= MAX_TARGETS_PER_OWNER {
            return Err(PushError::invalid(format!(
                "an owner may register at most {MAX_TARGETS_PER_OWNER} push targets"
            )));
        }
        targets.push(target);
        Ok(())
    }

    fn remove(&self, owner: &str, identity: &str) -> bool {
        let mut owners = self.owners.lock().unwrap_or_else(|e| e.into_inner());
        match owners.get_mut(owner) {
            Some(targets) => {
                let before = targets.len();
                targets.retain(|target| target.identity() != identity);
                targets.len() != before
            }
            None => false,
        }
    }

    fn remove_all(&self, owner: &str) -> usize {
        self.owners
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(owner)
            .map(|targets| targets.len())
            .unwrap_or(0)
    }
}

/// Subscription management over a store, with delivery that prunes
/// dead targets as providers report them.
///
/// This is the piece that keeps token lists honest: register on
/// login or subscription, deliver through here, and targets the
/// provider calls gone are removed instead of failing every future
/// send.
pub struct Subscriptions {
    store: std::sync::Arc<dyn SubscriptionStore>,
}

impl Default for Subscriptions {
    fn default() -> Self {
        Self::new()
    }
}

impl Subscriptions {
    /// A registry over the in-memory store.
    #[must_use]
    pub fn new() -> Self {
        Self {
            store: std::sync::Arc::new(InMemorySubscriptions::new()),
        }
    }

    /// A registry over your own store.
    #[must_use]
    pub fn with_store(store: std::sync::Arc<dyn SubscriptionStore>) -> Self {
        Self { store }
    }

    /// Register a target for an owner, deduplicated by identity
    /// and capped per owner.
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] for a malformed target or an
    /// owner at the cap.
    pub fn register(&self, owner: &str, target: PushTarget) -> Result<()> {
        check_owner(owner)?;
        self.store.register(owner, target)
    }

    /// The targets registered for an owner.
    #[must_use]
    pub fn targets_for(&self, owner: &str) -> Vec<PushTarget> {
        self.store.targets_for(owner)
    }

    /// Remove one target by identity, such as on logout.
    pub fn remove(&self, owner: &str, identity: &str) -> bool {
        self.store.remove(owner, identity)
    }

    /// Remove every target for an owner, such as on account
    /// deletion.
    pub fn remove_all(&self, owner: &str) -> usize {
        self.store.remove_all(owner)
    }

    /// Prune the targets a batch of outcomes reported as gone.
    /// Returns how many were removed.
    pub fn prune(&self, owner: &str, outcomes: &[TargetOutcome]) -> usize {
        outcomes
            .iter()
            .filter(|outcome| outcome.should_prune())
            .filter(|outcome| self.store.remove(owner, &outcome.target_identity))
            .count()
    }

    /// Send a message to every target an owner has registered,
    /// pruning dead targets as they are reported. An owner with no
    /// targets is an empty outcome list, not an error: not having
    /// the app installed is normal.
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] for an invalid message,
    /// before anything is sent.
    pub async fn deliver(
        &self,
        push: &Push,
        owner: &str,
        message: &PushMessage,
    ) -> Result<Vec<TargetOutcome>> {
        let targets = self.store.targets_for(owner);
        let outcomes = push.send_many(&targets, message).await?;
        self.prune(owner, &outcomes);
        Ok(outcomes)
    }
}

fn check_owner(owner: &str) -> Result<()> {
    if owner.is_empty() || owner.len() > 256 || owner.chars().any(char::is_control) {
        return Err(PushError::invalid(
            "the subscription owner id must be 1 to 256 characters without control characters",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poisoned_store_lock_recovers_instead_of_panicking() {
        let store = InMemorySubscriptions::new();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = store.owners.lock().unwrap();
            panic!("poison the lock");
        }));
        assert!(store.targets_for("owner").is_empty());
        assert_eq!(store.remove_all("owner"), 0);
    }
}
