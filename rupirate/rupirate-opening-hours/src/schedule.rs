use std::collections::BTreeMap;
use std::fmt;

use chrono::{
    DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Weekday,
};
use chrono_tz::Tz;

use crate::builder::OpeningHoursBuilder;
use crate::error::OpeningHoursError;
use crate::time::{DateTimeRange, OpeningHoursForDay, SearchOptions, Time, TimeRange};

/// A key in the exceptions map: one full date, or one recurring
/// month/day that repeats every year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ExceptionKey {
    Full(NaiveDate),
    Recurring(u32, u32),
}

impl ExceptionKey {
    /// Format for display and for [`OpeningHours::exceptions`]:
    /// `"YYYY-MM-DD"` for a full date, `"MM-DD"` for a recurring date.
    pub(crate) fn formatted(&self) -> String {
        match self {
            ExceptionKey::Full(date) => date.format("%Y-%m-%d").to_string(),
            ExceptionKey::Recurring(month, day) => format!("{month:02}-{day:02}"),
        }
    }
}

/// Parse an English weekday name, case-insensitively. Full names
/// (`"monday"`) and three-letter abbreviations (`"mon"`) are accepted.
pub(crate) fn parse_weekday_name(s: &str) -> Result<Weekday, OpeningHoursError> {
    match s.trim().to_lowercase().as_str() {
        "monday" | "mon" => Ok(Weekday::Mon),
        "tuesday" | "tue" | "tues" => Ok(Weekday::Tue),
        "wednesday" | "wed" => Ok(Weekday::Wed),
        "thursday" | "thu" | "thur" | "thurs" => Ok(Weekday::Thu),
        "friday" | "fri" => Ok(Weekday::Fri),
        "saturday" | "sat" => Ok(Weekday::Sat),
        "sunday" | "sun" => Ok(Weekday::Sun),
        _ => Err(OpeningHoursError::InvalidDay(s.to_string())),
    }
}

/// Weekday from `num_days_from_monday()` (0 = Monday).
pub(crate) fn weekday_from_monday(n: u32) -> Weekday {
    match n {
        0 => Weekday::Mon,
        1 => Weekday::Tue,
        2 => Weekday::Wed,
        3 => Weekday::Thu,
        4 => Weekday::Fri,
        5 => Weekday::Sat,
        _ => Weekday::Sun,
    }
}

/// Lowercase English weekday name (`"monday"`).
pub(crate) fn weekday_name(day: Weekday) -> &'static str {
    match day {
        Weekday::Mon => "monday",
        Weekday::Tue => "tuesday",
        Weekday::Wed => "wednesday",
        Weekday::Thu => "thursday",
        Weekday::Fri => "friday",
        Weekday::Sat => "saturday",
        Weekday::Sun => "sunday",
    }
}

/// Capitalized English weekday name (`"Monday"`).
pub(crate) fn weekday_name_capitalized(day: Weekday) -> &'static str {
    match day {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    }
}

/// Parse `"YYYY-MM-DD"` (one- or two-digit month and day are accepted;
/// signs and inner whitespace are not).
pub(crate) fn parse_full_date(s: &str) -> Option<NaiveDate> {
    let mut parts = s.trim().split('-');
    let year_s = parts.next()?;
    let month_s = parts.next()?;
    let day_s = parts.next()?;
    if parts.next().is_some()
        || !(4..=6).contains(&year_s.len())
        || !year_s.bytes().all(|b| b.is_ascii_digit())
        || month_s.is_empty()
        || month_s.len() > 2
        || !month_s.bytes().all(|b| b.is_ascii_digit())
        || day_s.is_empty()
        || day_s.len() > 2
        || !day_s.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    NaiveDate::from_ymd_opt(
        year_s.parse().ok()?,
        month_s.parse().ok()?,
        day_s.parse().ok()?,
    )
}

/// Parse `"MM-DD"`, validating the day against a leap year so `02-29`
/// is accepted and `02-30` is not.
pub(crate) fn parse_month_day(s: &str) -> Option<(u32, u32)> {
    let mut parts = s.trim().split('-');
    let month_s = parts.next()?;
    let day_s = parts.next()?;
    if parts.next().is_some()
        || month_s.is_empty()
        || month_s.len() > 2
        || !month_s.bytes().all(|b| b.is_ascii_digit())
        || day_s.is_empty()
        || day_s.len() > 2
        || !day_s.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let month: u32 = month_s.parse().ok()?;
    let day: u32 = day_s.parse().ok()?;
    // 2024 is a leap year, so 02-29 validates.
    NaiveDate::from_ymd_opt(2024, month, day)?;
    Some((month, day))
}

