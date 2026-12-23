//! Five-field cron expressions in UTC, as the framework scheduler
//! evaluates them.
//!
//! The framework exposes each task's expression on its scheduler
//! events but no way to ask when that expression fires, so pulse
//! evaluates it here: minute, hour, day of month, month, and day
//! of week, with lists, ranges, steps, month and weekday names,
//! and the `L`, `W`, and `#` calendar forms. When both day fields
//! are restricted a day matching either field fires, matching the
//! framework. An expression this parser cannot read is an error,
//! never a guess: the task still records its runs and reports an
//! unknown state rather than a wrong next run.

use std::collections::BTreeSet;

/// A parsed cron expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cron {
    minutes: BTreeSet<u8>,
    hours: BTreeSet<u8>,
    month_days: MonthDays,
    months: BTreeSet<u8>,
    week_days: WeekDays,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MonthDays {
    Any,
    /// Plain days plus calendar forms, matched as a union.
    Restricted {
        days: BTreeSet<u8>,
        last: bool,
        last_weekday: bool,
        nearest_weekday: BTreeSet<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum WeekDays {
    Any,
    Restricted {
        days: BTreeSet<u8>,
        /// `5L`: the last Friday of the month.
        last_of: BTreeSet<u8>,
        /// `5#3`: the third Friday of the month.
        nth: BTreeSet<(u8, u8)>,
    },
}

const MONTH_NAMES: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];
const WEEKDAY_NAMES: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];

impl Cron {
    /// Parse a five-field expression.
    ///
    /// # Errors
    ///
    /// A message naming the field that could not be read.
    pub fn parse(expression: &str) -> Result<Self, String> {
        if expression.len() > 512 {
            return Err("a cron expression is at most 512 characters".to_owned());
        }
        let fields: Vec<&str> = expression.split_whitespace().collect();
        if fields.len() != 5 {
            return Err("a cron expression has exactly five fields".to_owned());
        }
        Ok(Self {
            minutes: parse_field(fields[0], 0, 59, &[]).map_err(|e| format!("minute: {e}"))?,
            hours: parse_field(fields[1], 0, 23, &[]).map_err(|e| format!("hour: {e}"))?,
            month_days: parse_month_days(fields[2]).map_err(|e| format!("day of month: {e}"))?,
            months: parse_field(fields[3], 1, 12, &MONTH_NAMES)
                .map_err(|e| format!("month: {e}"))?,
            week_days: parse_week_days(fields[4]).map_err(|e| format!("day of week: {e}"))?,
        })
    }

    /// The first firing strictly after `after`, Unix seconds, or
    /// `None` when none fires within five years (February 31st).
    #[must_use]
    pub fn next_after(&self, after: i64) -> Option<i64> {
        self.scan(after, true)
    }

    /// The last firing at or before `at`, Unix seconds, or `None`
    /// when none fired within the previous five years.
    #[must_use]
    pub fn previous_at_or_before(&self, at: i64) -> Option<i64> {
        self.scan(at, false)
    }

    fn scan(&self, from: i64, forward: bool) -> Option<i64> {
        // Walk day by day; a firing day contributes its sorted
        // hour/minute pairs. Five years covers leap-day schedules
        // and bounds impossible ones.
        let start_day = from.div_euclid(86_400);
        for offset in 0..=5 * 366 {
            let day = if forward {
                start_day.saturating_add(offset)
            } else {
                start_day.saturating_sub(offset)
            };
            if !self.day_matches(day) {
                continue;
            }
            let mut times: Vec<i64> = self
                .hours
                .iter()
                .flat_map(|hour| {
                    self.minutes.iter().map(move |minute| {
                        day.saturating_mul(86_400)
                            .saturating_add(i64::from(*hour) * 3600 + i64::from(*minute) * 60)
                    })
                })
                .collect();
            if forward {
                times.sort_unstable();
                if let Some(at) = times.into_iter().find(|at| *at > from) {
                    return Some(at);
                }
            } else {
                times.sort_unstable_by(|a, b| b.cmp(a));
                if let Some(at) = times.into_iter().find(|at| *at <= from) {
                    return Some(at);
                }
            }
        }
        None
    }

