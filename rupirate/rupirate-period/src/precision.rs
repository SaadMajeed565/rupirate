//! The granularity at which a [`crate::Period`] is compared.
//!
//! Precision decides how instants are rounded before any comparison: a
//! period at [`Precision::Day`] treats every instant on the same calendar
//! day as the same instant. It also decides the step of the period
//! iterator and the unit of [`crate::Period::length`].

use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Datelike, Duration, Months, Timelike, Utc};

use crate::error::PeriodError;

/// Granularity of a period, coarsest to finest.
///
/// Mirrors the precision options of Spatie's `spatie/period` package
/// (year, month, day, hour, minute, second).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Precision {
    /// Compare by calendar year.
    Year,
    /// Compare by calendar year and month.
    Month,
    /// Compare by calendar day.
    Day,
    /// Compare by hour.
    Hour,
    /// Compare by minute.
    Minute,
    /// Compare by second.
    Second,
}

impl Precision {
    /// Round `dt` down to the start of its precision unit.
    pub fn floor(&self, dt: DateTime<Utc>) -> DateTime<Utc> {
        let date = dt.date_naive();
        let (year, month, day) = match self {
            Precision::Year => (date.year(), 1, 1),
            Precision::Month => (date.year(), date.month(), 1),
            _ => (date.year(), date.month(), date.day()),
        };
        let (hour, minute, second) = match self {
            Precision::Year | Precision::Month | Precision::Day => (0, 0, 0),
            Precision::Hour => (dt.hour(), 0, 0),
            Precision::Minute => (dt.hour(), dt.minute(), 0),
            Precision::Second => (dt.hour(), dt.minute(), dt.second()),
        };
        // Every combination above is a valid calendar instant, so this
        // cannot fail for a real `DateTime`; fall back to the input if a
        // future chrono ever disagrees.
        chrono::NaiveDate::from_ymd_opt(year, month, day)
            .and_then(|d| d.and_hms_opt(hour, minute, second))
            .map(|d| d.and_utc())
            .unwrap_or(dt)
    }

    /// Add one precision unit to `dt`, or `None` on overflow.
    ///
    /// Month and year steps are calendar steps: adding one month to
    /// 31 January gives 28 (or 29) February, matching chrono's clamping.
    pub fn add_one(&self, dt: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self {
            Precision::Second => dt.checked_add_signed(Duration::seconds(1)),
            Precision::Minute => dt.checked_add_signed(Duration::minutes(1)),
            Precision::Hour => dt.checked_add_signed(Duration::hours(1)),
            Precision::Day => dt.checked_add_signed(Duration::days(1)),
            Precision::Month => dt.checked_add_months(Months::new(1)),
            Precision::Year => dt.checked_add_months(Months::new(12)),
        }
    }

    /// Subtract one precision unit from `dt`, or `None` on underflow.
    pub fn sub_one(&self, dt: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self {
            Precision::Second => dt.checked_sub_signed(Duration::seconds(1)),
            Precision::Minute => dt.checked_sub_signed(Duration::minutes(1)),
            Precision::Hour => dt.checked_sub_signed(Duration::hours(1)),
            Precision::Day => dt.checked_sub_signed(Duration::days(1)),
            Precision::Month => dt.checked_sub_months(Months::new(1)),
            Precision::Year => dt.checked_sub_months(Months::new(12)),
        }
    }

    /// Add `n` precision units to `dt`, or `None` on overflow.
    ///
    /// A negative `n` returns `None` (use [`sub_one`](Self::sub_one)
    /// to step backwards); huge counts return `None` instead of
    /// overflowing the duration or month arithmetic.
    pub fn add_units(&self, dt: DateTime<Utc>, n: i64) -> Option<DateTime<Utc>> {
        if n < 0 {
            return None;
        }
        match self {
            Precision::Second => dt.checked_add_signed(Duration::try_seconds(n)?),
            Precision::Minute => dt.checked_add_signed(Duration::try_minutes(n)?),
            Precision::Hour => dt.checked_add_signed(Duration::try_hours(n)?),
            Precision::Day => dt.checked_add_signed(Duration::try_days(n)?),
            Precision::Month => dt.checked_add_months(Months::new(u32::try_from(n).ok()?)),
            Precision::Year => {
                let months = n.checked_mul(12)?;
                dt.checked_add_months(Months::new(u32::try_from(months).ok()?))
            }
        }
    }