/// Split a range key on `" to "` or `" - "`, or the compact
/// `"MM-DD-MM-DD"` form. Returns the two sides, unparsed.
pub(crate) fn split_range_key(key: &str) -> Option<(String, String)> {
    let key = key.trim();
    if let Some((a, b)) = key.split_once(" to ") {
        return Some((a.trim().to_string(), b.trim().to_string()));
    }
    if let Some((a, b)) = key.split_once(" - ") {
        return Some((a.trim().to_string(), b.trim().to_string()));
    }
    // Compact recurring range: "11-30-12-01".
    let bytes = key.as_bytes();
    if key.len() == 11 && bytes[2] == b'-' && bytes[5] == b'-' && bytes[8] == b'-' {
        return Some((key[..5].to_string(), key[6..].to_string()));
    }
    None
}

/// A weekly opening-hours schedule, with exceptions and filters.
///
/// Build one with [`OpeningHours::builder`] or from a JSON definition
/// with [`OpeningHours::create`]. All naive queries take wall-clock
/// times in the business's timezone: either the caller converts first,
/// or the schedule carries an IANA timezone (see
/// [`set_timezone`](Self::set_timezone)) and the `*_tz` methods are
/// used with `DateTime<Tz>` values.
#[derive(Default)]
pub struct OpeningHours {
    /// Ranges per weekday, indexed by `Weekday::num_days_from_monday()`.
    pub(crate) days: [OpeningHoursForDay; 7],
    /// Exceptions, keyed by full date or recurring month/day.
    pub(crate) exceptions: BTreeMap<ExceptionKey, OpeningHoursForDay>,
    /// Filters, in registration order. The first filter that returns
    /// `Some` decides a date's hours; `None` means "does not apply".
    pub(crate) filters: Vec<crate::OpeningHoursFilter>,
    /// When true, an overnight range counts for `is_open_at` on the
    /// following day. When false (the default), only the range's own
    /// day counts, although [`current_open_range`](Self::current_open_range)
    /// still reports the spill.
    pub(crate) overflow: bool,
    /// IANA timezone the naive times are wall times in.
    pub(crate) timezone: Option<Tz>,
    /// IANA timezone `*_tz` results are converted to.
    pub(crate) output_timezone: Option<Tz>,
    /// Search horizon in days, when set with
    /// [`set_day_limit`](Self::set_day_limit). Unset means 8 days, or
    /// 366 days when any exception is present.
    pub(crate) day_limit: Option<usize>,
}

impl fmt::Debug for OpeningHours {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpeningHours")
            .field("days", &self.days)
            .field("exceptions", &self.exceptions)
            .field("filters", &format_args!("{} filter(s)", self.filters.len()))
            .field("overflow", &self.overflow)
            .field("timezone", &self.timezone)
            .field("output_timezone", &self.output_timezone)
            .field("day_limit", &self.day_limit)
            .finish()
    }
}

impl OpeningHours {
    /// Start building a schedule.
    pub fn builder() -> OpeningHoursBuilder {
        OpeningHoursBuilder::default()
    }

    /// The largest search horizon [`set_day_limit`](Self::set_day_limit)
    /// accepts (about ten years). Larger values are clamped to this, so
    /// a hostile or accidental huge limit cannot make a search walk the
    /// calendar for effectively ever.
    pub const MAX_DAY_LIMIT: usize = 3660;

    /// The effective search horizon in days: the set limit, or 8 days
    /// by default, or 366 days when any exception is present.
    pub fn day_limit(&self) -> usize {
        self.day_limit
            .unwrap_or(if self.exceptions.is_empty() { 8 } else { 366 })
            .min(Self::MAX_DAY_LIMIT)
    }

    /// Set the search horizon in days. The default is 8, or 366 when
    /// any exception is present. Values above
    /// [`MAX_DAY_LIMIT`](Self::MAX_DAY_LIMIT) are clamped; `0` searches
    /// nothing.
    pub fn set_day_limit(&mut self, limit: usize) -> &mut Self {
        self.day_limit = Some(limit.min(Self::MAX_DAY_LIMIT));
        self
    }

    /// Set the IANA timezone the schedule's naive times are wall times
    /// in. Input `DateTime<Tz>` values are converted to this timezone
    /// before querying.
    pub fn set_timezone(&mut self, timezone: Option<Tz>) -> &mut Self {
        self.timezone = timezone;
        self
    }

    /// Set the IANA timezone `*_tz` results are converted to. Unset,
    /// results come back in the input timezone.
    pub fn set_output_timezone(&mut self, timezone: Option<Tz>) -> &mut Self {
        self.output_timezone = timezone;
        self
    }

    /// The business timezone, if one was set.
    pub fn timezone(&self) -> Option<Tz> {
        self.timezone
    }

    /// The output timezone, if one was set.
    pub fn output_timezone(&self) -> Option<Tz> {
        self.output_timezone
    }

    /// Is `overflow` on (overnight ranges spill into the next day for
    /// `is_open_at`)?
    pub fn overflow(&self) -> bool {
        self.overflow
    }

    /// Add a filter. A filter takes a date and returns that date's hours,
    /// or `None` when it does not apply. The first filter returning
    /// `Some` wins, ahead of exceptions and the weekly schedule. Filters
    /// run on every query and are not cached, so keep them fast.
    pub fn add_filter<F>(&mut self, filter: F)
    where
        F: Fn(NaiveDate) -> Option<OpeningHoursForDay> + Send + Sync + 'static,
    {
        self.filters.push(Box::new(filter));
    }

