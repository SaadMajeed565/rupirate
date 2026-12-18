//! Errors returned by the captcha package.
//!
//! Every variant is a refusal. Verification fails closed: a
//! network error, a timeout, a malformed provider response, or a
//! policy mismatch all reject the submission. No variant carries
//! the secret key or the submitted token, so errors are safe to
//! log and to show in aggregate.

use std::fmt;

/// Why a verification was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptchaError {
    /// The provider answered and said no. `error_codes` are the
    /// provider's own codes (for example `timeout-or-duplicate`
    /// for a replayed or expired token), capped and sanitized.
    Rejected { error_codes: Vec<String> },
    /// The provider could not be reached, timed out, or answered
    /// with a non-success HTTP status. The submission is refused;
    /// retrying with the same token is not safe, because the
    /// token may already be spent.
    Unavailable,
    /// The provider answered with a body that is not the
    /// documented shape, or larger than the response cap.
    MalformedResponse,
    /// The provider said yes, but the answer does not match the
    /// policy: wrong hostname, wrong action, or a score below
    /// the threshold (including a missing score or action where
    /// the policy requires one).
    PolicyMismatch(&'static str),
    /// The submitted token is empty, overlong, or carries
    /// whitespace or control characters. It never reaches the
    /// provider.
    InvalidToken,
    /// The package is not configured, or configured wrongly: no
    /// provider, no secret, an unknown provider name, or a
    /// provider whose feature is not enabled.
    Configuration(&'static str),
}

impl CaptchaError {
    /// Whether the provider definitively rejected the token, as
    /// opposed to the check itself failing. Both refuse the
    /// submission; the distinction is for logging and metrics.
    #[must_use]
    pub fn is_rejection(&self) -> bool {
        matches!(self, Self::Rejected { .. } | Self::PolicyMismatch(_))
    }
}

impl fmt::Display for CaptchaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected { error_codes } => {
                write!(f, "captcha verification rejected")?;
                if !error_codes.is_empty() {
                    write!(f, " ({})", error_codes.join(", "))?;
                }
                Ok(())
            }
            Self::Unavailable => write!(f, "captcha provider unavailable"),
            Self::MalformedResponse => write!(f, "captcha provider response malformed"),
            Self::PolicyMismatch(what) => write!(f, "captcha {what} did not match policy"),
            Self::InvalidToken => write!(f, "captcha token invalid"),
            Self::Configuration(what) => write!(f, "captcha configuration error: {what}"),
        }
    }
}

impl std::error::Error for CaptchaError {}