    fn day_matches(&self, day: i64) -> bool {
        let (_year, month, month_day) = civil_from_days(day);
        if !self.months.contains(&month) {
            return false;
        }
        let month_day_matches = match &self.month_days {
            MonthDays::Any => None,
            MonthDays::Restricted {
                days,
                last,
                last_weekday,
                nearest_weekday,
            } => {
                let last_day = days_in_month(day);
                Some(
                    days.contains(&month_day)
                        || (*last && month_day == last_day)
                        || (*last_weekday && month_day == last_weekday_of_month(day))
                        || nearest_weekday
                            .iter()
                            .any(|target| month_day == nearest_weekday_of(day, *target)),
                )
            }
        };
        let week_day_matches = match &self.week_days {
            WeekDays::Any => None,
            WeekDays::Restricted { days, last_of, nth } => {
                let weekday = weekday_of(day);
                Some(
                    days.contains(&weekday)
                        || (last_of.contains(&weekday) && month_day + 7 > days_in_month(day))
                        || nth.contains(&(weekday, (month_day - 1) / 7 + 1)),
                )
            }
        };
        // Both day fields restricted: either match fires, as the
        // framework scheduler does.
        match (month_day_matches, week_day_matches) {
            (Some(a), Some(b)) => a || b,
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => true,
        }
    }
}

/// One plain field: `*`, values, ranges, lists, and steps.
fn parse_field(field: &str, min: u8, max: u8, names: &[&str]) -> Result<BTreeSet<u8>, String> {
    let mut values = BTreeSet::new();
    for item in field.split(',') {
        let (range, step) = match item.split_once('/') {
            Some((range, step)) => {
                let step: u8 = step
                    .parse()
                    .map_err(|_| format!("`{item}` has no valid step"))?;
                if step == 0 {
                    return Err(format!("`{item}` steps by zero"));
                }
                (range, step)
            }
            None => (item, 1),
        };
        let (low, high) = if range == "*" {
            (min, max)
        } else if let Some((low, high)) = range.split_once('-') {
            (
                parse_value(low, min, max, names)?,
                parse_value(high, min, max, names)?,
            )
        } else {
            let value = parse_value(range, min, max, names)?;
            // `2/5` means from 2 to the field maximum, as cron
            // reads it; a bare value without a step is itself.
            if item.contains('/') {
                (value, max)
            } else {
                (value, value)
            }
        };
        if low > high {
            return Err(format!("`{item}` runs backwards"));
        }
        let mut value = low;
        while value <= high {
            values.insert(value);
            match value.checked_add(step) {
                Some(next) => value = next,
                None => break,
            }
        }
    }
    if values.is_empty() {
        return Err(format!("`{field}` selects nothing"));
    }
    Ok(values)
}

fn parse_value(value: &str, min: u8, max: u8, names: &[&str]) -> Result<u8, String> {
    let upper = value.to_ascii_uppercase();
    let parsed = if let Some(index) = names.iter().position(|name| *name == upper) {
        // Month names start at 1, weekday names at 0; the field
        // minimum carries that offset.
        min + index as u8
    } else {
        value
            .parse::<u8>()
            .map_err(|_| format!("`{value}` is not a value"))?
    };
    if parsed < min || parsed > max {
        return Err(format!("`{value}` is outside {min} to {max}"));
    }
    Ok(parsed)
}

