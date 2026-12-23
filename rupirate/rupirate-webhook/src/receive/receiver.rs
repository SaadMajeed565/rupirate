use std::sync::Arc;
use std::time::Duration;

use super::processor::Processors;
use super::stored::{
    InMemoryWebhookStore, StoreOutcome, StoredWebhook, WebhookStatus, WebhookStore,
};
use super::validator::{DeliveryContext, HmacValidator, SignatureValidator};
use crate::error::WebhookError;
use crate::scheme::{now_seconds, valid_delivery_id, valid_event_name};
#[cfg(feature = "laravel")]
use crate::scheme::{EVENT_HEADER, ID_HEADER};
use crate::secret::SigningSecrets;

pub use crate::scheme::{DEFAULT_MAX_PAYLOAD_BYTES, HARD_MAX_PAYLOAD_BYTES};

/// How long a processing lease lasts before a duplicate may
/// reprocess a delivery whose processor seems to have crashed.
pub const PROCESSING_LEASE_SECONDS: i64 = 300;

type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// When processing runs relative to the HTTP response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProcessMode {
    /// Process before answering, bounded by the process timeout.
    /// A failure answers 500 so the sender retries.
    #[default]
    Inline,
    /// Store and answer 200 at once; the application drains
    /// pending deliveries with
    /// [`WebhookReceiver::process_pending`], typically from a
    /// queued job or scheduler. The response never waits on
    /// processing.
    Deferred,
}

/// One raw delivery as it arrived: payload bytes plus the headers
/// that matter. The HTTP handler builds this; tests and custom
/// routes can too. `Debug` shows shape only: the payload and
/// signature are never printed.
#[derive(Clone, Default)]
pub struct RawDelivery {
    pub payload: Vec<u8>,
    pub signature: Option<String>,
    pub id: Option<String>,
    pub event: Option<String>,
}

impl std::fmt::Debug for RawDelivery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawDelivery")
            .field("payload_bytes", &self.payload.len())
            .field("signature", &self.signature.as_ref().map(|_| "[redacted]"))
            .field("id", &self.id)
            .field("event", &self.event)
            .finish()
    }
}

impl RawDelivery {
    /// Build a delivery straight from the framework request: the
    /// exact raw body bytes plus the signature, id, and event
    /// headers, read for you.
    ///
    /// In a handler the framework has already read the body; in
    /// middleware this reads it first, under the route's body
    /// limit. The bytes are the ones the sender signed, never a
    /// re-serialized body. A multipart body has no raw bytes to
    /// verify and is refused, as is a body over the route limit.
    /// `signature_header` is the header your validator reads;
    /// [`WebhookReceiver::receive_request`] passes the configured
    /// one for you and is the usual entry point.
    ///
    /// Requires the `laravel` feature.
    ///
    /// # Errors
    ///
    /// [`WebhookError::MalformedPayload`] when the request has no
    /// raw body (including a multipart body), and
    /// [`WebhookError::PayloadTooLarge`] when the body is over
    /// the route's body limit (the reported limit is the hard
    /// cap; the route limit that refused it may be lower, and
    /// [`WebhookReceiver::receive_request`] reports the
    /// receiver's own cap instead).
    #[cfg(feature = "laravel")]
    pub async fn from_request(
        request: &mut laravel::http::Request,
        signature_header: &str,
    ) -> Result<Self, WebhookError> {
        let content_type = request.header("content-type").unwrap_or_default();
        let media_type = content_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if media_type == "multipart/form-data" {
            return Err(WebhookError::MalformedPayload);
        }
        request.load_input().await.map_err(|error| {
            if error.status().as_u16() == 413 {
                WebhookError::PayloadTooLarge {
                    limit: HARD_MAX_PAYLOAD_BYTES,
                }
            } else {
                WebhookError::MalformedPayload
            }
        })?;
        let payload = request
            .content()
            .map(|bytes| bytes.to_vec())
            .ok_or(WebhookError::MalformedPayload)?;
        Ok(Self {
            payload,
            signature: request.header(signature_header).map(str::to_owned),
            id: request.header(ID_HEADER).map(str::to_owned),
            event: request.header(EVENT_HEADER).map(str::to_owned),
        })
    }
}

