//! Holiday value types and the crate error.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors that can occur while working with holiday calendars.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum HolidaysError {
    /// The country code is not supported.
    #[error("unsupported country: {0}")]
    UnsupportedCountry(String),
    /// The region code is not supported for this country.
    #[error("unsupported region: {0}")]
    UnsupportedRegion(String),
    /// The year is out of the supported range (1..=9999).
    #[error("unsupported year: {0}")]
    UnsupportedYear(i32),
    /// A date string could not be parsed.
    #[error("invalid date: {0}")]
    InvalidDate(String),
    /// A range or count asks for more holidays than one query may
    /// collect.
    #[error("range too large: {0}")]
    RangeTooLarge(String),
}

/// What kind of holiday this is. The variants match upstream
/// `HolidayType`; this crate's tables use `National`, `Regional`, and
/// `Observed` (Japan's extra days). `Religious` and `Bank` exist for
/// filtering and for data added later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HolidayType {
    National,
    Regional,
    Observed,
    Religious,
    Bank,
}

/// A single holiday.
///
/// Serializes to the upstream shape:
/// `{"name":"New Year's Day","date":"2026-01-01","type":"national","region":null}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holiday {
    /// The holiday's name (translated when a locale is set; see
    /// [`Holidays::locale`]).
    pub name: String,
    /// The date it falls on.
    pub date: NaiveDate,
    /// What kind of holiday this is.
    #[serde(rename = "type")]
    pub holiday_type: HolidayType,
    /// The region code this holiday applies to, if it is regional.
    #[serde(default)]
    pub region: Option<String>,
}

impl HolidayType {
    /// The lowercase wire name, as used in serialization
    /// (`"national"`, `"regional"`, `"observed"`, `"religious"`,
    /// `"bank"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            HolidayType::National => "national",
            HolidayType::Regional => "regional",
            HolidayType::Observed => "observed",
            HolidayType::Religious => "religious",
            HolidayType::Bank => "bank",
        }
    }
}

impl std::fmt::Display for HolidayType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for HolidayType {
    type Err = HolidaysError;

    /// Parse a wire name from [`HolidayType::as_str`]
    /// (case-insensitive).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "national" => Ok(HolidayType::National),
            "regional" => Ok(HolidayType::Regional),
            "observed" => Ok(HolidayType::Observed),
            "religious" => Ok(HolidayType::Religious),
            "bank" => Ok(HolidayType::Bank),
            other => Err(HolidaysError::InvalidDate(format!(
                "unknown holiday type: {other}"
            ))),
        }
    }
}

impl Holiday {
    /// A holiday with no region.
    pub fn new(name: impl Into<String>, date: NaiveDate, holiday_type: HolidayType) -> Self {
        Self {
            name: name.into(),
            date,
            holiday_type,
            region: None,
        }
    }

    /// Set the region code this holiday applies to.
    pub fn with_region(mut self, region: impl Into<String>) -> Self {
        self.region = Some(region.into());
        self
    }

    pub(crate) fn from_raw(raw: &crate::countries::RawHoliday, name: String) -> Self {
        Self {
            name,
            date: raw.date,
            holiday_type: raw.holiday_type,
            region: raw.region.clone(),
        }
    }
}

/// A run of holidays close enough together to form a long weekend.
/// See [`Holidays::get_long_weekends`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LongWeekend {
    /// First holiday date in the group.
    pub start_date: NaiveDate,
    /// Last holiday date in the group.
    pub end_date: NaiveDate,
    /// Inclusive span in days, `end_date - start_date + 1`.
    pub day_count: u32,
    /// The holidays in the group, in date order.
    pub holidays: Vec<Holiday>,
}
