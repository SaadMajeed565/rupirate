//! Why a pulse operation was refused.

use std::fmt;

/// Why a pulse operation was refused. Messages name the rule,
/// never a recorded value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PulseError {
    /// The dashboard is disabled, or the request carried no valid
    /// access token. The same refusal covers both, so probing
    /// cannot tell a disabled dashboard from a wrong token.
    Unauthorized,
    /// No failed job has this ID.
    FailedJobNotFound,
    /// Retry is disabled, or this failed job's connection is not
    /// the configured retry connection.
    RetryNotAllowed,
    /// The input was invalid, such as a malformed pool definition.
    InvalidInput(String),
}

impl PulseError {
    /// The HTTP status this refusal maps to.
    #[must_use]
    pub fn status(&self) -> u16 {
        match self {
            Self::Unauthorized | Self::RetryNotAllowed => 403,
            Self::FailedJobNotFound => 404,
            Self::InvalidInput(_) => 422,
        }
    }

    /// Convert into a framework error carrying the status above.
    pub fn into_laravel_error(self) -> laravel::Error {
        let status = self.status();
        laravel::Error::new(status, self)
    }
}

impl fmt::Display for PulseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized => f.write_str("pulse access is not authorized"),
            Self::FailedJobNotFound => f.write_str("no failed job has this ID"),
            Self::RetryNotAllowed => f.write_str("retrying this failed job is not allowed"),
            Self::InvalidInput(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for PulseError {}
