use std::fmt;

/// Why a webhook call or delivery was refused, or processing or
/// delivery failed. One error type for both directions: exhaustive
/// matches see the other direction's variants too.
///
/// Messages are safe to log: they never contain the secret, the
/// signature, the payload, or the destination URL beyond its host
/// (paths and query strings can carry tokens).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebhookError {
    /// The call, delivery, or configuration is invalid; nothing was
    /// sent or stored. (This folds the old receiver's
    /// `InvalidDelivery` into the sender's `Invalid`: one concept,
    /// one name.)
    Invalid(String),
    /// No signing secret is configured on the receiver. The
    /// endpoint fails closed rather than accepting unverified
    /// deliveries.
    MissingSecret,
    /// The signature header is missing, malformed, stale, or does
    /// not match. One variant for all of these, so a forger learns
    /// nothing about which check failed.
    InvalidSignature,
    /// The payload is larger than the configured cap.
    PayloadTooLarge { limit: usize },
    /// The payload is not valid JSON (when JSON is required).
    MalformedPayload,
    /// The processor failed or timed out. The delivery is stored
    /// as failed, so a sender retry reprocesses it.
    ProcessingFailed(String),
    /// The store refused the delivery (for example, it is full of
    /// unprocessed deliveries).
    StoreFull,
    /// The destination was refused by the destination policy.
    DestinationRefused(String),
    /// Every attempt failed. Carries the last status, when the
    /// receiver answered at all.
    DeliveryFailed {
        /// How many attempts were made.
        attempts: u32,
        /// The last HTTP status, or `None` for a connection failure.
        status: Option<u16>,
        /// The destination host (never the full URL).
        host: String,
    },
}

impl WebhookError {
    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    /// The HTTP status the receive endpoint answers with. Signature
    /// and payload problems are the sender's fault (400/413); a
    /// missing secret, a full store, and processing failures are
    /// ours (500), so the sender retries later instead of giving
    /// up. Send-side failures map to 400 (refused before sending)
    /// and 502 (the receiver never accepted).
    pub fn http_status(&self) -> u16 {
        match self {
            Self::MissingSecret | Self::ProcessingFailed(_) | Self::StoreFull => 500,
            Self::Invalid(_)
            | Self::InvalidSignature
            | Self::MalformedPayload
            | Self::DestinationRefused(_) => 400,
            Self::PayloadTooLarge { .. } => 413,
            Self::DeliveryFailed { .. } => 502,
        }
    }

    /// The message the endpoint sends back. Deliberately generic:
    /// details belong in your logs, not in a forger's hands.
    pub fn public_message(&self) -> &'static str {
        match self {
            Self::MissingSecret | Self::StoreFull => "webhook endpoint is not configured",
            Self::InvalidSignature => "invalid signature",
            Self::PayloadTooLarge { .. } => "payload too large",
            Self::MalformedPayload => "malformed payload",
            Self::Invalid(_) => "invalid delivery",
            Self::ProcessingFailed(_) => "processing failed",
            Self::DestinationRefused(_) => "destination refused",
            Self::DeliveryFailed { .. } => "delivery failed",
        }
    }

    /// Whether retrying the whole send later could succeed. Invalid
    /// calls and refused destinations never become valid by
    /// waiting. (Receive-side failures are the sender's retry
    /// decision, driven by [`WebhookError::http_status`].)
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::DeliveryFailed { .. })
    }

    /// This error as a framework error with an HTTP status, for
    /// handlers that send webhooks inline. Invalid calls and
    /// refused destinations are 422 and an exhausted delivery is
    /// 502, as the old sender mapped them; receive-side variants
    /// keep their endpoint status.
    #[cfg(feature = "laravel")]
    pub fn into_laravel_error(self) -> laravel::Error {
        let status = match &self {
            WebhookError::Invalid(_) | WebhookError::DestinationRefused(_) => 422,
            WebhookError::DeliveryFailed { .. } => 502,
            other => other.http_status(),
        };
        laravel::abort_with(status, self.to_string())
    }
}

impl fmt::Display for WebhookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => write!(f, "invalid webhook: {message}"),
            Self::MissingSecret => write!(
                f,
                "no webhook signing secret is configured; the endpoint fails closed"
            ),
            Self::InvalidSignature => write!(f, "the webhook signature is invalid"),
            Self::PayloadTooLarge { limit } => {
                write!(f, "the webhook payload is over the {limit} byte cap")
            }
            Self::MalformedPayload => write!(f, "the webhook payload is not valid JSON"),
            Self::ProcessingFailed(message) => {
                write!(f, "webhook processing failed: {message}")
            }
            Self::StoreFull => write!(f, "the webhook store is full"),
            Self::DestinationRefused(message) => {
                write!(f, "webhook destination refused: {message}")
            }
            Self::DeliveryFailed {
                attempts,
                status,
                host,
            } => match status {
                Some(status) => write!(
                    f,
                    "webhook delivery to {host} failed after {attempts} attempt(s), last status {status}"
                ),
                None => write!(
                    f,
                    "webhook delivery to {host} failed after {attempts} attempt(s), no response"
                ),
            },
        }
    }
}

impl std::error::Error for WebhookError {}
