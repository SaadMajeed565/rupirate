//! Errors returned by the newsletter package.
//!
//! No variant carries the API key, a provider response body, or a
//! submitted merge-field value, so errors are safe to log. Provider
//! failures carry the HTTP status and, when the provider sent a
//! short machine-readable code, that code after sanitization. The
//! human-readable `detail` text providers return is never echoed:
//! it can contain the email address, the list name, or text an
//! attacker influenced.

use std::fmt;

/// Why a newsletter operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewsletterError {
    /// The email address is not a valid, deliverable-shaped
    /// address. It never reaches the provider.
    InvalidEmail,
    /// The list identifier is empty, overlong, or carries
    /// characters that could escape the request path.
    InvalidListId,
    /// A tag, name, or merge field is empty, overlong, or carries
    /// control characters. The message names the field kind only.
    InvalidInput(&'static str),
    /// The package is not configured, or configured wrongly: no
    /// provider, no API key, an unknown provider name, a provider
    /// whose feature is not enabled, or a malformed endpoint.
    Configuration(&'static str),
    /// The provider cannot do what was asked (for example tags on
    /// a provider that has no tags), and the package refuses to
    /// silently drop the request instead. Use the provider's own
    /// API or SDK for that operation: this is the escape hatch.
    Unsupported {
        provider: &'static str,
        feature: &'static str,
    },
    /// The provider answered with an error status. `code` is the
    /// provider's short machine code when it sent one in a safe
    /// shape; the response body is never included.
    Provider {
        provider: &'static str,
        status: u16,
        code: Option<String>,
    },
    /// The provider rate-limited the request. `retry_after_seconds`
    /// is set only when the provider sent a numeric `Retry-After`.
    RateLimited {
        provider: &'static str,
        retry_after_seconds: Option<u64>,
    },
    /// The provider could not be reached or timed out. Whether the
    /// operation landed is unknown; check the subscriber state
    /// before retrying a subscribe.
    Unavailable { provider: &'static str },
    /// The provider answered with a body that is not the documented
    /// shape, or larger than the response cap. The operation is
    /// treated as failed, never as a success.
    MalformedResponse { provider: &'static str },
}

impl NewsletterError {
    /// Whether retrying later can plausibly succeed: rate limits,
    /// unavailability, and provider 5xx statuses. Validation,
    /// configuration, unsupported-feature, and 4xx errors will fail
    /// the same way again.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::RateLimited { .. } | Self::Unavailable { .. } => true,
            Self::Provider { status, .. } => *status >= 500,
            _ => false,
        }
    }
}

impl fmt::Display for NewsletterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEmail => write!(f, "newsletter email address invalid"),
            Self::InvalidListId => write!(f, "newsletter list id invalid"),
            Self::InvalidInput(what) => write!(f, "newsletter {what} invalid"),
            Self::Configuration(what) => {
                write!(f, "newsletter configuration error: {what}")
            }
            Self::Unsupported { provider, feature } => {
                write!(
                    f,
                    "newsletter provider {provider} does not support {feature}"
                )
            }
            Self::Provider {
                provider,
                status,
                code,
            } => {
                write!(f, "newsletter provider {provider} returned HTTP {status}")?;
                if let Some(code) = code {
                    write!(f, " ({code})")?;
                }
                Ok(())
            }
            Self::RateLimited {
                provider,
                retry_after_seconds,
            } => {
                write!(f, "newsletter provider {provider} rate limited the request")?;
                if let Some(seconds) = retry_after_seconds {
                    write!(f, "; retry after {seconds}s")?;
                }
                Ok(())
            }
            Self::Unavailable { provider } => {
                write!(f, "newsletter provider {provider} unavailable")
            }
            Self::MalformedResponse { provider } => {
                write!(f, "newsletter provider {provider} response malformed")
            }
        }
    }
}

impl std::error::Error for NewsletterError {}
