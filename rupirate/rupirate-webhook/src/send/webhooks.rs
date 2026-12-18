use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::call::{WebhookCall, MAX_TIMEOUT};
use super::delivery::{DeliveryLog, DeliveryRecord, DeliveryReport, InMemoryDeliveryLog};
use super::destination::DestinationPolicy;
use super::retry::RetryPolicy;
#[cfg(feature = "laravel")]
use super::sender::FrameworkSender;
use super::sender::{PreparedAttempt, Sender};
use super::signer::{HmacSigner, Signer};
use crate::error::WebhookError;
use crate::scheme::{
    now_seconds, valid_header_name, DEFAULT_MAX_PAYLOAD_BYTES, EVENT_HEADER, ID_HEADER,
};
use crate::secret::{SigningSecret, SigningSecrets};

type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The entry point: send signed webhooks with bounded retries and
/// a delivery log.
///
/// ```ignore
/// let webhooks = Webhooks::new().secret(SigningSecret::new(secret)?);
/// let report = webhooks
///     .send(WebhookCall::new(url, &payload)?.event("order.paid"))
///     .await?;
/// ```
///
/// Defaults are the safe ones: HTTPS public destinations only,
/// 5 attempts with exponential backoff, a 10 second per-attempt
/// timeout, a 256 KiB payload cap, and a 1000-record in-memory
/// log. Each attempt is re-signed with a fresh timestamp, so a
/// retry never replays a stale signature; the delivery id stays
/// the same, so the receiver can deduplicate.
#[derive(Clone)]
pub struct Webhooks {
    secret: Option<SigningSecret>,
    retry: RetryPolicy,
    timeout: Duration,
    max_payload_bytes: usize,
    destination_policy: DestinationPolicy,
    signer: Arc<dyn Signer>,
    sender: Option<Arc<dyn Sender>>,
    log: Arc<dyn DeliveryLog>,
    clock: Clock,
}

impl Default for Webhooks {
    fn default() -> Self {
        Self::new()
    }
}

impl Webhooks {
    pub fn new() -> Self {
        Self {
            secret: None,
            retry: RetryPolicy::default(),
            timeout: Duration::from_secs(10),
            max_payload_bytes: DEFAULT_MAX_PAYLOAD_BYTES,
            destination_policy: DestinationPolicy::default(),
            signer: Arc::new(HmacSigner),
            // With the framework, deliveries go through its HTTP
            // client by default. Without it there is no default
            // transport: `send` fails closed until `sender(...)`
            // sets one, rather than pretending to deliver.
            #[cfg(feature = "laravel")]
            sender: Some(Arc::new(FrameworkSender::new())),
            #[cfg(not(feature = "laravel"))]
            sender: None,
            log: Arc::new(InMemoryDeliveryLog::default()),
            clock: Arc::new(now_seconds),
        }
    }

    /// The default signing secret for calls that do not carry one.
    pub fn secret(mut self, secret: SigningSecret) -> Self {
        self.secret = Some(secret);
        self
    }

    /// Sign with the current secret of a rotation set: the same
    /// [`SigningSecrets`] a receiver verifies with, so one set
    /// configures both directions. An empty set clears the
    /// default secret, and calls without their own secret then
    /// fail closed.
    pub fn secrets(mut self, secrets: SigningSecrets) -> Self {
        self.secret = secrets.current().cloned();
        self
    }