fn parse_month_days(field: &str) -> Result<MonthDays, String> {
    if field == "*" {
        return Ok(MonthDays::Any);
    }
    let mut days = BTreeSet::new();
    let mut last = false;
    let mut last_weekday = false;
    let mut nearest_weekday = BTreeSet::new();
    for item in field.split(',') {
        let upper = item.to_ascii_uppercase();
        if upper == "L" {
            last = true;
        } else if upper == "LW" || upper == "WL" {
            last_weekday = true;
        } else if let Some(day) = upper.strip_suffix('W') {
            nearest_weekday.insert(parse_value(day, 1, 31, &[])?);
        } else if upper.contains('L') || upper.contains('W') || upper.contains('#') {
            return Err(format!("`{item}` is not a day form pulse can read"));
        } else {
            days.extend(parse_field(item, 1, 31, &[])?);
        }
    }
    Ok(MonthDays::Restricted {
        days,
        last,
        last_weekday,
        nearest_weekday,
    })
}

fn parse_week_days(field: &str) -> Result<WeekDays, String> {
    if field == "*" {
        return Ok(WeekDays::Any);
    }
    let mut days = BTreeSet::new();
    let mut last_of = BTreeSet::new();
    let mut nth = BTreeSet::new();
    for item in field.split(',') {
        let upper = item.to_ascii_uppercase();
        if let Some((day, count)) = upper.split_once('#') {
            let weekday = parse_weekday(day)?;
            let count: u8 = count
                .parse()
                .map_err(|_| format!("`{item}` has no valid count"))?;
            if !(1..=5).contains(&count) {
                return Err(format!("`{item}` counts outside 1 to 5"));
            }
            nth.insert((weekday, count));
        } else if let Some(day) = upper.strip_suffix('L') {
            if day.is_empty() {
                // A bare `L` here is ambiguous between dialects;
                // refuse it rather than guess a weekday.
                return Err(
                    "a bare `L` day of week is ambiguous; name the day, as in `5L`".to_owned(),
                );
            }
            last_of.insert(parse_weekday(day)?);
        } else if upper.contains('W') {
            return Err(format!("`{item}` is not a weekday form pulse can read"));
        } else {
            // 7 is Sunday, as cron allows.
            for value in parse_field(item, 0, 7, &WEEKDAY_NAMES)? {
                days.insert(value % 7);
            }
        }
    }
    Ok(WeekDays::Restricted { days, last_of, nth })
}

fn parse_weekday(value: &str) -> Result<u8, String> {
    Ok(parse_value(value, 0, 7, &WEEKDAY_NAMES)? % 7)
}

/// Days since the Unix epoch to a civil date. Howard Hinnant's
/// algorithm, valid far beyond any schedule horizon.
fn civil_from_days(days: i64) -> (i64, u8, u8) {
    let z = days.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let month_day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u8;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u8;
    (if month <= 2 { year + 1 } else { year }, month, month_day)
}

fn days_in_month(day: i64) -> u8 {
    let (year, month, _) = civil_from_days(day);
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
                29
            } else {
                28
            }
        }
    }
}

/// Sunday is 0. The epoch day was a Thursday.
fn weekday_of(day: i64) -> u8 {
    (day + 4).rem_euclid(7) as u8
}

fn last_weekday_of_month(day: i64) -> u8 {
    let last = days_in_month(day);
    let (_, _, month_day) = civil_from_days(day);
    let last_weekday = weekday_of(day + i64::from(last - month_day));
    match last_weekday {
        0 => last - 2,
        6 => last - 1,
        _ => last,
    }
}