/// What receiving a delivery did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub id: String,
    pub event: Option<String>,
    /// This id was already known. It may still have been
    /// reprocessed when the earlier attempt failed; check
    /// `processed`.
    pub duplicate: bool,
    /// Processing ran and succeeded during this call.
    pub processed: bool,
}

/// The entry point: verify, store, deduplicate, and process
/// incoming webhooks.
///
/// Order matters and is fixed: payload cap, signature
/// verification, JSON check, store, then process. Nothing is
/// stored or processed for a delivery that fails verification,
/// and a verified delivery is stored before processing, so it
/// survives a processor crash.
#[derive(Clone)]
pub struct WebhookReceiver {
    validator: Arc<dyn SignatureValidator>,
    store: Arc<dyn WebhookStore>,
    processors: Arc<Processors>,
    max_payload_bytes: usize,
    require_json: bool,
    mode: ProcessMode,
    process_timeout: Duration,
    clock: Clock,
}

impl Default for WebhookReceiver {
    fn default() -> Self {
        Self::new(SigningSecrets::new())
    }
}

impl WebhookReceiver {
    /// A receiver verifying with `secrets` (empty fails closed),
    /// the default in-memory store, inline processing, and a
    /// 256 KiB payload cap.
    pub fn new(secrets: SigningSecrets) -> Self {
        Self {
            validator: Arc::new(HmacValidator::new(secrets)),
            store: Arc::new(InMemoryWebhookStore::default()),
            processors: Arc::new(Processors::new()),
            max_payload_bytes: DEFAULT_MAX_PAYLOAD_BYTES,
            require_json: true,
            mode: ProcessMode::Inline,
            process_timeout: Duration::from_secs(25),
            clock: Arc::new(now_seconds),
        }
    }

    /// Verify with a custom [`SignatureValidator`].
    pub fn validator(mut self, validator: Arc<dyn SignatureValidator>) -> Self {
        self.validator = validator;
        self
    }

    /// Store deliveries in a custom [`WebhookStore`], for example
    /// one backed by your database.
    pub fn store(mut self, store: Arc<dyn WebhookStore>) -> Self {
        self.store = store;
        self
    }

    /// Keep this many deliveries in the default in-memory store.
    pub fn store_capacity(mut self, capacity: usize) -> Self {
        self.store = Arc::new(InMemoryWebhookStore::new(capacity));
        self
    }

    pub fn max_payload_bytes(mut self, bytes: usize) -> Self {
        self.max_payload_bytes = bytes;
        self
    }

    /// Require valid JSON payloads (the default). Turn it off for
    /// a sender that posts another format you parse yourself.
    pub fn require_json(mut self, require: bool) -> Self {
        self.require_json = require;
        self
    }

    pub fn mode(mut self, mode: ProcessMode) -> Self {
        self.mode = mode;
        self
    }

    /// How long inline processing may run before the delivery is
    /// marked failed and the sender is told to retry. Capped at
    /// 120 seconds so a response is never blocked unboundedly.
    pub fn process_timeout(mut self, timeout: Duration) -> Self {
        self.process_timeout = timeout.clamp(Duration::from_millis(1), Duration::from_secs(120));
        self
    }