    /// The lowercase name of this precision (`"year"`, `"month"`,
    /// `"day"`, `"hour"`, `"minute"`, `"second"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Precision::Year => "year",
            Precision::Month => "month",
            Precision::Day => "day",
            Precision::Hour => "hour",
            Precision::Minute => "minute",
            Precision::Second => "second",
        }
    }

    /// Fixed length of one unit in seconds, or `None` for month and year,
    /// whose length varies with the calendar.
    pub fn unit_seconds(&self) -> Option<i64> {
        match self {
            Precision::Second => Some(1),
            Precision::Minute => Some(60),
            Precision::Hour => Some(3_600),
            Precision::Day => Some(86_400),
            Precision::Month | Precision::Year => None,
        }
    }

    /// Number of whole precision units from `start` to `end`, assuming
    /// both instants are aligned to this precision and `end >= start`.
    pub(crate) fn units_between(&self, start: DateTime<Utc>, end: DateTime<Utc>) -> i64 {
        if end <= start {
            return 0;
        }
        match self {
            Precision::Month => {
                (end.year() - start.year()) as i64 * 12
                    + (end.month() as i64 - start.month() as i64)
            }
            Precision::Year => (end.year() - start.year()) as i64,
            _ => {
                let unit = self.unit_seconds().unwrap_or(1);
                (end - start).num_seconds() / unit
            }
        }
    }
}

impl fmt::Display for Precision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Precision {
    type Err = PeriodError;

    /// Parse a precision name, case-insensitively (`"day"`, `"Day"`).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "year" => Ok(Precision::Year),
            "month" => Ok(Precision::Month),
            "day" => Ok(Precision::Day),
            "hour" => Ok(Precision::Hour),
            "minute" => Ok(Precision::Minute),
            "second" => Ok(Precision::Second),
            _ => Err(PeriodError::InvalidFormat {
                input: crate::error::truncate_input(s),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, s).unwrap()
    }

    #[test]
    fn floor_truncates_each_precision() {
        let t = dt(2026, 3, 15, 10, 30, 45);
        assert_eq!(Precision::Year.floor(t), dt(2026, 1, 1, 0, 0, 0));
        assert_eq!(Precision::Month.floor(t), dt(2026, 3, 1, 0, 0, 0));
        assert_eq!(Precision::Day.floor(t), dt(2026, 3, 15, 0, 0, 0));
        assert_eq!(Precision::Hour.floor(t), dt(2026, 3, 15, 10, 0, 0));
        assert_eq!(Precision::Minute.floor(t), dt(2026, 3, 15, 10, 30, 0));
        assert_eq!(Precision::Second.floor(t), dt(2026, 3, 15, 10, 30, 45));
    }

    #[test]
    fn add_one_month_clamps_like_chrono() {
        let jan31 = dt(2026, 1, 31, 0, 0, 0);
        assert_eq!(
            Precision::Month.add_one(jan31).unwrap(),
            dt(2026, 2, 28, 0, 0, 0)
        );
        assert_eq!(
            Precision::Year.add_one(dt(2024, 2, 29, 0, 0, 0)).unwrap(),
            dt(2025, 2, 28, 0, 0, 0)
        );
    }

    #[test]
    fn add_one_overflows_cleanly_at_max() {
        assert!(Precision::Second
            .add_one(DateTime::<Utc>::MAX_UTC)
            .is_none());
        assert!(Precision::Day.add_one(DateTime::<Utc>::MAX_UTC).is_none());
    }

    #[test]
    fn units_between_months_and_years() {
        let s = dt(2026, 1, 1, 0, 0, 0);
        let e = dt(2026, 4, 1, 0, 0, 0);
        assert_eq!(Precision::Month.units_between(s, e), 3);
        assert_eq!(Precision::Year.units_between(s, dt(2029, 1, 1, 0, 0, 0)), 3);
        assert_eq!(Precision::Day.units_between(s, e), 90);
        assert_eq!(Precision::Hour.units_between(s, e), 90 * 24);
    }
}
