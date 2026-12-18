use std::fmt;

/// A calendar decomposition of a period's effective length.
///
/// `years`, `months` and `days` are whole calendar units; `hours`,
/// `minutes` and `seconds` are the remaining time of day. The fields
/// always add back up to the period's effective interval, so
/// `2026-01-31` to `2026-03-29` decomposes as 1 month and 30 days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PeriodDuration {
    /// Whole calendar years.
    pub years: i64,
    /// Whole calendar months after the years.
    pub months: i64,
    /// Whole days after the years and months.
    pub days: i64,
    /// Whole hours after the days.
    pub hours: i64,
    /// Whole minutes after the hours.
    pub minutes: i64,
    /// Whole seconds after the minutes.
    pub seconds: i64,
}

impl PeriodDuration {
    /// A zero decomposition.
    pub fn zero() -> Self {
        Self {
            years: 0,
            months: 0,
            days: 0,
            hours: 0,
            minutes: 0,
            seconds: 0,
        }
    }

    /// `true` when every field is zero.
    pub fn is_zero(&self) -> bool {
        *self == Self::zero()
    }
}

impl fmt::Display for PeriodDuration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<String> = Vec::new();
        if self.years != 0 {
            parts.push(format!("{}y", self.years));
        }
        if self.months != 0 {
            parts.push(format!("{}mo", self.months));
        }
        if self.days != 0 {
            parts.push(format!("{}d", self.days));
        }
        if self.hours != 0 {
            parts.push(format!("{}h", self.hours));
        }
        if self.minutes != 0 {
            parts.push(format!("{}m", self.minutes));
        }
        if self.seconds != 0 {
            parts.push(format!("{}s", self.seconds));
        }
        if parts.is_empty() {
            parts.push("0s".to_string());
        }
        write!(f, "{}", parts.join(" "))
    }
}
