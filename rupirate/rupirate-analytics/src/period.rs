//! A date range for an analytics query.

use chrono::{Duration, Months, NaiveDate, Utc};

/// A date range, in `YYYY-MM-DD` strings as the GA4 API expects.
///
/// `days`, `months`, and `years` all end today and count back that many
/// calendar units, so `days(7)` covers today and the six days before it.
/// `create` builds an explicit range and rejects a reversed or malformed
/// one instead of letting the GA4 API return a 400 for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyticsPeriod {
    pub start_date: String,
    pub end_date: String,
}

impl AnalyticsPeriod {
    pub fn new(start_date: impl Into<String>, end_date: impl Into<String>) -> Self {
        Self {
            start_date: start_date.into(),
            end_date: end_date.into(),
        }
    }

    /// An explicit range. Both dates must be `YYYY-MM-DD` and the start
    /// must not be after the end.
    pub fn create(
        start_date: impl Into<String>,
        end_date: impl Into<String>,
    ) -> laravel::Result<Self> {
        let period = Self::new(start_date, end_date);
        period.validate()?;
        Ok(period)
    }

    /// Check both dates parse as `YYYY-MM-DD` and the start is not after
    /// the end. Report methods run this before any request so a bad
    /// period fails fast with a readable error.
    pub fn validate(&self) -> laravel::Result<()> {
        let start = parse_date(&self.start_date)?;
        let end = parse_date(&self.end_date)?;
        if start > end {
            return Err(laravel::Error::msg(format!(
                "Analytics period start date {} is after end date {}",
                self.start_date, self.end_date
            )));
        }
        Ok(())
    }

    /// The last `days` days, ending today. Capped at 100 years so a
    /// hostile value cannot overflow the date arithmetic.
    pub fn days(days: i64) -> Self {
        let today = Utc::now().date_naive();
        let start = today - Duration::days(days.clamp(1, 36_500) - 1);
        Self {
            start_date: start.format("%Y-%m-%d").to_string(),
            end_date: today.format("%Y-%m-%d").to_string(),
        }
    }

    /// The last `months` months, ending today. The start clamps to the
    /// last valid day of shorter months, so `months(1)` from 2026-03-31
    /// starts 2026-02-28. Capped at 100 years.
    pub fn months(months: i64) -> Self {
        let today = Utc::now().date_naive();
        let months = months.clamp(1, 1200);
        let start = today
            .checked_sub_months(Months::new(months as u32))
            .unwrap_or_else(|| today - Duration::days(30 * months));
        Self {
            start_date: start.format("%Y-%m-%d").to_string(),
            end_date: today.format("%Y-%m-%d").to_string(),
        }
    }

    /// The last `years` years, ending today. The start clamps to the last
    /// valid day, so `years(1)` from 2028-02-29 starts 2027-02-28.
    /// Capped at 100 years.
    pub fn years(years: i64) -> Self {
        let today = Utc::now().date_naive();
        let years = years.clamp(1, 100);
        let start = today
            .checked_sub_months(Months::new((years * 12) as u32))
            .unwrap_or_else(|| today - Duration::days(365 * years));
        Self {
            start_date: start.format("%Y-%m-%d").to_string(),
            end_date: today.format("%Y-%m-%d").to_string(),
        }
    }

    /// The last 7 days, ending today.
    pub fn week() -> Self {
        Self::days(7)
    }

    /// The last 30 days, ending today.
    pub fn month() -> Self {
        Self::days(30)
    }
}

fn parse_date(value: &str) -> laravel::Result<NaiveDate> {
    // Strict shape first: chrono's parser also accepts `2026-2-1`,
    // which the GA4 API rejects. Only zero-padded YYYY-MM-DD passes.
    let shape_ok = value.len() == 10
        && value.as_bytes()[4] == b'-'
        && value.as_bytes()[7] == b'-'
        && value
            .bytes()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit());
    if !shape_ok {
        return Err(laravel::Error::msg(format!(
            "Analytics period date '{value}' is not a YYYY-MM-DD date"
        )));
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| {
        laravel::Error::msg(format!(
            "Analytics period date '{value}' is not a YYYY-MM-DD date"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_builds_a_range_ending_today() {
        let period = AnalyticsPeriod::days(7);
        let today = Utc::now().date_naive().format("%Y-%m-%d").to_string();
        assert_eq!(period.end_date, today);
        assert_eq!(period.start_date.len(), 10);
        assert!(period.start_date < period.end_date);
    }

    #[test]
    fn days_clamps_to_one() {
        let period = AnalyticsPeriod::days(0);
        assert_eq!(period.start_date, period.end_date);
    }

    #[test]
    fn extreme_ranges_do_not_overflow() {
        // Hostile values must clamp, never panic in the date arithmetic.
        for period in [
            AnalyticsPeriod::days(i64::MAX),
            AnalyticsPeriod::days(i64::MIN),
            AnalyticsPeriod::months(i64::MAX),
            AnalyticsPeriod::months(i64::MIN),
            AnalyticsPeriod::years(i64::MAX),
            AnalyticsPeriod::years(i64::MIN),
        ] {
            assert!(period.validate().is_ok());
            assert!(period.start_date <= period.end_date);
        }
    }

    #[test]
    fn months_and_years_end_today() {
        let today = Utc::now().date_naive().format("%Y-%m-%d").to_string();
        assert_eq!(AnalyticsPeriod::months(6).end_date, today);
        assert_eq!(AnalyticsPeriod::years(1).end_date, today);
        assert!(AnalyticsPeriod::months(6).start_date < today);
        assert!(AnalyticsPeriod::years(1).start_date < today);
    }

    #[test]
    fn create_rejects_reversed_and_malformed_ranges() {
        assert!(AnalyticsPeriod::create("2026-12-01", "2026-12-07").is_ok());
        assert!(AnalyticsPeriod::create("2026-12-07", "2026-12-01").is_err());
        assert!(AnalyticsPeriod::create("2026-13-01", "2026-12-07").is_err());
        assert!(AnalyticsPeriod::create("01/12/2026", "2026-12-07").is_err());
        assert!(AnalyticsPeriod::create("2026-2-1", "2026-12-07").is_err());
        // A single day is a valid range.
        assert!(AnalyticsPeriod::create("2026-12-01", "2026-12-01").is_ok());
    }
}
