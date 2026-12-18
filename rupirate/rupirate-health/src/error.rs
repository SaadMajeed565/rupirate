//! Why a health operation was refused.

use std::fmt;

/// Why a health operation was refused. Messages name the rule,
/// never a check message or a configured value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthError {
    /// The input was invalid, such as a check name that is not a
    /// plain identifier, or a registry that is already full.
    InvalidInput(String),
}

impl HealthError {
    /// The HTTP status this refusal maps to.
    #[must_use]
    pub fn status(&self) -> u16 {
        match self {
            Self::InvalidInput(_) => 422,
        }
    }

    /// Convert into a framework error carrying the status above.
    pub fn into_laravel_error(self) -> laravel::Error {
        let status = self.status();
        laravel::Error::new(status, self)
    }
}

impl fmt::Display for HealthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for HealthError {}
