use std::time::Duration;

use serde::Serialize;

use super::destination::DestinationPolicy;
use super::retry::RetryPolicy;
use crate::error::WebhookError;
use crate::scheme::{
    valid_delivery_id, valid_event_name, valid_header_name, EVENT_HEADER, ID_HEADER,
    SIGNATURE_HEADER,
};
use crate::secret::SigningSecret;

pub use crate::scheme::{DEFAULT_MAX_PAYLOAD_BYTES, HARD_MAX_PAYLOAD_BYTES, MAX_EVENT_BYTES};

/// The most custom headers one call may carry.
pub const MAX_HEADERS: usize = 32;
/// The longest per-attempt timeout accepted.
pub const MAX_TIMEOUT: Duration = Duration::from_secs(120);

/// Headers the package sets itself. A call may not override them:
/// a forged signature or id header would break verification and
/// deduplication at the receiver.
const RESERVED_HEADERS: [&str; 6] = [
    SIGNATURE_HEADER,
    ID_HEADER,
    EVENT_HEADER,
    "content-type",
    "content-length",
    "host",
];

/// One webhook to send: where, what, and how it is signed and
/// retried. Build it with [`WebhookCall::new`], then hand it to
/// [`Webhooks::send`](super::Webhooks::send).
#[derive(Clone)]
pub struct WebhookCall {
    pub(crate) url: String,
    pub(crate) payload: Vec<u8>,
    pub(crate) event: Option<String>,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) secret: Option<SigningSecret>,
    pub(crate) retry: Option<RetryPolicy>,
    pub(crate) timeout: Option<Duration>,
    pub(crate) destination_policy: Option<DestinationPolicy>,
    pub(crate) id: Option<String>,
}

impl std::fmt::Debug for WebhookCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The URL path and query can carry tokens and the payload
        // can carry anything, so Debug shows shape, not content.
        f.debug_struct("WebhookCall")
            .field("event", &self.event)
            .field("payload_bytes", &self.payload.len())
            .field("headers", &self.headers.len())
            .field("secret", &self.secret)
            .finish_non_exhaustive()
    }
}

impl WebhookCall {
    /// A call to `url` with a JSON payload. The payload is
    /// serialized once, here, and those exact bytes are signed and
    /// sent on every attempt.
    pub fn new(url: impl Into<String>, payload: &impl Serialize) -> Result<Self, WebhookError> {
        let payload = serde_json::to_vec(payload)
            .map_err(|_| WebhookError::invalid("the payload does not serialize to JSON"))?;
        Ok(Self::raw(url, payload))
    }

    /// A call to `url` with raw bytes, sent as `application/json`.
    /// Use this when you already hold the exact bytes to sign.
    pub fn raw(url: impl Into<String>, payload: Vec<u8>) -> Self {
        Self {
            url: url.into(),
            payload,
            event: None,
            headers: Vec::new(),
            secret: None,
            retry: None,
            timeout: None,
            destination_policy: None,
            id: None,
        }
    }

    /// Name the event, sent as `x-webhook-event`. Names are short
    /// dotted identifiers such as `order.paid`.
    pub fn event(mut self, event: impl Into<String>) -> Self {
        self.event = Some(event.into());
        self
    }

    /// Add a custom header. Reserved headers (signature, id, event,
    /// content type/length, host) and values with control
    /// characters are refused when the call is sent.
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Sign with this secret instead of the configured default.
    /// This is how per-tenant endpoints each get their own secret.
    pub fn secret(mut self, secret: SigningSecret) -> Self {
        self.secret = Some(secret);
        self
    }

    /// Retry this call by a different policy than the default.
    pub fn retry(mut self, retry: RetryPolicy) -> Self {
        self.retry = Some(retry);
        self
    }

    /// How long one attempt may take. Capped at
    /// [`MAX_TIMEOUT`]; zero is refused.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Judge the destination by a different policy, for example
    /// allowing HTTP to a local development receiver.
    pub fn destination_policy(mut self, policy: DestinationPolicy) -> Self {
        self.destination_policy = Some(policy);
        self
    }

    /// Use this delivery id instead of a generated one. Retries of
    /// the call keep it, so the receiver can deduplicate. Ids are
    /// 8 to 128 visible ASCII characters.
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub(crate) fn validate(&self, max_payload_bytes: usize) -> Result<(), WebhookError> {
        let cap = max_payload_bytes.min(HARD_MAX_PAYLOAD_BYTES);
        if self.payload.is_empty() {
            return Err(WebhookError::invalid("the payload is empty"));
        }
        if self.payload.len() > cap {
            return Err(WebhookError::invalid(format!(
                "the payload is {} bytes, over the {cap} byte cap",
                self.payload.len()
            )));
        }
        if serde_json::from_slice::<serde_json::Value>(&self.payload).is_err() {
            return Err(WebhookError::invalid("the payload is not valid JSON"));
        }
        if let Some(event) = &self.event {
            if !valid_event_name(event) {
                return Err(WebhookError::invalid(
                    "the event name must be 1 to 128 characters of letters, digits, dot, underscore, dash, or colon",
                ));
            }
        }
        if self.headers.len() > MAX_HEADERS {
            return Err(WebhookError::invalid(format!(
                "a call may carry at most {MAX_HEADERS} custom headers"
            )));
        }
        let mut seen: Vec<String> = Vec::new();
        for (name, value) in &self.headers {
            let lower = name.to_ascii_lowercase();
            if !valid_header_name(name) {
                return Err(WebhookError::invalid(format!(
                    "the header name `{name}` is not a valid header name"
                )));
            }
            if RESERVED_HEADERS.contains(&lower.as_str()) {
                return Err(WebhookError::invalid(format!(
                    "the `{lower}` header is set by the package and cannot be overridden"
                )));
            }
            if seen.contains(&lower) {
                return Err(WebhookError::invalid(format!(
                    "the `{lower}` header is set twice"
                )));
            }
            seen.push(lower);
            if value.len() > 4096 || !value.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
                return Err(WebhookError::invalid(
                    "a header value is too long or contains control characters",
                ));
            }
        }
        if let Some(timeout) = self.timeout {
            if timeout.is_zero() || timeout > MAX_TIMEOUT {
                return Err(WebhookError::invalid(format!(
                    "the timeout must be between 1ms and {} seconds",
                    MAX_TIMEOUT.as_secs()
                )));
            }
        }
        if let Some(id) = &self.id {
            // Sender minimum 8, matching generated ids; the
            // receiver accepts 4 for other senders' short ids.
            if !valid_delivery_id(id, 8) {
                return Err(WebhookError::invalid(
                    "the delivery id must be 8 to 128 visible ASCII characters",
                ));
            }
        }
        if let Some(retry) = &self.retry {
            retry.validate()?;
        }
        Ok(())
    }
}