    /// How many filters are installed.
    pub fn filter_count(&self) -> usize {
        self.filters.len()
    }

    /// The effective hours for a date: the first matching filter, else
    /// a full-date exception, else a recurring exception, else the
    /// weekly schedule for that weekday.
    pub fn for_date(&self, date: NaiveDate) -> OpeningHoursForDay {
        self.hours_for_date(date)
    }

    /// The regular hours for a weekday (exceptions and filters do not apply).
    pub fn for_day(&self, day: Weekday) -> OpeningHoursForDay {
        self.days[day.num_days_from_monday() as usize].clone()
    }

    /// The regular hours for a weekday by English name
    /// (`"monday"`, case-insensitive).
    pub fn for_day_name(&self, day: &str) -> Result<OpeningHoursForDay, OpeningHoursError> {
        Ok(self.for_day(parse_weekday_name(day)?))
    }

    /// The regular week as `(weekday, hours)` pairs, Monday first.
    pub fn for_week(&self) -> Vec<(Weekday, OpeningHoursForDay)> {
        (0..7)
            .map(|i| (weekday_from_monday(i), self.days[i as usize].clone()))
            .collect()
    }

    /// The week grouped by identical hours: days sharing the same hours
    /// (and metadata) are listed together, in Monday-to-Sunday order.
    pub fn for_week_combined(&self) -> Vec<(Vec<Weekday>, OpeningHoursForDay)> {
        let mut groups: Vec<(Vec<Weekday>, OpeningHoursForDay)> = Vec::new();
        for (day, hours) in self.for_week() {
            if let Some(group) = groups.iter_mut().find(|(_, h)| *h == hours) {
                group.0.push(day);
            } else {
                groups.push((vec![day], hours));
            }
        }
        groups
    }

    /// The week grouped into runs of adjacent days with identical hours,
    /// Monday to Sunday without wrapping.
    pub fn for_week_consecutive_days(&self) -> Vec<(Vec<Weekday>, OpeningHoursForDay)> {
        let mut groups: Vec<(Vec<Weekday>, OpeningHoursForDay)> = Vec::new();
        for (day, hours) in self.for_week() {
            if let Some(group) = groups.last_mut() {
                if group.1 == hours {
                    group.0.push(day);
                    continue;
                }
            }
            groups.push((vec![day], hours));
        }
        groups
    }

    /// All exceptions as `(key, hours)` pairs, sorted by key: full
    /// dates first (`"YYYY-MM-DD"`), then recurring dates (`"MM-DD"`).
    /// Date ranges given at creation are expanded into single dates.
    pub fn exceptions(&self) -> Vec<(String, OpeningHoursForDay)> {
        self.exceptions
            .iter()
            .map(|(key, day)| (key.formatted(), day.clone()))
            .collect()
    }

    /// The exception dates that are closed all day, as formatted keys.
    pub fn exceptional_closing_dates(&self) -> Vec<String> {
        self.exceptions
            .iter()
            .filter(|(_, day)| day.is_empty())
            .map(|(key, _)| key.formatted())
            .collect()
    }

    /// The weekdays with no regular hours.
    pub fn regular_closing_days(&self) -> Vec<Weekday> {
        self.for_week()
            .into_iter()
            .filter(|(_, hours)| hours.is_empty())
            .map(|(day, _)| day)
            .collect()
    }

    /// The weekdays with no regular hours, as ISO numbers (1 = Monday).
    pub fn regular_closing_days_iso(&self) -> Vec<u32> {
        self.regular_closing_days()
            .into_iter()
            .map(|d| d.num_days_from_monday() + 1)
            .collect()
    }

    /// The opening ranges for a weekday, as `TimeRange` values.
    pub fn ranges_for_day(&self, day: Weekday) -> Vec<TimeRange> {
        self.for_day(day).ranges
    }

    /// Is the business open on a weekday (`"monday"`), a full date
    /// (`"2026-12-25"`, exceptions apply), or a recurring date
    /// (`"12-25"`, in the current year, exceptions apply)? This checks
    /// whether the day has any hours, not a time of day.
    pub fn is_open_on(&self, day: &str) -> Result<bool, OpeningHoursError> {
        let s = day.trim();
        if let Ok(weekday) = parse_weekday_name(s) {
            return Ok(!self.for_day(weekday).is_empty());
        }
        if let Some(date) = parse_full_date(s) {
            return Ok(!self.hours_for_date(date).is_empty());
        }
        if let Some((month, day)) = parse_month_day(s) {
            let year = Local::now().year();
            let date = NaiveDate::from_ymd_opt(year, month, day)
                .ok_or_else(|| OpeningHoursError::InvalidDate(s.to_string()))?;
            return Ok(!self.hours_for_date(date).is_empty());
        }
        Err(OpeningHoursError::InvalidDay(s.to_string()))
    }

    /// The inverse of [`is_open_on`](Self::is_open_on).
    pub fn is_closed_on(&self, day: &str) -> Result<bool, OpeningHoursError> {
        self.is_open_on(day).map(|open| !open)
    }

