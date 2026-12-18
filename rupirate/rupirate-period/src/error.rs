//! Errors for [`crate::Period`] construction and parsing.

use chrono::{DateTime, Utc};
use thiserror::Error;

/// Errors that can occur when constructing or parsing a period.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum PeriodError {
    /// The end instant is before the start instant.
    #[error("period end ({end}) is before start ({start})")]
    EndBeforeStart {
        /// The start instant.
        start: DateTime<Utc>,
        /// The end instant.
        end: DateTime<Utc>,
    },
    /// The requested period would run past the end (or before the
    /// start) of the representable timeline.
    #[error("period starting at {start} overflows the representable timeline")]
    Overflow {
        /// The instant the overflowing period starts from.
        start: DateTime<Utc>,
    },
    /// The input could not be parsed as a period.
    #[error("invalid period format {input:?}; expected \"START..END\" with RFC 3339 or YYYY-MM-DD dates")]
    InvalidFormat {
        /// The offending input, truncated to 100 characters.
        input: String,
    },
}

/// Truncate hostile or accidental input before it is stored in an error.
pub(crate) fn truncate_input(input: &str) -> String {
    input.chars().take(100).collect()
}
