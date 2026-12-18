//! Errors returned by the mailbox package.
//!
//! No variant carries a signing secret, a password, or any part
//! of the email itself, so errors are safe to log. The HTTP
//! endpoint answers with a generic message and the error's
//! status; details stay in the log, so a forger learns nothing
//! about which check refused them.

use std::fmt;

/// Why an inbound delivery was refused or failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailboxError {
    /// The package is not configured, or configured wrongly: no
    /// provider, an empty secret, an unknown provider name, or a
    /// provider whose feature is not enabled. An empty secret is
    /// always refused: verification never runs unconfigured.
    Configuration(&'static str),
    /// Signature or credential verification failed: a bad or
    /// missing signature, a stale timestamp, wrong basic-auth
    /// credentials, or a signing certificate that could not be
    /// trusted. The delivery is refused before parsing.
    VerificationFailed,
    /// The payload is not the documented shape for the provider,
    /// or a required field is missing or malformed.
    MalformedPayload(&'static str),
    /// The payload, an attachment, or the attachment total is
    /// over the configured cap.
    TooLarge(&'static str),
    /// The delivery is a valid provider event that is not an
    /// inbound email (for example a Resend delivery event, or an
    /// SNS subscription confirmation when auto-confirm is off).
    /// The endpoint answers success so the provider stops
    /// retrying; no handler runs.
    Ignored(&'static str),
    /// A handler returned an error. The endpoint answers 500 so
    /// the provider retries, and the delivery is not marked as
    /// seen, so the retry is processed again.
    Handler(&'static str),
}

impl MailboxError {
    /// The HTTP status the built-in endpoint answers with.
    #[must_use]
    pub fn http_status(&self) -> u16 {
        match self {
            Self::Configuration(_) => 500,
            Self::VerificationFailed => 401,
            Self::MalformedPayload(_) => 400,
            Self::TooLarge(_) => 413,
            Self::Ignored(_) => 200,
            Self::Handler(_) => 500,
        }
    }

    /// The generic message the built-in endpoint returns. It
    /// never says which check failed.
    #[must_use]
    pub fn public_message(&self) -> &'static str {
        match self {
            Self::Ignored(_) => "Ignored",
            Self::Handler(_) | Self::Configuration(_) => "Mailbox error",
            _ => "Refused",
        }
    }
}

impl fmt::Display for MailboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(what) => {
                write!(f, "mailbox configuration error: {what}")
            }
            Self::VerificationFailed => {
                write!(f, "mailbox webhook verification failed")
            }
            Self::MalformedPayload(what) => {
                write!(f, "mailbox payload malformed: {what}")
            }
            Self::TooLarge(what) => write!(f, "mailbox {what} too large"),
            Self::Ignored(what) => write!(f, "mailbox delivery ignored: {what}"),
            Self::Handler(what) => write!(f, "mailbox handler failed: {what}"),
        }
    }
}

impl std::error::Error for MailboxError {}