    /// Is the business open at `at` (local naive time)? A range's start
    /// is inclusive and its end is exclusive. Yesterday's overnight
    /// ranges count only when `overflow` is on.
    pub fn is_open_at(&self, at: NaiveDateTime) -> bool {
        let time = Time::from_naive_time(at.time());
        if self.hours_for_date(at.date()).is_open_at(time) {
            return true;
        }
        if self.overflow {
            if let Some(yesterday) = at.date().checked_sub_signed(Duration::days(1)) {
                if self.hours_for_date(yesterday).is_open_at_night(time) {
                    return true;
                }
            }
        }
        false
    }

    /// The inverse of [`is_open_at`](Self::is_open_at).
    pub fn is_closed_at(&self, at: NaiveDateTime) -> bool {
        !self.is_open_at(at)
    }

    /// Is the business open right now, in the system's local timezone?
    pub fn is_open(&self) -> bool {
        self.is_open_at(Local::now().naive_local())
    }

    /// Is the business closed right now, in the system's local timezone?
    pub fn is_closed(&self) -> bool {
        !self.is_open()
    }

    /// Is the business open around the clock? True only when every
    /// regular and exceptional day is exactly `00:00-24:00` (or
    /// `00:00-00:00`) and no filters are installed.
    pub fn is_always_open(&self) -> bool {
        if !self.filters.is_empty() {
            return false;
        }
        self.days.iter().all(is_full_day) && self.exceptions.values().all(is_full_day)
    }

    /// Is the business closed every day? True only when every regular
    /// and exceptional day is empty and no filters are installed.
    pub fn is_always_closed(&self) -> bool {
        if !self.filters.is_empty() {
            return false;
        }
        self.days.iter().all(|d| d.is_empty()) && self.exceptions.values().all(|d| d.is_empty())
    }

    /// The ranges covering `at`: today's ranges plus yesterday's
    /// overnight ranges spilling past midnight. Empty when closed.
    pub fn for_date_time(&self, at: NaiveDateTime) -> Vec<TimeRange> {
        let time = Time::from_naive_time(at.time());
        let mut ranges: Vec<TimeRange> = self
            .hours_for_date(at.date())
            .iter()
            .filter(|r| r.contains_time(time))
            .cloned()
            .collect();
        if let Some(yesterday) = at.date().checked_sub_signed(Duration::days(1)) {
            ranges.extend(
                self.hours_for_date(yesterday)
                    .iter()
                    .filter(|r| r.contains_night_time(time))
                    .cloned(),
            );
        }
        ranges
    }

    /// The range the business is currently open for, if it is open at
    /// `from`. The start can be yesterday and the end can be tomorrow
    /// for overnight ranges. Unlike `is_open_at`, this reports
    /// yesterday's spill even when `overflow` is off.
    pub fn current_open_range(&self, from: NaiveDateTime) -> Option<DateTimeRange> {
        let time = Time::from_naive_time(from.time());
        let mut start: Option<NaiveDateTime> = None;
        let mut end: Option<NaiveDateTime> = None;
        for range in self.hours_for_date(from.date()).iter() {
            if range.contains_time(time) {
                let Some(start_time) = range.start.to_naive_time() else {
                    continue;
                };
                let s = from.date().and_time(start_time);
                let Some(e) = range_end_datetime(from.date(), range) else {
                    continue;
                };
                start = Some(match start {
                    None => s,
                    Some(prev) => prev.min(s),
                });
                end = Some(match end {
                    None => e,
                    Some(prev) => prev.max(e),
                });
            }
        }
        if let Some(yesterday) = from.date().checked_sub_signed(Duration::days(1)) {
            for range in self.hours_for_date(yesterday).iter() {
                if range.contains_night_time(time) {
                    let Some(start_time) = range.start.to_naive_time() else {
                        continue;
                    };
                    let s = yesterday.and_time(start_time);
                    let Some(e) = range_end_datetime(yesterday, range) else {
                        continue;
                    };
                    start = Some(match start {
                        None => s,
                        Some(prev) => prev.min(s),
                    });
                    end = Some(match end {
                        None => e,
                        Some(prev) => prev.max(e),
                    });
                }
            }
        }
        match (start, end) {
            (Some(s), Some(e)) => Some(DateTimeRange::new(s, e)),
            _ => None,
        }
    }

    /// The start of the range the business is currently open for, if any.
    pub fn current_open_range_start(&self, from: NaiveDateTime) -> Option<NaiveDateTime> {
        self.current_open_range(from).map(|r| r.start())
    }

    /// The end of the range the business is currently open for, if any.
    pub fn current_open_range_end(&self, from: NaiveDateTime) -> Option<NaiveDateTime> {
        self.current_open_range(from).map(|r| r.end())
    }

    /// The next instant at which the business opens, strictly after
    /// `from`: the current range is skipped, so when the business is
    /// open this returns the start of the next range. Searches up to
    /// the day limit ahead; returns `None` when nothing opens in range.
    pub fn next_open_at(&self, from: NaiveDateTime) -> Option<NaiveDateTime> {
        self.next_open_at_with(from, SearchOptions::default())
    }