/// The weekday nearest `target` within the same month, as `15W`
/// reads: a Saturday moves back to Friday, a Sunday forward to
/// Monday, never across a month boundary.
fn nearest_weekday_of(day: i64, target: u8) -> u8 {
    let last = days_in_month(day);
    let target = target.min(last);
    let (_, _, month_day) = civil_from_days(day);
    let weekday = weekday_of(day + i64::from(target) - i64::from(month_day));
    match weekday {
        6 if target > 1 => target - 1,
        6 => target + 2,
        0 if target < last => target + 1,
        0 => target - 2,
        _ => target,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-21 00:00:00 UTC, a Monday.
    const MONDAY: i64 = 1_797_811_200;

    #[test]
    fn daily_and_stepped_expressions() {
        let daily = Cron::parse("30 8 * * *").unwrap();
        assert_eq!(daily.next_after(MONDAY), Some(MONDAY + 8 * 3600 + 1800));
        assert_eq!(
            daily.next_after(MONDAY + 8 * 3600 + 1800),
            Some(MONDAY + 86_400 + 8 * 3600 + 1800)
        );
        assert_eq!(
            daily.previous_at_or_before(MONDAY + 3600),
            Some(MONDAY - 86_400 + 8 * 3600 + 1800)
        );

        let stepped = Cron::parse("*/15 8-17 * * MON-FRI").unwrap();
        assert_eq!(stepped.next_after(MONDAY), Some(MONDAY + 8 * 3600));
        // Friday evening rolls to Monday morning.
        let friday_evening = MONDAY + 4 * 86_400 + 17 * 3600 + 45 * 60;
        assert_eq!(
            stepped.next_after(friday_evening),
            Some(MONDAY + 7 * 86_400 + 8 * 3600)
        );
    }

    #[test]
    fn day_fields_union_when_both_restricted() {
        // The 1st of the month or any Monday, at midnight. From
        // Monday 2026-12-21 the next firing is Monday the 28th,
        // not January 1st.
        let cron = Cron::parse("0 0 1 * 1").unwrap();
        assert_eq!(cron.next_after(MONDAY), Some(MONDAY + 7 * 86_400));
        // From December 29th, January 1st (a Friday) fires.
        assert_eq!(
            cron.next_after(MONDAY + 8 * 86_400),
            Some(MONDAY + 11 * 86_400)
        );
    }

    #[test]
    fn calendar_forms() {
        // Last day of December 2026.
        let last = Cron::parse("0 0 L * *").unwrap();
        assert_eq!(last.next_after(MONDAY), Some(MONDAY + 10 * 86_400));
        // Third Friday of January 2027 is the 15th.
        let nth = Cron::parse("0 0 * * 5#3").unwrap();
        assert_eq!(
            nth.next_after(MONDAY + 11 * 86_400),
            Some(MONDAY + 25 * 86_400)
        );
        // Last Friday of December 2026 is the 25th.
        let last_friday = Cron::parse("0 0 * * 5L").unwrap();
        assert_eq!(last_friday.next_after(MONDAY), Some(MONDAY + 4 * 86_400));
        // Leap day.
        let leap = Cron::parse("0 0 29 2 *").unwrap();
        let jan_2027 = MONDAY + 11 * 86_400;
        assert_eq!(
            leap.next_after(jan_2027),
            Some(jan_2027 + (365 + 59) * 86_400)
        );
        // Impossible dates never fire.
        assert_eq!(Cron::parse("0 0 31 2 *").unwrap().next_after(MONDAY), None);
    }

    #[test]
    fn names_sunday_and_rejections() {
        assert_eq!(
            Cron::parse("0 9 * JAN MON").unwrap().next_after(MONDAY),
            Cron::parse("0 9 * 1 1").unwrap().next_after(MONDAY)
        );
        // 7 and 0 are both Sunday.
        assert_eq!(
            Cron::parse("0 0 * * 7").unwrap().next_after(MONDAY),
            Some(MONDAY + 6 * 86_400)
        );
        for bad in [
            "",
            "* * * *",
            "60 * * * *",
            "*/0 * * * *",
            "0 0 * * FUNDAY",
            "0 0 * * L",
            "0 0 32 * *",
            "@daily",
            "0 0 * * 5#6",
            "5-2 * * * *",
        ] {
            assert!(Cron::parse(bad).is_err(), "{bad}");
        }
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn audit_extreme_times_do_not_overflow() {
        let cron = Cron::parse("0 8 * * *").unwrap();
        let _ = cron.next_after(i64::MAX);
        let _ = cron.previous_at_or_before(i64::MIN);
        let _ = cron.next_after(i64::MAX - 3600);
    }

    #[test]
    fn audit_huge_expression_is_refused() {
        let huge = format!("{} * * * *", vec!["1"; 100_000].join(","));
        assert!(Cron::parse(&huge).is_err());
    }
}
