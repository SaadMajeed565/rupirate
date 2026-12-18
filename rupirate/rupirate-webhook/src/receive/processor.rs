use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use super::stored::StoredWebhook;
use crate::scheme::valid_event_name;

/// What runs when a verified delivery arrives. Implement this for
/// a processor with its own state, or register a closure with
/// [`Processors::on`].
///
/// Return `Err` to mark the delivery failed: the endpoint answers
/// 500 and the sender's retry reprocesses it. Processors must be
/// idempotent anyway; deduplication is best-effort across crashes.
pub trait WebhookProcessor: Send + Sync {
    fn process(
        &self,
        webhook: StoredWebhook,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;
}

struct FnProcessor<F>(F);

impl<F, Fut> WebhookProcessor for FnProcessor<F>
where
    F: Fn(StoredWebhook) -> Fut + Send + Sync,
    Fut: Future<Output = Result<(), String>> + Send + 'static,
{
    fn process(
        &self,
        webhook: StoredWebhook,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> {
        Box::pin((self.0)(webhook))
    }
}

/// The most event processors one registry holds.
pub const MAX_PROCESSORS: usize = 1024;

/// The processor registry: one processor per event name, plus an
/// optional fallback for everything else. Registration is through
/// `&self`, so an application can register processors on the
/// injected receiver during boot.
#[derive(Default)]
pub struct Processors {
    by_event: Mutex<HashMap<String, Arc<dyn WebhookProcessor>>>,
    fallback: Mutex<Option<Arc<dyn WebhookProcessor>>>,
}

impl Processors {
    pub fn new() -> Self {
        Self::default()
    }

    /// Process `event` deliveries with this closure.
    pub fn on<F, Fut>(&self, event: impl Into<String>, processor: F)
    where
        F: Fn(StoredWebhook) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        self.on_processor(event, Arc::new(FnProcessor(processor)));
    }

    /// Process `event` deliveries with a processor object. An
    /// event name that could never arrive (empty, over 128
    /// characters, or outside letters, digits, dot, underscore,
    /// dash, colon) is ignored, as is a registration past
    /// [`MAX_PROCESSORS`] distinct events.
    pub fn on_processor(&self, event: impl Into<String>, processor: Arc<dyn WebhookProcessor>) {
        let event = event.into();
        let valid = valid_event_name(&event);
        if !valid {
            return;
        }
        if let Ok(mut by_event) = self.by_event.lock() {
            if by_event.len() < MAX_PROCESSORS || by_event.contains_key(&event) {
                by_event.insert(event, processor);
            }
        }
    }

    /// Process every delivery no event processor claimed.
    pub fn on_any<F, Fut>(&self, processor: F)
    where
        F: Fn(StoredWebhook) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        if let Ok(mut fallback) = self.fallback.lock() {
            *fallback = Some(Arc::new(FnProcessor(processor)));
        }
    }

    /// The processor for an event, or the fallback, or `None`.
    /// A delivery with no processor stays stored and pending, so
    /// registering a processor later and draining still runs it;
    /// it is never silently marked processed.
    pub fn processor_for(&self, event: Option<&str>) -> Option<Arc<dyn WebhookProcessor>> {
        if let Some(event) = event {
            if let Ok(by_event) = self.by_event.lock() {
                if let Some(processor) = by_event.get(event) {
                    return Some(Arc::clone(processor));
                }
            }
        }
        self.fallback
            .lock()
            .ok()
            .and_then(|fallback| fallback.clone())
    }
}