    pub fn retry(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// The default per-attempt timeout (at most 120 seconds).
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn max_payload_bytes(mut self, bytes: usize) -> Self {
        self.max_payload_bytes = bytes;
        self
    }

    pub fn destination_policy(mut self, policy: DestinationPolicy) -> Self {
        self.destination_policy = policy;
        self
    }

    /// Sign with a custom [`Signer`] instead of [`HmacSigner`].
    pub fn signer(mut self, signer: Arc<dyn Signer>) -> Self {
        self.signer = signer;
        self
    }

    /// Send through a custom [`Sender`], for example a
    /// [`WebhookFake`](super::WebhookFake) in tests. Required
    /// without the `laravel` feature, which otherwise supplies
    /// the framework HTTP client as the default sender.
    pub fn sender(mut self, sender: Arc<dyn Sender>) -> Self {
        self.sender = Some(sender);
        self
    }

    /// Record deliveries in a custom [`DeliveryLog`], for example
    /// one backed by your database.
    pub fn delivery_log(mut self, log: Arc<dyn DeliveryLog>) -> Self {
        self.log = log;
        self
    }

    /// Keep this many records in the default in-memory log.
    pub fn log_capacity(mut self, capacity: usize) -> Self {
        self.log = Arc::new(InMemoryDeliveryLog::new(capacity));
        self
    }

    /// Read the time from `clock` (unix seconds) instead of the
    /// system clock. For tests.
    pub fn with_clock(mut self, clock: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    /// The delivery log, for inspection.
    pub fn log(&self) -> Arc<dyn DeliveryLog> {
        Arc::clone(&self.log)
    }

    /// Send one call, retrying by policy. Returns the report on
    /// the first 2xx; after the last attempt, a
    /// [`WebhookError::DeliveryFailed`] with the host and last
    /// status only.
    ///
    /// This waits between attempts, so call it from a queued job
    /// (the framework queue) rather than a request handler when
    /// the default backoff is in play.
    pub async fn send(&self, call: WebhookCall) -> Result<DeliveryReport, WebhookError> {
        call.validate(self.max_payload_bytes)?;
        self.retry.validate()?;
        if self.timeout.is_zero() || self.timeout > MAX_TIMEOUT {
            return Err(WebhookError::invalid(
                "the default timeout must be between 1ms and 120 seconds",
            ));
        }
        if self.max_payload_bytes == 0 {
            return Err(WebhookError::invalid(
                "the max payload cap must be at least 1 byte",
            ));
        }
        let signer_header = self.signer.header_name().to_ascii_lowercase();
        if !valid_header_name(&signer_header)
            || signer_header == ID_HEADER
            || signer_header == EVENT_HEADER
            || call
                .headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(&signer_header))
        {
            return Err(WebhookError::invalid(
                "the signer header name is invalid or collides with another header",
            ));
        }
        let secret = call.secret.clone().or_else(|| self.secret.clone()).ok_or_else(|| {
            WebhookError::invalid(
                "no signing secret: set one on the call or configure WEBHOOK_SECRET; unsigned webhooks are refused",
            )
        })?;
        let policy = call.destination_policy.unwrap_or(self.destination_policy);
        let destination = policy.check(&call.url)?;
        let sender = self.sender.clone().ok_or_else(|| {
            WebhookError::invalid(
                "no sender is configured: enable the `laravel` feature for the framework HTTP client or set one with `Webhooks::sender`",
            )
        })?;
        let retry = call.retry.unwrap_or(self.retry);
        let timeout = call.timeout.unwrap_or(self.timeout);
        let id = call.id.clone().unwrap_or_else(generate_id);

        let mut last_status = None;
        for attempt in 1..=retry.attempts() {
            let timestamp = (self.clock)();
            let mut headers = call.headers.clone();
            let signature = self.signer.sign(
                &secret,
                timestamp,
                &id,
                call.event.as_deref().unwrap_or(""),
                &call.payload,
            );
            if signature.len() > 1024
                || !signature.chars().all(|c| c.is_ascii_graphic() || c == ' ')
            {
                return Err(WebhookError::invalid(
                    "the signer produced an invalid signature header value",
                ));
            }
            headers.push((signer_header.clone(), signature));
            headers.push((ID_HEADER.to_owned(), id.clone()));
            if let Some(event) = &call.event {
                headers.push((EVENT_HEADER.to_owned(), event.clone()));
            }
            if !call
                .headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
            {
                headers.push((
                    "user-agent".to_owned(),
                    concat!("rupirate-webhook/", env!("CARGO_PKG_VERSION")).to_owned(),
                ));
            }
            let outcome = sender
                .send(PreparedAttempt {
                    url: destination.url().to_owned(),
                    host: destination.host().to_owned(),
                    headers,
                    payload: call.payload.clone(),
                    timeout,
                })
                .await;
            last_status = outcome.status;
            let delivered = outcome
                .status
                .is_some_and(|status| (200..=299).contains(&status));
            self.log.record(DeliveryRecord {
                id: id.clone(),
                event: call.event.clone(),
                host: destination.host().to_owned(),
                attempt,
                status: outcome.status,
                delivered,
                finished_at: (self.clock)(),
            });
            if delivered {
                return Ok(DeliveryReport {
                    id,
                    attempts: attempt,
                    status: outcome.status.unwrap_or(200),
                    host: destination.host().to_owned(),
                });
            }
            let retryable = match outcome.status {
                Some(status) => retry.should_retry_status(status),
                None => true,
            };
            if !retryable || attempt == retry.attempts() {
                return Err(WebhookError::DeliveryFailed {
                    attempts: attempt,
                    status: outcome.status,
                    host: destination.host().to_owned(),
                });
            }
            let delay = retry.delay_after(attempt, outcome.retry_after);
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
        }
        Err(WebhookError::DeliveryFailed {
            attempts: retry.attempts(),
            status: last_status,
            host: destination.host().to_owned(),
        })
    }
}

static ID_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A delivery id: `wh_` plus 24 hex characters from the time, the
/// process, and a counter, hashed so ids do not leak timing or
/// sequence. Uniqueness is what matters (receivers deduplicate on
/// it); it is not a secret. Generated locally so the send side
/// needs no framework for id generation.
fn generate_id() -> String {
    use sha2::{Digest, Sha256};

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let counter = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(counter.to_le_bytes());
    let digest = hasher.finalize();
    let hex: String = digest[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("wh_{hex}")
}