    /// [`next_open_at`](Self::next_open_at) with a cap and a search
    /// cutoff (see [`SearchOptions`]).
    pub fn next_open_at_with(
        &self,
        from: NaiveDateTime,
        options: SearchOptions,
    ) -> Option<NaiveDateTime> {
        let limit = self.day_limit();
        for offset in 0..limit {
            let date = from
                .date()
                .checked_add_signed(Duration::days(offset as i64))?;
            for range in self.hours_for_date(date).iter() {
                // A range starting at 24:00 cannot exist through the
                // parsing paths; skip it if one was built by hand.
                let Some(start) = range.start.to_naive_time() else {
                    continue;
                };
                let candidate = date.and_time(start);
                if candidate <= from {
                    continue;
                }
                if let Some(until) = options.search_until {
                    if candidate > until {
                        return None;
                    }
                }
                if let Some(cap) = options.cap {
                    if candidate > cap {
                        return Some(cap);
                    }
                }
                return Some(candidate);
            }
        }
        None
    }

    /// The next instant at which the business closes, at or after
    /// `from`. When open, this is the end of the range the business is
    /// in (tomorrow for overnight ranges). When closed, it is the close
    /// after the next opening.
    pub fn next_close_at(&self, from: NaiveDateTime) -> Option<NaiveDateTime> {
        self.next_close_at_with(from, SearchOptions::default())
    }

    /// [`next_close_at`](Self::next_close_at) with a cap and a search
    /// cutoff (see [`SearchOptions`]).
    pub fn next_close_at_with(
        &self,
        from: NaiveDateTime,
        options: SearchOptions,
    ) -> Option<NaiveDateTime> {
        if self.is_open_at(from) {
            let close = self.close_of_open_interval(from)?;
            if let Some(until) = options.search_until {
                if close > until {
                    return None;
                }
            }
            if let Some(cap) = options.cap {
                if close > cap {
                    return Some(cap);
                }
            }
            return Some(close);
        }
        let open = self.next_open_at_with(from, options)?;
        if open <= from {
            // The search stopped at the cap; report the cap.
            return Some(open);
        }
        self.next_close_at_with(open, options)
    }

    /// The latest instant at which the business opened, at or before
    /// `from`. A boundary exactly at `from` counts. Searches up to the
    /// day limit backwards; returns `None` when nothing opened in range.
    pub fn previous_open_at(&self, from: NaiveDateTime) -> Option<NaiveDateTime> {
        self.previous_open_at_with(from, SearchOptions::default())
    }

    /// [`previous_open_at`](Self::previous_open_at) with a cap and a
    /// search cutoff (see [`SearchOptions`]); both act as lower bounds.
    pub fn previous_open_at_with(
        &self,
        from: NaiveDateTime,
        options: SearchOptions,
    ) -> Option<NaiveDateTime> {
        let limit = self.day_limit();
        for offset in 0..limit {
            let date = from
                .date()
                .checked_sub_signed(Duration::days(offset as i64))?;
            for range in self.hours_for_date(date).iter().rev() {
                let Some(start) = range.start.to_naive_time() else {
                    continue;
                };
                let candidate = date.and_time(start);
                if candidate > from {
                    continue;
                }
                if let Some(until) = options.search_until {
                    if candidate < until {
                        return None;
                    }
                }
                if let Some(cap) = options.cap {
                    if candidate < cap {
                        return Some(cap);
                    }
                }
                return Some(candidate);
            }
        }
        None
    }

    /// The latest instant at which the business closed, at or before
    /// `from`. A boundary exactly at `from` counts.
    pub fn previous_close_at(&self, from: NaiveDateTime) -> Option<NaiveDateTime> {
        self.previous_close_at_with(from, SearchOptions::default())
    }

    /// [`previous_close_at`](Self::previous_close_at) with a cap and a
    /// search cutoff (see [`SearchOptions`]); both act as lower bounds.
    pub fn previous_close_at_with(
        &self,
        from: NaiveDateTime,
        options: SearchOptions,
    ) -> Option<NaiveDateTime> {
        let limit = self.day_limit();
        for offset in 0..limit {
            let date = from
                .date()
                .checked_sub_signed(Duration::days(offset as i64))?;
            let mut best: Option<NaiveDateTime> = None;
            // Ends landing on `date`: today's normal ranges, and
            // yesterday's overnight ranges.
            for range in self.hours_for_date(date).iter() {
                if let Some(end) = range_end_datetime(date, range) {
                    if end.date() == date && end <= from {
                        best = Some(match best {
                            None => end,
                            Some(prev) => prev.max(end),
                        });
                    }
                }
            }
            if let Some(yesterday) = date.checked_sub_signed(Duration::days(1)) {
                for range in self.hours_for_date(yesterday).iter() {
                    if let Some(end) = range_end_datetime(yesterday, range) {
                        if end.date() == date && end <= from {
                            best = Some(match best {
                                None => end,
                                Some(prev) => prev.max(end),
                            });
                        }
                    }
                }
            }
            if let Some(candidate) = best {
                if let Some(until) = options.search_until {
                    if candidate < until {
                        return None;
                    }
                }
                if let Some(cap) = options.cap {
                    if candidate < cap {
                        return Some(cap);
                    }
                }
                return Some(candidate);
            }
        }
        None
    }