    /// Read the time from `clock` (unix seconds). For tests.
    pub fn with_clock(mut self, clock: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    /// The processor registry. Register processors here, including
    /// on the injected receiver during application boot.
    pub fn processors(&self) -> Arc<Processors> {
        Arc::clone(&self.processors)
    }

    /// The store, for inspection and pruning.
    pub fn webhook_store(&self) -> Arc<dyn WebhookStore> {
        Arc::clone(&self.store)
    }

    /// The header the validator reads the signature from.
    pub fn signature_header(&self) -> &str {
        self.validator.header_name()
    }

    /// Receive one delivery. See the type docs for the order of
    /// checks; the error's `http_status` is what the endpoint
    /// answers.
    pub async fn receive(&self, delivery: RawDelivery) -> Result<Receipt, WebhookError> {
        let cap = self.max_payload_bytes.min(HARD_MAX_PAYLOAD_BYTES);
        if cap == 0 {
            return Err(WebhookError::invalid(
                "the max payload cap must be at least 1 byte",
            ));
        }
        if delivery.payload.len() > cap {
            return Err(WebhookError::PayloadTooLarge { limit: cap });
        }
        if delivery.payload.is_empty() {
            return Err(WebhookError::MalformedPayload);
        }
        // Id and event headers are only read when the validator
        // signs them. Otherwise they are attacker-controlled on a
        // captured delivery and must not steer deduplication or
        // routing; the signed payload supplies both instead.
        let trusted = self.validator.trusts_delivery_headers();
        let header_id = if trusted {
            delivery.id.as_deref().map(validate_id).transpose()?
        } else {
            None
        };
        let header_event = if trusted {
            delivery.event.as_deref().map(validate_event).transpose()?
        } else {
            None
        };
        let now = (self.clock)();
        let dedup_key = self.validator.validate(&DeliveryContext {
            payload: &delivery.payload,
            signature: delivery.signature.as_deref(),
            id: header_id.as_deref(),
            event: header_event.as_deref(),
            now,
        })?;

        let json = if self.require_json {
            Some(
                serde_json::from_slice::<serde_json::Value>(&delivery.payload)
                    .map_err(|_| WebhookError::MalformedPayload)?,
            )
        } else {
            serde_json::from_slice::<serde_json::Value>(&delivery.payload).ok()
        };

        let id = match header_id {
            Some(id) => id,
            None => match json
                .as_ref()
                .and_then(|value| value.get("id"))
                .and_then(|value| value.as_str())
            {
                Some(id) => validate_id(id)?,
                None => dedup_key,
            },
        };
        let event = match header_event {
            Some(event) => Some(event),
            None => json
                .as_ref()
                .and_then(|value| {
                    value
                        .get("type")
                        .or_else(|| value.get("event"))
                        .and_then(|value| value.as_str())
                })
                .and_then(|event| validate_event(event).ok()),
        };

        let stored = StoredWebhook {
            id: id.clone(),
            event: event.clone(),
            payload: delivery.payload,
            received_at: now,
            status: WebhookStatus::Pending,
            attempts: 0,
            last_error: None,
        };
        let duplicate = match self.store.store(stored)? {
            StoreOutcome::Stored => false,
            StoreOutcome::Duplicate(status) => {
                let reprocessable = match status {
                    WebhookStatus::Failed => true,
                    WebhookStatus::Processing { since } => {
                        now as i128 - since as i128 > PROCESSING_LEASE_SECONDS as i128
                    }
                    WebhookStatus::Pending | WebhookStatus::Processed => false,
                };
                if !reprocessable {
                    return Ok(Receipt {
                        id,
                        event,
                        duplicate: true,
                        processed: false,
                    });
                }
                true
            }
        };

        if self.mode == ProcessMode::Deferred {
            return Ok(Receipt {
                id,
                event,
                duplicate,
                processed: false,
            });
        }
        let processed = matches!(self.process_one(&id).await?, ProcessOutcome::Processed);
        Ok(Receipt {
            id,
            event,
            duplicate,
            processed,
        })
    }

    /// Receive one delivery straight from the framework request:
    /// the request-based path for your own endpoint.
    ///
    /// The exact raw body bytes and the signature, id, and event
    /// headers are read from `request` for you, then the delivery
    /// goes through [`WebhookReceiver::receive`] in the usual
    /// order: cap, verify, store, deduplicate, process. The
    /// signature is checked over the bytes the sender sent, never
    /// over a re-serialized body. In a handler the framework has
    /// already read the body; in middleware this reads it first,
    /// under the route's body limit. A multipart body has no raw
    /// bytes to verify and is refused.
    #[cfg(feature = "laravel")]
    pub async fn receive_request(
        &self,
        request: &mut laravel::http::Request,
    ) -> Result<Receipt, WebhookError> {
        let delivery = RawDelivery::from_request(request, self.signature_header())
            .await
            .map_err(|error| match error {
                // The route limit refused the body while it was
                // read; report this receiver's cap, the limit the
                // endpoint is configured with.
                WebhookError::PayloadTooLarge { .. } => WebhookError::PayloadTooLarge {
                    limit: self.max_payload_bytes.min(HARD_MAX_PAYLOAD_BYTES),
                },
                other => other,
            })?;
        self.receive(delivery).await
    }

    /// Process pending and failed deliveries, oldest first, at
    /// most `limit`. This is the deferred-mode drain; call it
    /// from a queued job or the scheduler. Returns how many
    /// processed successfully.
    pub async fn process_pending(&self, limit: usize) -> usize {
        let limit = limit.min(1000);
        let mut done = 0;
        for webhook in self
            .store
            .drainable(limit, (self.clock)(), PROCESSING_LEASE_SECONDS)
        {
            if matches!(
                self.process_one(&webhook.id).await,
                Ok(ProcessOutcome::Processed)
            ) {
                done += 1;
            }
        }
        done
    }

    async fn process_one(&self, id: &str) -> Result<ProcessOutcome, WebhookError> {
        let Some(existing) = self.store.get(id) else {
            return Ok(ProcessOutcome::AlreadyClaimed);
        };
        let Some(processor) = self.processors.processor_for(existing.event.as_deref()) else {
            // No processor: leave the delivery pending for a later
            // drain instead of silently marking it processed.
            return Ok(ProcessOutcome::NoProcessor);
        };
        let now = (self.clock)();
        let Some(webhook) = self.store.claim(id, now, PROCESSING_LEASE_SECONDS) else {
            return Ok(ProcessOutcome::AlreadyClaimed);
        };
        // The fencing token for this claim: a late outcome from
        // this attempt must not overwrite a reclaiming retry.
        let claim_attempts = webhook.attempts;
        let claim_since = match webhook.status {
            WebhookStatus::Processing { since } => since,
            _ => now,
        };
        // Spawned so a panicking processor marks the delivery failed
        // instead of taking the request down with it.
        let mut task = tokio::spawn(processor.process(webhook));
        let result = tokio::time::timeout(self.process_timeout, &mut task).await;
        match result {
            Ok(Ok(Ok(()))) => {
                self.store.update_claimed(
                    id,
                    claim_attempts,
                    claim_since,
                    WebhookStatus::Processed,
                    None,
                );
                Ok(ProcessOutcome::Processed)
            }
            Ok(Ok(Err(message))) => {
                let message = clean_error(&message);
                self.store.update_claimed(
                    id,
                    claim_attempts,
                    claim_since,
                    WebhookStatus::Failed,
                    Some(message.clone()),
                );
                Err(WebhookError::ProcessingFailed(message))
            }
            Ok(Err(_join_error)) => {
                let message = "processing panicked".to_owned();
                self.store.update_claimed(
                    id,
                    claim_attempts,
                    claim_since,
                    WebhookStatus::Failed,
                    Some(message.clone()),
                );
                Err(WebhookError::ProcessingFailed(message))
            }
            Err(_) => {
                // Abort, do not detach: a processor that keeps
                // running after its timeout could apply its side
                // effects and then be retried into applying them
                // again.
                task.abort();
                // Give the aborted task a bounded moment to
                // actually stop before the delivery is marked
                // failed and a retry may reclaim it: abort is
                // cancellation at the next await point, not
                // instant death, and a still-running processor
                // racing its own retry can apply side effects
                // twice. Bounded, because a processor that never
                // yields cannot be waited out; the fenced update
                // below still keeps its late outcome from
                // clobbering the retry's.
                let _ = tokio::time::timeout(Duration::from_secs(5), &mut task).await;
                let message = format!(
                    "processing timed out after {} seconds",
                    self.process_timeout.as_secs()
                );
                self.store.update_claimed(
                    id,
                    claim_attempts,
                    claim_since,
                    WebhookStatus::Failed,
                    Some(message.clone()),
                );
                Err(WebhookError::ProcessingFailed(message))
            }
        }
    }
}

enum ProcessOutcome {
    Processed,
    NoProcessor,
    AlreadyClaimed,
}

fn validate_id(id: &str) -> Result<String, WebhookError> {
    // Receiver minimum 4, kept from the old receiver so deliveries
    // from other senders with short ids do not break; this
    // package's sender requires 8 for its own calls.
    if !valid_delivery_id(id, 4) {
        return Err(WebhookError::invalid(
            "the delivery id must be 4 to 128 visible ASCII characters",
        ));
    }
    Ok(id.to_owned())
}

fn validate_event(event: &str) -> Result<String, WebhookError> {
    if !valid_event_name(event) {
        return Err(WebhookError::invalid("the event name is malformed"));
    }
    Ok(event.to_owned())
}

/// Truncate a processor error and strip control characters before
/// it is stored or logged.
fn clean_error(message: &str) -> String {
    message
        .chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .take(512)
        .collect()
}
