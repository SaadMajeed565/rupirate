use thiserror::Error;

/// Errors that can occur while building or querying an opening-hours schedule.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum OpeningHoursError {
    /// A time range string could not be parsed.
    #[error("invalid time range {0:?}: expected HH:MM-HH:MM")]
    InvalidRange(String),
    /// A time of day could not be parsed.
    #[error("invalid time {0:?}: expected HH:MM")]
    InvalidTime(String),
    /// A weekday name could not be parsed.
    #[error("invalid day {0:?}: expected an English weekday name such as \"monday\"")]
    InvalidDay(String),
    /// A date or date range could not be parsed.
    #[error("invalid date {0:?}: expected YYYY-MM-DD, MM-DD, or a date range")]
    InvalidDate(String),
    /// A timezone name could not be parsed.
    #[error("invalid timezone {0:?}: expected an IANA timezone name such as \"Europe/Brussels\"")]
    InvalidTimezone(String),
    /// Ranges on one day overlap each other.
    #[error("overlapping ranges {0:?}: ranges on one day must not overlap; merge them first")]
    OverlappingRanges(String),
    /// The same day, weekday, or exception date was defined twice.
    #[error("duplicate definition {0:?}")]
    DuplicateDefinition(String),
    /// A JSON definition is not shaped the way `OpeningHours::create` expects.
    #[error("invalid definition: {0}")]
    InvalidDefinition(String),
    /// A schema.org structured-data value is not shaped the way
    /// `create_from_structured_data` expects.
    #[error("invalid structured data: {0}")]
    InvalidStructuredData(String),
}