    /// Open seconds between `start` and `end`, as a signed float.
    /// Reversing the dates reverses the sign. Seconds keep subsecond
    /// precision. With exceptions or filters, spans longer than
    /// [`MAX_DAY_LIMIT`](Self::MAX_DAY_LIMIT) days are counted only
    /// up to that many days from `start` (the walk is per-day);
    /// a plain weekly schedule is counted arithmetically at any span.
    pub fn diff_in_open_seconds(&self, start: NaiveDateTime, end: NaiveDateTime) -> f64 {
        let (start, end, sign) = ordered_pair(start, end);
        sign * self.open_seconds_between(start, end)
    }

    /// Open minutes between `start` and `end`, as a signed float.
    pub fn diff_in_open_minutes(&self, start: NaiveDateTime, end: NaiveDateTime) -> f64 {
        self.diff_in_open_seconds(start, end) / 60.0
    }

    /// Open hours between `start` and `end`, as a signed float.
    pub fn diff_in_open_hours(&self, start: NaiveDateTime, end: NaiveDateTime) -> f64 {
        self.diff_in_open_seconds(start, end) / 3600.0
    }

    /// Open days between `start` and `end`, as a signed float.
    pub fn diff_in_open_days(&self, start: NaiveDateTime, end: NaiveDateTime) -> f64 {
        self.diff_in_open_seconds(start, end) / 86400.0
    }

    /// Closed seconds between `start` and `end`, as a signed float.
    pub fn diff_in_closed_seconds(&self, start: NaiveDateTime, end: NaiveDateTime) -> f64 {
        let (start, end, sign) = ordered_pair(start, end);
        sign * (total_seconds_between(start, end) - self.open_seconds_between(start, end))
    }

    /// Closed minutes between `start` and `end`, as a signed float.
    pub fn diff_in_closed_minutes(&self, start: NaiveDateTime, end: NaiveDateTime) -> f64 {
        self.diff_in_closed_seconds(start, end) / 60.0
    }

    /// Closed hours between `start` and `end`, as a signed float.
    pub fn diff_in_closed_hours(&self, start: NaiveDateTime, end: NaiveDateTime) -> f64 {
        self.diff_in_closed_seconds(start, end) / 3600.0
    }

    /// Closed days between `start` and `end`, as a signed float.
    pub fn diff_in_closed_days(&self, start: NaiveDateTime, end: NaiveDateTime) -> f64 {
        self.diff_in_closed_seconds(start, end) / 86400.0
    }

    /// The close of the open interval containing `from`: the latest end
    /// among the ranges covering `from` (today's, plus yesterday's
    /// spill). `None` when `from` is not inside any range.
    fn close_of_open_interval(&self, from: NaiveDateTime) -> Option<NaiveDateTime> {
        let time = Time::from_naive_time(from.time());
        let mut close: Option<NaiveDateTime> = None;
        for range in self.hours_for_date(from.date()).iter() {
            if range.contains_time(time) {
                let Some(end) = range_end_datetime(from.date(), range) else {
                    continue;
                };
                close = Some(match close {
                    None => end,
                    Some(prev) => prev.max(end),
                });
            }
        }
        if let Some(yesterday) = from.date().checked_sub_signed(Duration::days(1)) {
            for range in self.hours_for_date(yesterday).iter() {
                if range.contains_night_time(time) {
                    let Some(end) = range_end_datetime(yesterday, range) else {
                        continue;
                    };
                    close = Some(match close {
                        None => end,
                        Some(prev) => prev.max(end),
                    });
                }
            }
        }
        close
    }

    /// Open seconds between `start` and `end`, with `start <= end`.
    ///
    /// With no exceptions and no filters the schedule repeats weekly, so
    /// whole weeks in the middle of a long span are counted
    /// arithmetically and only the partial head and tail are walked day
    /// by day. With exceptions or filters every day in the span is
    /// walked (one iteration per day, constant extra memory).
    fn open_seconds_between(&self, start: NaiveDateTime, end: NaiveDateTime) -> f64 {
        if start >= end {
            return 0.0;
        }
        if self.filters.is_empty() && self.exceptions.is_empty() && (end - start).num_days() > 14 {
            if let Some(total) = self.open_seconds_weekly(start, end) {
                return total;
            }
        }
        // Per-day walk cap: a millennia-long span with one
        // exception must not walk every day in it.
        let end = if (end - start).num_days() > Self::MAX_DAY_LIMIT as i64 {
            start
                .checked_add_signed(Duration::days(Self::MAX_DAY_LIMIT as i64))
                .unwrap_or(end)
                .min(end)
        } else {
            end
        };
        self.open_seconds_walk(start, end)
    }

    /// Weekly-arithmetic form of [`open_seconds_between`], for a plain
    /// weekly schedule. Splits the span at Monday midnights: head and
    /// tail are walked, whole weeks between them are multiplied. The
    /// segments are disjoint half-open intervals, so an overnight range
    /// crossing a split is counted once in each segment it touches and
    /// never twice. `None` when the calendar arithmetic overflows, in
    /// which case the caller falls back to walking.
    fn open_seconds_weekly(&self, start: NaiveDateTime, end: NaiveDateTime) -> Option<f64> {
        let midnight = NaiveTime::default();
        // First Monday midnight at or after `start`.
        let start_offset = start.date().weekday().num_days_from_monday() as i64;
        let first_monday_date = if start_offset == 0 && start.time() == midnight {
            start.date()
        } else {
            start
                .date()
                .checked_add_signed(Duration::days(7 - start_offset))?
        };
        let first_monday = first_monday_date.and_time(midnight);
        // Last Monday midnight at or before `end`.
        let end_offset = end.date().weekday().num_days_from_monday() as i64;
        let last_monday = end
            .date()
            .checked_sub_signed(Duration::days(end_offset))?
            .and_time(midnight);
        if last_monday <= first_monday {
            return None;
        }
        let weeks = (last_monday - first_monday).num_days() / 7;
        if weeks < 1 {
            return None;
        }
        let one_week_end = first_monday.checked_add_signed(Duration::days(7))?;
        let weekly = self.open_seconds_walk(first_monday, one_week_end);
        Some(
            self.open_seconds_walk(start, first_monday)
                + weeks as f64 * weekly
                + self.open_seconds_walk(last_monday, end),
        )
    }

    /// Open seconds between `start` and `end` (`start <= end`), walking
    /// each day in the span. Ranges are generated in start order (dates
    /// ascend, ranges within a day are sorted), so the union is summed
    /// streaming, with no interval list: overlapping ranges (a spill
    /// plus a same-day range) are never double-counted.
    fn open_seconds_walk(&self, start: NaiveDateTime, end: NaiveDateTime) -> f64 {
        if start >= end {
            return 0.0;
        }
        let mut total = 0.0;
        let mut current: Option<(NaiveDateTime, NaiveDateTime)> = None;
        let mut date = start
            .date()
            .checked_sub_signed(Duration::days(1))
            .unwrap_or(start.date());
        loop {
            for range in self.hours_for_date(date).iter() {
                let Some(start_time) = range.start.to_naive_time() else {
                    continue;
                };
                let range_start = date.and_time(start_time);
                if let Some(range_end) = range_end_datetime(date, range) {
                    let clipped_start = range_start.max(start);
                    let clipped_end = range_end.min(end);
                    if clipped_start < clipped_end {
                        match current {
                            None => current = Some((clipped_start, clipped_end)),
                            Some((cs, ce)) => {
                                if clipped_start <= ce {
                                    current = Some((cs, ce.max(clipped_end)));
                                } else {
                                    total += duration_seconds(ce - cs);
                                    current = Some((clipped_start, clipped_end));
                                }
                            }
                        }
                    }
                }
            }
            if date >= end.date() {
                break;
            }
            match date.checked_add_signed(Duration::days(1)) {
                Some(next) => date = next,
                None => break,
            }
        }
        if let Some((cs, ce)) = current {
            total += duration_seconds(ce - cs);
        }
        total
    }

    /// The effective hours for a date: the first matching filter, else
    /// a full-date exception, else a recurring exception, else the
    /// weekly schedule for that weekday.
    pub(crate) fn hours_for_date(&self, date: NaiveDate) -> OpeningHoursForDay {
        for filter in &self.filters {
            if let Some(day) = filter(date) {
                return day;
            }
        }
        if let Some(day) = self.exceptions.get(&ExceptionKey::Full(date)) {
            return day.clone();
        }
        if let Some(day) = self
            .exceptions
            .get(&ExceptionKey::Recurring(date.month(), date.day()))
        {
            return day.clone();
        }
        self.days[date.weekday().num_days_from_monday() as usize].clone()
    }

    /// Convert an input `DateTime<Tz>` to naive wall time in the
    /// business timezone (or the input's own timezone when no business
    /// timezone is set).
    fn to_business_naive(&self, at: DateTime<Tz>) -> NaiveDateTime {
        match self.timezone {
            Some(tz) => at.with_timezone(&tz).naive_local(),
            None => at.naive_local(),
        }
    }

    /// Convert naive wall time in the business timezone back to a
    /// `DateTime<Tz>`, in the output timezone when one is set, else in
    /// the input timezone. Returns `None` when the local time does not
    /// exist (a daylight-saving gap).
    fn to_output_datetime(&self, naive: NaiveDateTime, input_tz: Tz) -> Option<DateTime<Tz>> {
        let base_tz = self.timezone.unwrap_or(input_tz);
        let out_tz = self.output_timezone.unwrap_or(input_tz);
        base_tz
            .from_local_datetime(&naive)
            .earliest()
            .map(|dt| dt.with_timezone(&out_tz))
    }

    /// Is the business open at `at`? `at` is converted to the business
    /// timezone first when one is set.
    pub fn is_open_at_tz(&self, at: DateTime<Tz>) -> bool {
        self.is_open_at(self.to_business_naive(at))
    }

    /// The inverse of [`is_open_at_tz`](Self::is_open_at_tz).
    pub fn is_closed_at_tz(&self, at: DateTime<Tz>) -> bool {
        !self.is_open_at_tz(at)
    }

    /// The next opening strictly after `from`, as a `DateTime<Tz>`.
    /// Candidates that fall in a daylight-saving gap are skipped.
    pub fn next_open_at_tz(&self, from: DateTime<Tz>) -> Option<DateTime<Tz>> {
        let naive_from = self.to_business_naive(from);
        let input_tz = from.timezone();
        let limit = self.day_limit();
        for offset in 0..limit {
            let date = naive_from
                .date()
                .checked_add_signed(Duration::days(offset as i64))?;
            for range in self.hours_for_date(date).iter() {
                let Some(start_time) = range.start.to_naive_time() else {
                    continue;
                };
                let candidate = date.and_time(start_time);
                if candidate <= naive_from {
                    continue;
                }
                if let Some(dt) = self.to_output_datetime(candidate, input_tz) {
                    return Some(dt);
                }
                // The candidate falls in a daylight-saving gap; skip it.
            }
        }
        None
    }

    /// The next closing at or after `from`, as a `DateTime<Tz>`.
    /// Returns `None` when the closing falls in a daylight-saving gap.
    pub fn next_close_at_tz(&self, from: DateTime<Tz>) -> Option<DateTime<Tz>> {
        let naive = self.next_close_at(self.to_business_naive(from))?;
        self.to_output_datetime(naive, from.timezone())
    }

    /// The latest opening at or before `from`, as a `DateTime<Tz>`.
    /// Returns `None` when the opening falls in a daylight-saving gap.
    pub fn previous_open_at_tz(&self, from: DateTime<Tz>) -> Option<DateTime<Tz>> {
        let naive = self.previous_open_at(self.to_business_naive(from))?;
        self.to_output_datetime(naive, from.timezone())
    }

    /// The latest closing at or before `from`, as a `DateTime<Tz>`.
    /// Returns `None` when the closing falls in a daylight-saving gap.
    pub fn previous_close_at_tz(&self, from: DateTime<Tz>) -> Option<DateTime<Tz>> {
        let naive = self.previous_close_at(self.to_business_naive(from))?;
        self.to_output_datetime(naive, from.timezone())
    }

    /// The range the business is currently open for, as timezone-aware
    /// endpoints, if it is open at `from`. Returns `None` when an
    /// endpoint falls in a daylight-saving gap.
    pub fn current_open_range_tz(
        &self,
        from: DateTime<Tz>,
    ) -> Option<(DateTime<Tz>, DateTime<Tz>)> {
        let range = self.current_open_range(self.to_business_naive(from))?;
        let input_tz = from.timezone();
        let start = self.to_output_datetime(range.start(), input_tz)?;
        let end = self.to_output_datetime(range.end(), input_tz)?;
        Some((start, end))
    }
}

/// Is this day open around the clock (`00:00-24:00` or `00:00-00:00`)?
pub(crate) fn is_full_day(day: &OpeningHoursForDay) -> bool {
    day.is_full_day()
}

/// The closing instant of a range that starts on `day`: same-day end,
/// or midnight starting the next day for `24:00` and overnight ends.
/// Returns `None` at the far end of the calendar.
pub(crate) fn range_end_datetime(day: NaiveDate, range: &TimeRange) -> Option<NaiveDateTime> {
    if range.end > range.start && range.end != Time::END_OF_DAY {
        Some(day.and_time(range.end.to_naive_time().unwrap()))
    } else if range.end == Time::END_OF_DAY {
        let next = day.checked_add_signed(Duration::days(1))?;
        Some(next.and_time(NaiveTime::default()))
    } else {
        // Overnight: the end time belongs to the next day.
        let next = day.checked_add_signed(Duration::days(1))?;
        Some(next.and_time(range.end.to_naive_time().unwrap_or_default()))
    }
}

/// Order a pair of datetimes and remember whether they were swapped.
fn ordered_pair(start: NaiveDateTime, end: NaiveDateTime) -> (NaiveDateTime, NaiveDateTime, f64) {
    if start <= end {
        (start, end, 1.0)
    } else {
        (end, start, -1.0)
    }
}

/// A positive duration in seconds, as a float with subsecond precision.
fn duration_seconds(duration: Duration) -> f64 {
    duration.num_seconds() as f64 + duration.subsec_nanos() as f64 / 1_000_000_000.0
}

/// Total seconds between two datetimes, with `start <= end`.
fn total_seconds_between(start: NaiveDateTime, end: NaiveDateTime) -> f64 {
    duration_seconds(end - start)
}
