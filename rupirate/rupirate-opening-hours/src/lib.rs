//! Business opening-hours logic: is it open now, when does it open next.
//!
//! Build a weekly schedule with [`OpeningHours::builder`], one or more
//! time ranges per weekday, then ask [`OpeningHours::is_open_at`] or
//! [`OpeningHours::next_open_at`]. Times are naive local times: the
//! caller supplies the local `NaiveDateTime` for the business's timezone,
//! or sets an IANA timezone and uses the `*_tz` methods with
//! `DateTime<Tz>` values. Ranges may cross midnight (e.g. `22:00-02:00`);
//! whether the after-midnight part counts for `is_open_at` is controlled
//! by the `overflow` flag (off by default, matching upstream).
//!
//! The crate also covers the rest of the upstream feature set: exceptions
//! for single dates, recurring month/day dates, and date ranges; filters
//! (closures that decide a date's hours); previous open/close searches;
//! open/closed time differences; `24:00` as an end-of-day time; a JSON
//! definition factory (`OpeningHours::create`); schema.org structured-data
//! import and export; and, behind the `holidays` feature, closing on
//! public holidays from the sibling `rupirate-holidays` crate.
//!
//! ```rust
//! use chrono::{NaiveDate, NaiveTime};
//! use rupirate_opening_hours::OpeningHours;
//!
//! let hours = OpeningHours::builder()
//!     .monday("09:00-12:00").unwrap()
//!     .tuesday("09:00-17:00").unwrap()
//!     .build();
//!
//! let monday_10am = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
//!     .and_time(NaiveTime::from_hms_opt(10, 0, 0).unwrap());
//! assert!(hours.is_open_at(monday_10am));
//!
//! let monday_noon = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
//!     .and_time(NaiveTime::from_hms_opt(12, 30, 0).unwrap());
//! assert!(!hours.is_open_at(monday_noon));
//! ```

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use chrono::{
    DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike,
    Weekday,
};
use chrono_tz::Tz;
use serde_json::{json, Map, Value};
use thiserror::Error;

/// Errors that can occur while building or querying an opening-hours schedule.
#[derive(Debug, Error)]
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

/// A minute-precision wall-clock time, `00:00` through `24:00`.
///
/// `24:00` is a valid time: it means midnight at the end of the day, so
/// a range may close at `24:00` (`22:00-24:00` closes at midnight).
/// Seconds are not kept; `NaiveTime` values are truncated to the minute
/// when converted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time {
    minutes: u16,
}

impl Time {
    /// Midnight at the start of the day, `00:00`.
    pub const MIDNIGHT: Time = Time { minutes: 0 };
    /// Midnight at the end of the day, `24:00`.
    pub const END_OF_DAY: Time = Time { minutes: 1440 };

    /// Build from an hour and a minute. `24:00` is allowed; `24:01` and
    /// anything past it is not.
    pub fn from_hms(hour: u32, minute: u32) -> Option<Time> {
        if hour > 24 || minute >= 60 || (hour == 24 && minute != 0) {
            return None;
        }
        Some(Time {
            minutes: (hour * 60 + minute) as u16,
        })
    }

    /// Build from minutes since midnight, `0..=1440`.
    pub fn from_minutes(minutes: u16) -> Option<Time> {
        if minutes <= 1440 {
            Some(Time { minutes })
        } else {
            None
        }
    }

    /// Parse `"HH:MM"`. A single-digit hour (`"9:00"`) is accepted.
    /// `24:00` is accepted; `24:01` is not.
    pub fn parse(s: &str) -> Result<Time, OpeningHoursError> {
        let s = s.trim();
        let (h, m) = s
            .split_once(':')
            .ok_or_else(|| OpeningHoursError::InvalidTime(s.to_string()))?;
        let hour: u32 = h
            .parse()
            .map_err(|_| OpeningHoursError::InvalidTime(s.to_string()))?;
        let minute: u32 = m
            .parse()
            .map_err(|_| OpeningHoursError::InvalidTime(s.to_string()))?;
        Self::from_hms(hour, minute).ok_or_else(|| OpeningHoursError::InvalidTime(s.to_string()))
    }

    /// Convert a `NaiveTime`, truncating seconds and subseconds.
    pub fn from_naive_time(time: NaiveTime) -> Time {
        // from_hms cannot fail for a real NaiveTime (hour <= 23).
        Time::from_hms(time.hour(), time.minute()).unwrap()
    }

    /// The hour part, `0..=24`.
    pub fn hours(&self) -> u32 {
        (self.minutes / 60) as u32
    }

    /// The minute part, `0..=59`.
    pub fn minutes(&self) -> u32 {
        (self.minutes % 60) as u32
    }

    /// Minutes since midnight, `0..=1440`.
    pub fn total_minutes(&self) -> u16 {
        self.minutes
    }

    /// Is this `00:00`?
    pub fn is_midnight(&self) -> bool {
        self.minutes == 0
    }

    /// Is this `24:00`?
    pub fn is_end_of_day(&self) -> bool {
        self.minutes == 1440
    }

    /// Convert back to a `NaiveTime`. Returns `None` for `24:00`, which
    /// has no `NaiveTime` form; use midnight on the next day instead.
    pub fn to_naive_time(&self) -> Option<NaiveTime> {
        if self.minutes == 1440 {
            None
        } else {
            NaiveTime::from_hms_opt(self.hours(), self.minutes(), 0)
        }
    }

    /// Format with a subset of chrono's strftime directives: `%H` (hour,
    /// zero-padded), `%M` (minute, zero-padded), `%S` (always `00`), and
    /// `%%` (a literal `%`). Anything else is left as-is.
    pub fn format(&self, fmt: &str) -> String {
        let mut out = String::with_capacity(fmt.len() + 4);
        let mut chars = fmt.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('H') => out.push_str(&format!("{:02}", self.hours())),
                Some('M') => out.push_str(&format!("{:02}", self.minutes())),
                Some('S') => out.push_str("00"),
                Some('%') => out.push('%'),
                Some(other) => {
                    out.push('%');
                    out.push(other);
                }
                None => out.push('%'),
            }
        }
        out
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.hours(), self.minutes())
    }
}

impl FromStr for Time {
    type Err = OpeningHoursError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Time::parse(s)
    }
}

/// One open interval within a day, e.g. `09:00-17:00`.
///
/// The start is inclusive and the end is exclusive: `09:00-12:00` is
/// open at 09:00 and closed at 12:00. A range whose end is not after its
/// start crosses midnight (`22:00-02:00` is open 22:00-24:00 on its day
/// and 00:00-02:00 on the next day). `00:00-00:00` is a full-day range:
/// it overflows, so it covers the whole day. `00:00-24:00` is the
/// canonical full-day range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeRange {
    start: Time,
    end: Time,
    data: Option<Value>,
}

impl TimeRange {
    /// Build from a start and an end time.
    pub fn new(start: Time, end: Time) -> Self {
        TimeRange {
            start,
            end,
            data: None,
        }
    }

    /// The full-day range `00:00-24:00`.
    pub fn from_midnight() -> Self {
        TimeRange::new(Time::MIDNIGHT, Time::END_OF_DAY)
    }

    /// Parse a range like `"09:00-17:00"`. Surrounding whitespace is
    /// ignored. A range may not start at `24:00`.
    pub fn parse(s: &str) -> Result<Self, OpeningHoursError> {
        let (start_s, end_s) = s
            .split_once('-')
            .ok_or_else(|| OpeningHoursError::InvalidRange(s.to_string()))?;
        let start = Time::parse(start_s.trim())
            .map_err(|_| OpeningHoursError::InvalidTime(start_s.trim().to_string()))?;
        let end = Time::parse(end_s.trim())
            .map_err(|_| OpeningHoursError::InvalidTime(end_s.trim().to_string()))?;
        if start.is_end_of_day() {
            return Err(OpeningHoursError::InvalidRange(format!(
                "{s:?}: a range cannot start at 24:00"
            )));
        }
        Ok(TimeRange::new(start, end))
    }

    /// Parse several range strings.
    pub fn from_list(ranges: &[&str]) -> Result<Vec<TimeRange>, OpeningHoursError> {
        ranges.iter().map(|r| TimeRange::parse(r)).collect()
    }

    /// The inclusive start time.
    pub fn start(&self) -> Time {
        self.start
    }

    /// The exclusive end time.
    pub fn end(&self) -> Time {
        self.end
    }

    /// JSON metadata attached to this range, if any.
    pub fn data(&self) -> Option<&Value> {
        self.data.as_ref()
    }

    /// Attach JSON metadata to this range.
    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    /// Does this range cross midnight? True when the end is not after
    /// the start, including `00:00-00:00` and `22:00-24:00` is false
    /// (`24:00` is after `22:00`, so that range ends at midnight).
    pub fn overflows_next_day(&self) -> bool {
        self.end <= self.start
    }

    /// Is the end strictly before the start (`22:00-02:00`)? This is
    /// `overflows_next_day` except for `00:00-00:00`, which overflows
    /// but is not reversed.
    pub fn is_reversed(&self) -> bool {
        self.end < self.start
    }

    /// Length in minutes. `00:00-00:00` and `00:00-24:00` are both
    /// 1440 minutes.
    pub fn duration_minutes(&self) -> u32 {
        if self.end > self.start {
            (self.end.total_minutes() - self.start.total_minutes()) as u32
        } else {
            1440 - self.start.total_minutes() as u32 + self.end.total_minutes() as u32
        }
    }

    /// Does this range cover `time` on its own day? For a range crossing
    /// midnight, this only answers for the part before midnight; the
    /// after-midnight part is [`contains_night_time`](Self::contains_night_time).
    pub fn contains_time(&self, time: Time) -> bool {
        if self.end > self.start {
            time >= self.start && time < self.end
        } else {
            // Crosses midnight: covers start..24:00 on this day.
            time >= self.start
        }
    }

    /// Does this range cover `time` as the after-midnight part of a
    /// range that started the previous day?
    pub fn contains_night_time(&self, time: Time) -> bool {
        if self.end > self.start {
            false
        } else {
            time < self.end
        }
    }

    /// Do the same-day parts of two ranges overlap? Ranges that only
    /// touch (`09:00-12:00` and `12:00-13:00`) do not overlap, because
    /// ends are exclusive.
    pub fn overlaps(&self, other: &TimeRange) -> bool {
        let (s1, e1) = self.same_day_interval();
        let (s2, e2) = other.same_day_interval();
        s1 < e2 && s2 < e1
    }

    /// The same-day part as a half-open `[start, end)` interval, with
    /// an overnight end clamped to `24:00`.
    fn same_day_interval(&self) -> (Time, Time) {
        if self.end > self.start {
            (self.start, self.end)
        } else {
            (self.start, Time::END_OF_DAY)
        }
    }
}

impl fmt::Display for TimeRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.start, self.end)
    }
}

impl FromStr for TimeRange {
    type Err = OpeningHoursError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        TimeRange::parse(s)
    }
}

/// Merge overlapping ranges in a sorted list. Ranges with different
/// metadata are left overlapping unless `ignore_data` is set, in which
/// case the first range's metadata is kept. Touching ranges are not
/// merged. The input is sorted by start time first.
fn merge_ranges(mut ranges: Vec<TimeRange>, ignore_data: bool) -> Vec<TimeRange> {
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<TimeRange> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = merged.last_mut() {
            if last.overlaps(&range) && (ignore_data || last.data == range.data) {
                let start = last.start.min(range.start);
                let end = if last.overflows_next_day() || range.overflows_next_day() {
                    // The merged range overflows; its night end is the
                    // later of the overflowing ranges' ends.
                    let mut night_end = Time::MIDNIGHT;
                    if last.overflows_next_day() {
                        night_end = night_end.max(last.end);
                    }
                    if range.overflows_next_day() {
                        night_end = night_end.max(range.end);
                    }
                    night_end
                } else {
                    last.end.max(range.end)
                };
                let data = last.data.clone();
                *last = TimeRange { start, end, data };
                continue;
            }
        }
        merged.push(range);
    }
    merged
}

/// The opening hours for one day: sorted ranges that do not overlap,
/// plus optional JSON metadata for the day.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpeningHoursForDay {
    ranges: Vec<TimeRange>,
    data: Option<Value>,
}

impl OpeningHoursForDay {
    /// A closed day: no ranges.
    pub fn new() -> Self {
        OpeningHoursForDay::default()
    }

    /// Build from range strings. Returns an error if any range is
    /// invalid or if two ranges overlap; use
    /// [`from_merged_ranges`](Self::from_merged_ranges) to merge
    /// overlapping ranges instead.
    pub fn from_strings(ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        Self::from_ranges(TimeRange::from_list(ranges)?)
    }

    /// Build from typed ranges. The ranges are sorted by start time and
    /// rejected if any two overlap.
    pub fn from_ranges(ranges: Vec<TimeRange>) -> Result<Self, OpeningHoursError> {
        let mut sorted = ranges;
        sorted.sort_by_key(|r| (r.start, r.end));
        for pair in sorted.windows(2) {
            if pair[0].overlaps(&pair[1]) {
                return Err(OpeningHoursError::OverlappingRanges(format!(
                    "{} and {}",
                    pair[0], pair[1]
                )));
            }
        }
        Ok(OpeningHoursForDay {
            ranges: sorted,
            data: None,
        })
    }

    /// Build from typed ranges, merging any that overlap. Ranges with
    /// different metadata are only merged when `ignore_data` is set;
    /// otherwise overlapping ranges with different metadata still error.
    pub fn from_merged_ranges(
        ranges: Vec<TimeRange>,
        ignore_data: bool,
    ) -> Result<Self, OpeningHoursError> {
        Self::from_ranges(merge_ranges(ranges, ignore_data))
    }

    /// Build from a JSON definition: a list of range strings or
    /// `{"hours": ..., "data": ...}` objects, or an object with a
    /// `"hours"` key holding either form plus optional `"data"`.
    pub fn from_definition(value: &Value) -> Result<Self, OpeningHoursError> {
        parse_day_definition(value, false, false)
    }

    /// The number of ranges.
    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    /// Is the day closed (no ranges)?
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// The ranges, in start-time order.
    pub fn iter(&self) -> std::slice::Iter<'_, TimeRange> {
        self.ranges.iter()
    }

    /// JSON metadata attached to this day, if any.
    pub fn data(&self) -> Option<&Value> {
        self.data.as_ref()
    }

    /// Attach JSON metadata to this day.
    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    /// Is the day open at `time` (same-day part only)?
    pub fn is_open_at(&self, time: Time) -> bool {
        self.ranges.iter().any(|r| r.contains_time(time))
    }

    /// Is the day open at `time` as the after-midnight part of one of
    /// its own overnight ranges? This answers for the small hours that
    /// belong to the previous day's ranges; see
    /// [`OpeningHours::is_open_at`] for the full check.
    pub fn is_open_at_night(&self, time: Time) -> bool {
        self.ranges.iter().any(|r| r.contains_night_time(time))
    }

    /// The next opening time after `time` within this day, skipping the
    /// range `time` is inside. Returns `None` when no later range
    /// starts today.
    pub fn next_open(&self, time: Time) -> Option<Time> {
        self.ranges
            .iter()
            .map(|r| r.start)
            .find(|start| *start > time)
    }

    /// The next closing time after `time` within this day: the end of
    /// the range `time` is inside, or of the next range after it.
    /// Overnight ends are returned as a `Time` on the following day.
    pub fn next_close(&self, time: Time) -> Option<Time> {
        for range in &self.ranges {
            if range.contains_time(time) {
                return Some(range.end);
            }
            if range.start > time {
                return Some(range.end);
            }
        }
        None
    }

    /// The latest opening time at or before `time` within this day.
    pub fn previous_open(&self, time: Time) -> Option<Time> {
        self.ranges
            .iter()
            .rev()
            .map(|r| r.start)
            .find(|start| *start <= time)
    }

    /// The latest closing time at or before `time` within this day.
    /// Overnight ranges close on the following day, so their ends are
    /// not counted here.
    pub fn previous_close(&self, time: Time) -> Option<Time> {
        self.ranges
            .iter()
            .rev()
            .filter(|r| !r.overflows_next_day())
            .map(|r| r.end)
            .find(|end| *end <= time)
    }

    /// The range covering `time` on this day, if any.
    pub fn for_time(&self, time: Time) -> Option<&TimeRange> {
        self.ranges.iter().find(|r| r.contains_time(time))
    }

    /// The range covering `time` as the after-midnight part of one of
    /// this day's overnight ranges, if any.
    pub fn for_night_time(&self, time: Time) -> Option<&TimeRange> {
        self.ranges.iter().find(|r| r.contains_night_time(time))
    }
}

impl std::ops::Index<usize> for OpeningHoursForDay {
    type Output = TimeRange;

    fn index(&self, index: usize) -> &TimeRange {
        &self.ranges[index]
    }
}

impl<'a> IntoIterator for &'a OpeningHoursForDay {
    type Item = &'a TimeRange;
    type IntoIter = std::slice::Iter<'a, TimeRange>;

    fn into_iter(self) -> Self::IntoIter {
        self.ranges.iter()
    }
}

/// One open interval with calendar dates attached: the range a business
/// is currently open for, from [`OpeningHours::current_open_range`].
/// The start can be yesterday (overnight ranges) and the end can be
/// tomorrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateTimeRange {
    start: NaiveDateTime,
    end: NaiveDateTime,
}

impl DateTimeRange {
    /// Build from a start and an end.
    pub fn new(start: NaiveDateTime, end: NaiveDateTime) -> Self {
        DateTimeRange { start, end }
    }

    /// The opening instant (inclusive).
    pub fn start(&self) -> NaiveDateTime {
        self.start
    }

    /// The closing instant (exclusive).
    pub fn end(&self) -> NaiveDateTime {
        self.end
    }

    /// Length of the range.
    pub fn duration(&self) -> Duration {
        self.end - self.start
    }

    /// Does the range cover `at` (start inclusive, end exclusive)?
    pub fn contains(&self, at: NaiveDateTime) -> bool {
        at >= self.start && at < self.end
    }
}

/// Options for the `*_with` search methods. `cap` is a latest instant
/// the search may return: if the next opening or closing lies past the
/// cap, the cap itself is returned instead. `search_until` is a hard
/// cutoff: if the search would pass it, the search fails and returns
/// `None`. For backwards searches both act as lower bounds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchOptions {
    /// Latest instant the search may return.
    pub cap: Option<NaiveDateTime>,
    /// Cutoff the search must not pass.
    pub search_until: Option<NaiveDateTime>,
}

/// A key in the exceptions map: one full date, or one recurring
/// month/day that repeats every year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum ExceptionKey {
    Full(NaiveDate),
    Recurring(u32, u32),
}

impl ExceptionKey {
    /// Format for display and for [`OpeningHours::exceptions`]:
    /// `"YYYY-MM-DD"` for a full date, `"MM-DD"` for a recurring date.
    fn formatted(&self) -> String {
        match self {
            ExceptionKey::Full(date) => date.format("%Y-%m-%d").to_string(),
            ExceptionKey::Recurring(month, day) => format!("{month:02}-{day:02}"),
        }
    }
}

/// Parse an English weekday name, case-insensitively. Full names
/// (`"monday"`) and three-letter abbreviations (`"mon"`) are accepted.
fn parse_weekday_name(s: &str) -> Result<Weekday, OpeningHoursError> {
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
fn weekday_from_monday(n: u32) -> Weekday {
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
fn weekday_name(day: Weekday) -> &'static str {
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
fn weekday_name_capitalized(day: Weekday) -> &'static str {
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

/// Parse `"YYYY-MM-DD"` (one- or two-digit month and day are accepted).
fn parse_full_date(s: &str) -> Option<NaiveDate> {
    let mut parts = s.trim().split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    NaiveDate::from_ymd_opt(year, month, day)
}

/// Parse `"MM-DD"`, validating the day against a leap year so `02-29`
/// is accepted and `02-30` is not.
fn parse_month_day(s: &str) -> Option<(u32, u32)> {
    let mut parts = s.trim().split('-');
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    // 2024 is a leap year, so 02-29 validates.
    NaiveDate::from_ymd_opt(2024, month, day)?;
    Some((month, day))
}

/// Split a range key on `" to "` or `" - "`, or the compact
/// `"MM-DD-MM-DD"` form. Returns the two sides, unparsed.
fn split_range_key(key: &str) -> Option<(String, String)> {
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
    days: [OpeningHoursForDay; 7],
    /// Exceptions, keyed by full date or recurring month/day.
    exceptions: BTreeMap<ExceptionKey, OpeningHoursForDay>,
    /// Filters, in registration order. The first filter that returns
    /// `Some` decides a date's hours; `None` means "does not apply".
    filters: Vec<Box<dyn Fn(NaiveDate) -> Option<OpeningHoursForDay>>>,
    /// When true, an overnight range counts for `is_open_at` on the
    /// following day. When false (the default), only the range's own
    /// day counts, although [`current_open_range`](Self::current_open_range)
    /// still reports the spill.
    overflow: bool,
    /// IANA timezone the naive times are wall times in.
    timezone: Option<Tz>,
    /// IANA timezone `*_tz` results are converted to.
    output_timezone: Option<Tz>,
    /// Search horizon in days, when set with
    /// [`set_day_limit`](Self::set_day_limit). Unset means 8 days, or
    /// 366 days when any exception is present.
    day_limit: Option<usize>,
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

    /// The effective search horizon in days: the set limit, or 8 days
    /// by default, or 366 days when any exception is present.
    pub fn day_limit(&self) -> usize {
        self.day_limit
            .unwrap_or(if self.exceptions.is_empty() { 8 } else { 366 })
    }

    /// Set the search horizon in days. The default is 8, or 366 when
    /// any exception is present.
    pub fn set_day_limit(&mut self, limit: usize) -> &mut Self {
        self.day_limit = Some(limit);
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
        F: Fn(NaiveDate) -> Option<OpeningHoursForDay> + 'static,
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
                let e = range_end_datetime(from.date(), range)?;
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
                    let e = range_end_datetime(yesterday, range)?;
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
    /// precision.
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
                let end = range_end_datetime(from.date(), range)?;
                close = Some(match close {
                    None => end,
                    Some(prev) => prev.max(end),
                });
            }
        }
        if let Some(yesterday) = from.date().checked_sub_signed(Duration::days(1)) {
            for range in self.hours_for_date(yesterday).iter() {
                if range.contains_night_time(time) {
                    let end = range_end_datetime(yesterday, range)?;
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
    /// Walks each day in the span, clips every range to the span, and
    /// sums the union so overlapping ranges (a spill plus a same-day
    /// range) are never double-counted.
    fn open_seconds_between(&self, start: NaiveDateTime, end: NaiveDateTime) -> f64 {
        let mut intervals: Vec<(NaiveDateTime, NaiveDateTime)> = Vec::new();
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
                        intervals.push((clipped_start, clipped_end));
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
        intervals.sort();
        let mut total = 0.0;
        let mut current: Option<(NaiveDateTime, NaiveDateTime)> = None;
        for (s, e) in intervals {
            match current {
                None => current = Some((s, e)),
                Some((cs, ce)) => {
                    if s <= ce {
                        current = Some((cs, ce.max(e)));
                    } else {
                        total += duration_seconds(ce - cs);
                        current = Some((s, e));
                    }
                }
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
    fn hours_for_date(&self, date: NaiveDate) -> OpeningHoursForDay {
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
fn is_full_day(day: &OpeningHoursForDay) -> bool {
    day.len() == 1
        && day.ranges[0].start == Time::MIDNIGHT
        && (day.ranges[0].end == Time::END_OF_DAY || day.ranges[0].end == Time::MIDNIGHT)
}

/// The closing instant of a range that starts on `day`: same-day end,
/// or midnight starting the next day for `24:00` and overnight ends.
/// Returns `None` at the far end of the calendar.
fn range_end_datetime(day: NaiveDate, range: &TimeRange) -> Option<NaiveDateTime> {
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

/// Parse one range item from a JSON definition: a string
/// (`"09:00-17:00"`) or an object with `"hours"` and optional `"data"`.
fn parse_range_item(value: &Value) -> Result<TimeRange, OpeningHoursError> {
    match value {
        Value::String(s) => TimeRange::parse(s),
        Value::Object(map) => {
            let hours = map.get("hours").and_then(|v| v.as_str()).ok_or_else(|| {
                OpeningHoursError::InvalidDefinition(
                    "a range object needs a string \"hours\" value".to_string(),
                )
            })?;
            let mut range = TimeRange::parse(hours)?;
            if let Some(data) = map.get("data") {
                range = range.with_data(data.clone());
            }
            Ok(range)
        }
        _ => Err(OpeningHoursError::InvalidDefinition(
            "a range must be a string or an object with \"hours\"".to_string(),
        )),
    }
}

/// Parse the `"hours"` value of a day definition: one string or a list
/// of range items.
fn parse_hours_value(value: &Value) -> Result<Vec<TimeRange>, OpeningHoursError> {
    match value {
        Value::String(s) => Ok(vec![TimeRange::parse(s)?]),
        Value::Array(items) => items.iter().map(parse_range_item).collect(),
        _ => Err(OpeningHoursError::InvalidDefinition(
            "\"hours\" must be a string or a list of ranges".to_string(),
        )),
    }
}

/// Parse a day definition: a list of ranges, or an object with a
/// `"hours"` key plus optional `"data"`.
fn parse_day_definition(
    value: &Value,
    merge: bool,
    ignore_data: bool,
) -> Result<OpeningHoursForDay, OpeningHoursError> {
    let (ranges, data) = match value {
        Value::Array(_) => (parse_hours_value(value)?, None),
        Value::Object(map) => {
            let hours = map.get("hours").ok_or_else(|| {
                OpeningHoursError::InvalidDefinition(
                    "a day object needs an \"hours\" key".to_string(),
                )
            })?;
            let ranges = parse_hours_value(hours)?;
            (ranges, map.get("data").cloned())
        }
        _ => {
            return Err(OpeningHoursError::InvalidDefinition(
                "a day must be a list of ranges or an object with \"hours\"".to_string(),
            ));
        }
    };
    let mut day = if merge {
        OpeningHoursForDay::from_merged_ranges(ranges, ignore_data)?
    } else {
        OpeningHoursForDay::from_ranges(ranges)?
    };
    if let Some(data) = data {
        day = day.with_data(data);
    }
    Ok(day)
}

/// Parse a day key from a JSON definition: one weekday name, or a range
/// such as `"monday to friday"` or `"monday - wednesday"`.
fn parse_day_key(key: &str) -> Result<Vec<Weekday>, OpeningHoursError> {
    let lower = key.to_lowercase();
    if let Ok(day) = parse_weekday_name(&lower) {
        return Ok(vec![day]);
    }
    let (start_s, end_s) = lower
        .split_once(" to ")
        .or_else(|| lower.split_once(" - "))
        .ok_or_else(|| OpeningHoursError::InvalidDay(key.to_string()))?;
    let start = parse_weekday_name(start_s.trim())?;
    let end = parse_weekday_name(end_s.trim())?;
    let start_n = start.num_days_from_monday();
    let end_n = end.num_days_from_monday();
    if start_n > end_n {
        return Err(OpeningHoursError::InvalidDay(format!(
            "day range {key:?} is reversed"
        )));
    }
    Ok((start_n..=end_n).map(weekday_from_monday).collect())
}

/// Parse an IANA timezone name.
fn parse_timezone_name(s: &str) -> Result<Tz, OpeningHoursError> {
    Tz::from_str(s).map_err(|_| OpeningHoursError::InvalidTimezone(s.to_string()))
}

/// Insert one exception into a builder, erroring on duplicates.
fn insert_exception(
    builder: OpeningHoursBuilder,
    key: ExceptionKey,
    day: OpeningHoursForDay,
) -> Result<OpeningHoursBuilder, OpeningHoursError> {
    builder.set_exception(key, day)
}

/// Expand an exception date-range key (`"12-24 to 12-26"` or
/// `"2024-06-25 to 2024-07-01"`) into single-date keys. Reversed ranges
/// error; full-date ranges longer than 366 days error.
fn expand_exception_range(
    start_s: &str,
    end_s: &str,
) -> Result<Vec<ExceptionKey>, OpeningHoursError> {
    if let (Some(start), Some(end)) = (parse_full_date(start_s), parse_full_date(end_s)) {
        if end < start {
            return Err(OpeningHoursError::InvalidDate(format!(
                "exception range {start_s:?} to {end_s:?} is reversed"
            )));
        }
        let span = (end - start).num_days();
        if span > 366 {
            return Err(OpeningHoursError::InvalidDate(format!(
                "exception range {start_s:?} to {end_s:?} spans more than 366 days"
            )));
        }
        let mut keys = Vec::with_capacity((span + 1) as usize);
        let mut date = start;
        loop {
            keys.push(ExceptionKey::Full(date));
            if date >= end {
                break;
            }
            date = date.checked_add_signed(Duration::days(1)).ok_or_else(|| {
                OpeningHoursError::InvalidDate(format!(
                    "exception range {start_s:?} to {end_s:?} overflows the calendar"
                ))
            })?;
        }
        return Ok(keys);
    }
    if let (Some(start), Some(end)) = (parse_month_day(start_s), parse_month_day(end_s)) {
        if end < start {
            return Err(OpeningHoursError::InvalidDate(format!(
                "exception range {start_s:?} to {end_s:?} is reversed; split year-end holidays into two ranges"
            )));
        }
        let mut keys = Vec::new();
        let mut current = start;
        loop {
            keys.push(ExceptionKey::Recurring(current.0, current.1));
            if current >= end {
                break;
            }
            let date =
                NaiveDate::from_ymd_opt(2024, current.0, current.1).unwrap() + Duration::days(1);
            current = (date.month(), date.day());
        }
        return Ok(keys);
    }
    Err(OpeningHoursError::InvalidDate(format!(
        "exception range {start_s:?} to {end_s:?}: both sides must be full dates or both month/day dates"
    )))
}

impl OpeningHours {
    /// Build a schedule from a JSON definition, usually written with
    /// `serde_json::json!`. Days are English weekday names (or ranges
    /// such as `"monday to friday"`); exceptions map date keys to day
    /// definitions. Overlapping ranges on one day are an error: use
    /// [`create_and_merge_overlapping_ranges`](Self::create_and_merge_overlapping_ranges)
    /// to merge them instead.
    ///
    /// ```rust
    /// use rupirate_opening_hours::OpeningHours;
    /// use serde_json::json;
    ///
    /// let hours = OpeningHours::create(json!({
    ///     "monday": ["09:00-12:00", "13:00-18:00"],
    ///     "exceptions": {
    ///         "2016-12-25": [],
    ///         "01-01": [],
    ///         "12-25": ["09:00-12:00"]
    ///     }
    /// })).unwrap();
    /// assert!(hours.is_open_on("monday").unwrap());
    /// ```
    pub fn create(definition: Value) -> Result<Self, OpeningHoursError> {
        Self::create_inner(definition, false, false)
    }

    /// Like [`create`](Self::create), but overlapping ranges on a day
    /// are merged instead of erroring. With `ignore_data` false, only
    /// ranges with equal metadata are merged; ranges left overlapping
    /// because their metadata differs still error.
    pub fn create_and_merge_overlapping_ranges(
        definition: Value,
        ignore_data: bool,
    ) -> Result<Self, OpeningHoursError> {
        Self::create_inner(definition, true, ignore_data)
    }

    /// Merge the overlapping ranges in a JSON definition and return the
    /// merged definition. With `ignore_data` false, only ranges with
    /// equal metadata are merged.
    pub fn merge_overlapping_ranges(
        definition: Value,
        ignore_data: bool,
    ) -> Result<Value, OpeningHoursError> {
        let hours = Self::create_and_merge_overlapping_ranges(definition, ignore_data)?;
        Ok(hours.to_definition())
    }

    fn create_inner(
        definition: Value,
        merge: bool,
        ignore_data: bool,
    ) -> Result<Self, OpeningHoursError> {
        let object = definition.as_object().ok_or_else(|| {
            OpeningHoursError::InvalidDefinition("definition must be a JSON object".to_string())
        })?;
        let mut builder = OpeningHoursBuilder {
            merge_overlapping: merge,
            ignore_data,
            ..Default::default()
        };
        for (key, value) in object {
            match key.as_str() {
                "overflow" => {
                    let overflow = value.as_bool().ok_or_else(|| {
                        OpeningHoursError::InvalidDefinition(
                            "\"overflow\" must be a boolean".to_string(),
                        )
                    })?;
                    builder = builder.overflow(overflow);
                }
                "timezone" => {
                    builder = parse_timezone_value(builder, value)?;
                }
                "exceptions" => {
                    let exceptions = value.as_object().ok_or_else(|| {
                        OpeningHoursError::InvalidDefinition(
                            "\"exceptions\" must be a JSON object".to_string(),
                        )
                    })?;
                    for (exc_key, exc_value) in exceptions {
                        let day = parse_day_definition(exc_value, merge, ignore_data)?;
                        if let Some((start_s, end_s)) = split_range_key(exc_key) {
                            for exc in expand_exception_range(&start_s, &end_s)? {
                                builder = insert_exception(builder, exc, day.clone())?;
                            }
                        } else if let Some(date) = parse_full_date(exc_key) {
                            builder = insert_exception(builder, ExceptionKey::Full(date), day)?;
                        } else if let Some((month, day_num)) = parse_month_day(exc_key) {
                            builder = insert_exception(
                                builder,
                                ExceptionKey::Recurring(month, day_num),
                                day,
                            )?;
                        } else {
                            return Err(OpeningHoursError::InvalidDate(exc_key.clone()));
                        }
                    }
                }
                _ => {
                    let days = parse_day_key(key)?;
                    let day = parse_day_definition(value, merge, ignore_data)?;
                    for weekday in days {
                        builder = builder.set_day_checked(weekday, day.clone())?;
                    }
                }
            }
        }
        Ok(builder.build())
    }

    /// Serialize the schedule back to a JSON definition (the same shape
    /// [`create`](Self::create) reads). Filters cannot be serialized
    /// and are left out.
    pub fn to_definition(&self) -> Value {
        let mut map = Map::new();
        for (i, day) in self.days.iter().enumerate() {
            map.insert(
                weekday_name(weekday_from_monday(i as u32)).to_string(),
                day_to_json(day),
            );
        }
        if !self.exceptions.is_empty() {
            let mut exceptions = Map::new();
            for (key, day) in &self.exceptions {
                exceptions.insert(key.formatted(), day_to_json(day));
            }
            map.insert("exceptions".to_string(), Value::Object(exceptions));
        }
        if self.overflow {
            map.insert("overflow".to_string(), json!(true));
        }
        match (self.timezone, self.output_timezone) {
            (Some(input), Some(output)) => {
                map.insert(
                    "timezone".to_string(),
                    json!({"input": input.name(), "output": output.name()}),
                );
            }
            (Some(input), None) => {
                map.insert("timezone".to_string(), json!(input.name()));
            }
            (None, Some(output)) => {
                map.insert("timezone".to_string(), json!({"output": output.name()}));
            }
            (None, None) => {}
        }
        Value::Object(map)
    }

    /// Build a schedule from schema.org `OpeningHoursSpecification`
    /// data: a JSON array of specifications, or a single specification
    /// object. `dayOfWeek` takes names (`"Monday"`) or schema.org URLs
    /// (`"https://schema.org/Monday"`). `validFrom` / `validThrough`
    /// turn a specification into date exceptions. `00:00-00:00` means
    /// closed all day, `23:59` as a closing time means the end of the
    /// day, seconds in times are stripped, and overnight ranges are
    /// allowed. `PublicHolidays` is not supported and errors.
    pub fn create_from_structured_data(value: Value) -> Result<Self, OpeningHoursError> {
        let specs = match value {
            Value::Array(specs) => specs,
            Value::Object(_) => vec![value],
            _ => {
                return Err(OpeningHoursError::InvalidStructuredData(
                    "structured data must be an object or an array of objects".to_string(),
                ));
            }
        };
        let mut days: [Vec<TimeRange>; 7] = Default::default();
        let mut exceptions: BTreeMap<ExceptionKey, OpeningHoursForDay> = BTreeMap::new();
        for spec in &specs {
            parse_structured_spec(spec, &mut days, &mut exceptions)?;
        }
        let mut built_days: [OpeningHoursForDay; 7] = Default::default();
        for (i, ranges) in days.into_iter().enumerate() {
            built_days[i] = OpeningHoursForDay::from_ranges(ranges)?;
        }
        Ok(OpeningHours {
            days: built_days,
            exceptions,
            overflow: true,
            ..Default::default()
        })
    }

    /// Like [`create_from_structured_data`](Self::create_from_structured_data),
    /// but from a JSON string.
    pub fn create_from_structured_data_str(s: &str) -> Result<Self, OpeningHoursError> {
        let value: Value = serde_json::from_str(s)
            .map_err(|e| OpeningHoursError::InvalidStructuredData(format!("invalid JSON: {e}")))?;
        Self::create_from_structured_data(value)
    }

    /// Export the schedule as schema.org `OpeningHoursSpecification`
    /// data: one specification per distinct set of weekday hours, plus
    /// one per full-date exception. Recurring exceptions and metadata
    /// are not included. Closed days are omitted; a closed exception
    /// date is exported as `00:00-00:00`.
    pub fn as_structured_data(&self) -> Value {
        let mut specs: Vec<Value> = Vec::new();
        for (weekdays, day) in self.for_week_combined() {
            if day.is_empty() {
                continue;
            }
            let day_of_week: Vec<Value> = weekdays
                .iter()
                .map(|d| {
                    json!(format!(
                        "https://schema.org/{}",
                        weekday_name_capitalized(*d)
                    ))
                })
                .collect();
            for range in day.iter() {
                specs.push(json!({
                    "@type": "OpeningHoursSpecification",
                    "dayOfWeek": day_of_week,
                    "opens": range.start.to_string(),
                    "closes": range.end.to_string(),
                }));
            }
        }
        for (key, day) in &self.exceptions {
            if let ExceptionKey::Full(date) = key {
                let date_str = date.format("%Y-%m-%d").to_string();
                if day.is_empty() {
                    specs.push(json!({
                        "@type": "OpeningHoursSpecification",
                        "validFrom": date_str,
                        "validThrough": date_str,
                        "opens": "00:00",
                        "closes": "00:00",
                    }));
                } else {
                    for range in day.iter() {
                        specs.push(json!({
                            "@type": "OpeningHoursSpecification",
                            "validFrom": date_str,
                            "validThrough": date_str,
                            "opens": range.start.to_string(),
                            "closes": range.end.to_string(),
                        }));
                    }
                }
            }
        }
        Value::Array(specs)
    }
}

/// Serialize one day to its JSON definition form.
fn day_to_json(day: &OpeningHoursForDay) -> Value {
    let hours: Vec<Value> = day
        .ranges
        .iter()
        .map(|r| match &r.data {
            Some(data) => json!({"hours": r.to_string(), "data": data}),
            None => Value::String(r.to_string()),
        })
        .collect();
    match &day.data {
        Some(data) => json!({"hours": hours, "data": data}),
        None => Value::Array(hours),
    }
}

/// Parse the `"timezone"` value of a JSON definition: a string, or an
/// object with `"input"` and/or `"output"` IANA names.
fn parse_timezone_value(
    mut builder: OpeningHoursBuilder,
    value: &Value,
) -> Result<OpeningHoursBuilder, OpeningHoursError> {
    match value {
        Value::String(s) => {
            builder = builder.timezone(parse_timezone_name(s)?);
        }
        Value::Object(map) => {
            for (key, val) in map {
                let name = val.as_str().ok_or_else(|| {
                    OpeningHoursError::InvalidDefinition(
                        "timezone names must be strings".to_string(),
                    )
                })?;
                match key.as_str() {
                    "input" => builder = builder.timezone(parse_timezone_name(name)?),
                    "output" => builder = builder.output_timezone(parse_timezone_name(name)?),
                    _ => {
                        return Err(OpeningHoursError::InvalidDefinition(format!(
                            "unknown timezone key {key:?}"
                        )));
                    }
                }
            }
        }
        _ => {
            return Err(OpeningHoursError::InvalidDefinition(
                "\"timezone\" must be a string or an object with \"input\"/\"output\"".to_string(),
            ));
        }
    }
    Ok(builder)
}

/// Parse one schema.org `OpeningHoursSpecification` object into the
/// accumulating weekly ranges and exceptions.
fn parse_structured_spec(
    spec: &Value,
    days: &mut [Vec<TimeRange>; 7],
    exceptions: &mut BTreeMap<ExceptionKey, OpeningHoursForDay>,
) -> Result<(), OpeningHoursError> {
    let invalid = |msg: &str| OpeningHoursError::InvalidStructuredData(msg.to_string());
    let object = spec
        .as_object()
        .ok_or_else(|| invalid("each specification must be a JSON object"))?;

    // dayOfWeek: names or schema.org URLs, one or many.
    let mut weekdays: Vec<Weekday> = Vec::new();
    if let Some(day_of_week) = object.get("dayOfWeek") {
        let names: Vec<&str> = match day_of_week {
            Value::String(s) => vec![s.as_str()],
            Value::Array(items) => {
                let mut names = Vec::with_capacity(items.len());
                for item in items {
                    names.push(
                        item.as_str()
                            .ok_or_else(|| invalid("dayOfWeek entries must be strings"))?,
                    );
                }
                names
            }
            _ => return Err(invalid("dayOfWeek must be a string or a list of strings")),
        };
        for name in names {
            let short = name
                .trim()
                .strip_prefix("https://schema.org/")
                .or_else(|| name.trim().strip_prefix("http://schema.org/"))
                .unwrap_or(name.trim());
            if short.eq_ignore_ascii_case("PublicHolidays") {
                return Err(invalid(
                    "PublicHolidays is not supported in structured data",
                ));
            }
            weekdays.push(
                parse_weekday_name(short)
                    .map_err(|_| invalid(&format!("unknown dayOfWeek {name:?}")))?,
            );
        }
    }

    // opens / closes: "HH:MM" or "HH:MM:SS"; seconds are stripped.
    let opens = object.get("opens").and_then(|v| v.as_str());
    let closes = object.get("closes").and_then(|v| v.as_str());
    let (opens, closes) = match (opens, closes) {
        (Some(o), Some(c)) => (o, c),
        (None, None) => {
            return Err(invalid("a specification needs \"opens\" and \"closes\""));
        }
        _ => {
            return Err(invalid(
                "a specification needs both \"opens\" and \"closes\"",
            ));
        }
    };
    let open_time = parse_structured_time(opens, false)?;
    let mut close_time = parse_structured_time(closes, true)?;

    // "23:59" as a closing time means the end of the day.
    if closes.trim() == "23:59" || closes.trim().starts_with("23:59:") {
        close_time = Time::END_OF_DAY;
    }

    // validFrom / validThrough: "YYYY-MM-DD", time parts ignored.
    let valid_from = match object.get("validFrom").and_then(|v| v.as_str()) {
        Some(s) => Some(parse_structured_date(s)?),
        None => None,
    };
    let valid_through = match object.get("validThrough").and_then(|v| v.as_str()) {
        Some(s) => Some(parse_structured_date(s)?),
        None => None,
    };
    if valid_through.is_some() && valid_from.is_none() {
        return Err(invalid("\"validThrough\" needs a \"validFrom\""));
    }
    if let (Some(from), Some(through)) = (valid_from, valid_through) {
        if through < from {
            return Err(invalid("validThrough is before validFrom"));
        }
    }

    // 00:00-00:00 means closed all day.
    let closed_all_day = open_time == Time::MIDNIGHT && close_time == Time::MIDNIGHT;
    let range = if closed_all_day {
        None
    } else {
        Some(TimeRange::new(open_time, close_time))
    };

    match (valid_from, weekdays.is_empty()) {
        (Some(from), _) => {
            let through = valid_through.unwrap_or(from);
            let span = (through - from).num_days();
            if span > 366 {
                return Err(invalid(
                    "a validity period longer than 366 days is not supported",
                ));
            }
            let mut date = from;
            loop {
                let applies = weekdays.is_empty() || weekdays.contains(&date.weekday());
                if applies {
                    let key = ExceptionKey::Full(date);
                    if exceptions.contains_key(&key) {
                        return Err(OpeningHoursError::DuplicateDefinition(key.formatted()));
                    }
                    let day = match &range {
                        Some(r) => OpeningHoursForDay::from_ranges(vec![r.clone()])?,
                        None => OpeningHoursForDay::new(),
                    };
                    exceptions.insert(key, day);
                }
                if date >= through {
                    break;
                }
                date = date
                    .checked_add_signed(Duration::days(1))
                    .ok_or_else(|| invalid("validity period overflows the calendar"))?;
            }
        }
        (None, false) => {
            let range = match range {
                Some(r) => r,
                None => return Ok(()), // Closed all day: nothing to add.
            };
            for weekday in weekdays {
                days[weekday.num_days_from_monday() as usize].push(range.clone());
            }
        }
        (None, true) => {
            return Err(invalid(
                "a specification needs \"dayOfWeek\" or \"validFrom\"",
            ));
        }
    }
    Ok(())
}

/// Parse a structured-data time: `"HH:MM"` or `"HH:MM:SS"`. Seconds
/// are stripped. `24:00` is accepted as a closing time when
/// `allow_end_of_day` is set.
fn parse_structured_time(s: &str, allow_end_of_day: bool) -> Result<Time, OpeningHoursError> {
    let s = s.trim();
    let mut parts = s.split(':');
    let hour: u32 = parts
        .next()
        .and_then(|h| h.parse().ok())
        .ok_or_else(|| OpeningHoursError::InvalidTime(s.to_string()))?;
    let minute: u32 = parts
        .next()
        .and_then(|m| m.parse().ok())
        .ok_or_else(|| OpeningHoursError::InvalidTime(s.to_string()))?;
    // 24:00 is only a closing time, never an opening time.
    if hour == 24 {
        if minute == 0 && allow_end_of_day {
            return Ok(Time::END_OF_DAY);
        }
        return Err(OpeningHoursError::InvalidTime(s.to_string()));
    }
    Time::from_hms(hour, minute).ok_or_else(|| OpeningHoursError::InvalidTime(s.to_string()))
}

/// Parse a structured-data date: `"YYYY-MM-DD"`, ignoring any time part
/// after a `T` or a space.
fn parse_structured_date(s: &str) -> Result<NaiveDate, OpeningHoursError> {
    let date_part = s.trim().split(['T', ' ']).next().unwrap_or("");
    parse_full_date(date_part).ok_or_else(|| OpeningHoursError::InvalidDate(s.to_string()))
}

/// Builder for [`OpeningHours`].
///
/// Each `day` / weekday call replaces that weekday's ranges. Ranges on
/// one day must not overlap; set
/// [`merge_overlapping_ranges`](Self::merge_overlapping_ranges) to merge
/// them instead of erroring.
#[derive(Debug, Default)]
pub struct OpeningHoursBuilder {
    hours: OpeningHours,
    merge_overlapping: bool,
    ignore_data: bool,
    /// Weekdays already set through `set_day_checked` (JSON factory).
    days_set: [bool; 7],
}

impl OpeningHoursBuilder {
    /// Set one or more ranges for a weekday. Ranges are strings like
    /// `"09:00-17:00"`; pass several for split days (`"09:00-12:00"`,
    /// `"13:00-17:00"`). Replaces any ranges set before for this day.
    pub fn day(self, day: Weekday, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        let parsed = TimeRange::from_list(ranges)?;
        self.set_day_ranges(day, parsed)
    }

    /// Set typed ranges for a weekday.
    pub fn day_ranges(
        self,
        day: Weekday,
        ranges: Vec<TimeRange>,
    ) -> Result<Self, OpeningHoursError> {
        self.set_day_ranges(day, ranges)
    }

    /// Set ranges for a weekday with JSON metadata for the day.
    pub fn day_with_data(
        mut self,
        day: Weekday,
        ranges: &[&str],
        data: Value,
    ) -> Result<Self, OpeningHoursError> {
        let parsed = TimeRange::from_list(ranges)?;
        let mut day_hours = if self.merge_overlapping {
            OpeningHoursForDay::from_merged_ranges(parsed, self.ignore_data)?
        } else {
            OpeningHoursForDay::from_ranges(parsed)?
        };
        day_hours = day_hours.with_data(data);
        self.hours.days[day.num_days_from_monday() as usize] = day_hours;
        Ok(self)
    }

    /// Set the same ranges for several weekdays at once.
    pub fn weekdays(
        mut self,
        days: &[Weekday],
        ranges: &[&str],
    ) -> Result<Self, OpeningHoursError> {
        for &day in days {
            self = self.day(day, ranges)?;
        }
        Ok(self)
    }

    /// Ranges for Monday.
    pub fn monday(self, ranges: &str) -> Result<Self, OpeningHoursError> {
        self.day(Weekday::Mon, &[ranges])
    }

    /// Ranges for Tuesday.
    pub fn tuesday(self, ranges: &str) -> Result<Self, OpeningHoursError> {
        self.day(Weekday::Tue, &[ranges])
    }

    /// Ranges for Wednesday.
    pub fn wednesday(self, ranges: &str) -> Result<Self, OpeningHoursError> {
        self.day(Weekday::Wed, &[ranges])
    }

    /// Ranges for Thursday.
    pub fn thursday(self, ranges: &str) -> Result<Self, OpeningHoursError> {
        self.day(Weekday::Thu, &[ranges])
    }

    /// Ranges for Friday.
    pub fn friday(self, ranges: &str) -> Result<Self, OpeningHoursError> {
        self.day(Weekday::Fri, &[ranges])
    }

    /// Ranges for Saturday.
    pub fn saturday(self, ranges: &str) -> Result<Self, OpeningHoursError> {
        self.day(Weekday::Sat, &[ranges])
    }

    /// Ranges for Sunday.
    pub fn sunday(self, ranges: &str) -> Result<Self, OpeningHoursError> {
        self.day(Weekday::Sun, &[ranges])
    }

    /// Set the hours for one exception date, replacing the weekly
    /// schedule on that date. An empty range list closes the date.
    pub fn exception(self, date: NaiveDate, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        let day = OpeningHoursForDay::from_strings(ranges)?;
        self.set_exception(ExceptionKey::Full(date), day)
    }

    /// Set the hours for one exception date from a typed day value.
    pub fn exception_day(
        self,
        date: NaiveDate,
        day: OpeningHoursForDay,
    ) -> Result<Self, OpeningHoursError> {
        self.set_exception(ExceptionKey::Full(date), day)
    }

    /// Close the business on one date.
    pub fn close_on(self, date: NaiveDate) -> Result<Self, OpeningHoursError> {
        self.exception(date, &[])
    }

    /// Set the hours for a recurring exception: every year on
    /// `month`/`day` (February 29 is allowed). An empty range list
    /// closes the date.
    pub fn recurring_exception(
        self,
        month: u32,
        day: u32,
        ranges: &[&str],
    ) -> Result<Self, OpeningHoursError> {
        if NaiveDate::from_ymd_opt(2024, month, day).is_none() {
            return Err(OpeningHoursError::InvalidDate(format!(
                "{month:02}-{day:02}"
            )));
        }
        let hours = OpeningHoursForDay::from_strings(ranges)?;
        self.set_exception(ExceptionKey::Recurring(month, day), hours)
    }

    /// Set the hours for a recurring exception from a typed day value.
    pub fn recurring_exception_day(
        self,
        month: u32,
        day: u32,
        hours: OpeningHoursForDay,
    ) -> Result<Self, OpeningHoursError> {
        if NaiveDate::from_ymd_opt(2024, month, day).is_none() {
            return Err(OpeningHoursError::InvalidDate(format!(
                "{month:02}-{day:02}"
            )));
        }
        self.set_exception(ExceptionKey::Recurring(month, day), hours)
    }

    /// Close the business every year on `month`/`day`.
    pub fn close_on_recurring(self, month: u32, day: u32) -> Result<Self, OpeningHoursError> {
        self.recurring_exception(month, day, &[])
    }

    /// Set the hours for every date from `start` to `end` inclusive.
    /// The range must not be reversed and must span at most 366 days.
    pub fn exception_range(
        mut self,
        start: NaiveDate,
        end: NaiveDate,
        ranges: &[&str],
    ) -> Result<Self, OpeningHoursError> {
        if end < start {
            return Err(OpeningHoursError::InvalidDate(format!(
                "exception range {start} to {end} is reversed"
            )));
        }
        if (end - start).num_days() > 366 {
            return Err(OpeningHoursError::InvalidDate(format!(
                "exception range {start} to {end} spans more than 366 days"
            )));
        }
        let day = OpeningHoursForDay::from_strings(ranges)?;
        let mut date = start;
        loop {
            self = self.set_exception(ExceptionKey::Full(date), day.clone())?;
            if date >= end {
                break;
            }
            date = date.checked_add_signed(Duration::days(1)).ok_or_else(|| {
                OpeningHoursError::InvalidDate(format!(
                    "exception range {start} to {end} overflows the calendar"
                ))
            })?;
        }
        Ok(self)
    }

    /// Set the hours for a recurring month/day range within one year,
    /// e.g. December 24 to December 26. The range must not be reversed;
    /// split year-end holidays into two ranges.
    pub fn recurring_exception_range(
        mut self,
        start: (u32, u32),
        end: (u32, u32),
        ranges: &[&str],
    ) -> Result<Self, OpeningHoursError> {
        if NaiveDate::from_ymd_opt(2024, start.0, start.1).is_none()
            || NaiveDate::from_ymd_opt(2024, end.0, end.1).is_none()
        {
            return Err(OpeningHoursError::InvalidDate(format!(
                "invalid recurring range {:02}-{:02} to {:02}-{:02}",
                start.0, start.1, end.0, end.1
            )));
        }
        if end < start {
            return Err(OpeningHoursError::InvalidDate(format!(
                "recurring range {:02}-{:02} to {:02}-{:02} is reversed; split year-end holidays into two ranges",
                start.0, start.1, end.0, end.1
            )));
        }
        let day = OpeningHoursForDay::from_strings(ranges)?;
        let mut current = start;
        loop {
            self =
                self.set_exception(ExceptionKey::Recurring(current.0, current.1), day.clone())?;
            if current >= end {
                break;
            }
            let date =
                NaiveDate::from_ymd_opt(2024, current.0, current.1).unwrap() + Duration::days(1);
            current = (date.month(), date.day());
        }
        Ok(self)
    }

    /// Allow overnight ranges to count for `is_open_at` on the
    /// following day. Off by default.
    pub fn overflow(mut self, overflow: bool) -> Self {
        self.hours.overflow = overflow;
        self
    }

    /// Set the IANA timezone the schedule's naive times are wall times in.
    pub fn timezone(mut self, timezone: Tz) -> Self {
        self.hours.timezone = Some(timezone);
        self
    }

    /// Set the IANA timezone `*_tz` results are converted to.
    pub fn output_timezone(mut self, timezone: Tz) -> Self {
        self.hours.output_timezone = Some(timezone);
        self
    }

    /// Set the search horizon in days (default 8, or 366 when any
    /// exception is present).
    pub fn day_limit(mut self, limit: usize) -> Self {
        self.hours.day_limit = Some(limit);
        self
    }

    /// Merge overlapping ranges on a day instead of erroring. Ranges
    /// with different metadata are only merged when `ignore_data` was
    /// also enabled through the JSON factory; the builder merges only
    /// ranges with equal metadata.
    pub fn merge_overlapping_ranges(mut self, merge: bool) -> Self {
        self.merge_overlapping = merge;
        self
    }

    /// Add a filter: a closure that takes a date and returns that date's
    /// hours, or `None` when it does not apply. The first filter
    /// returning `Some` wins, ahead of exceptions and the weekly
    /// schedule.
    pub fn filter<F>(mut self, filter: F) -> Self
    where
        F: Fn(NaiveDate) -> Option<OpeningHoursForDay> + 'static,
    {
        self.hours.filters.push(Box::new(filter));
        self
    }

    /// Close the business on every public holiday in `holidays`
    /// (any year: `Holidays::is_holiday` uses the date's own year).
    /// Requires the `holidays` feature.
    #[cfg(feature = "holidays")]
    pub fn close_on_holidays(mut self, holidays: rupirate_holidays::Holidays) -> Self {
        self.hours
            .filters
            .push(Box::new(move |date| match holidays.is_holiday(date) {
                Ok(true) => Some(OpeningHoursForDay::new()),
                _ => None,
            }));
        self
    }

    /// Finish building.
    pub fn build(self) -> OpeningHours {
        self.hours
    }

    /// Set a weekday's ranges, validating overlap (or merging when
    /// merging is enabled). Used by `day` and friends.
    fn set_day_ranges(
        mut self,
        day: Weekday,
        ranges: Vec<TimeRange>,
    ) -> Result<Self, OpeningHoursError> {
        let day_hours = if self.merge_overlapping {
            OpeningHoursForDay::from_merged_ranges(ranges, self.ignore_data)?
        } else {
            OpeningHoursForDay::from_ranges(ranges)?
        };
        self.hours.days[day.num_days_from_monday() as usize] = day_hours;
        Ok(self)
    }

    /// Set a weekday's hours, erroring if the weekday was already set
    /// (used by the JSON factory, where duplicate definitions error).
    fn set_day_checked(
        mut self,
        day: Weekday,
        hours: OpeningHoursForDay,
    ) -> Result<Self, OpeningHoursError> {
        let index = day.num_days_from_monday() as usize;
        if self.days_set[index] {
            return Err(OpeningHoursError::DuplicateDefinition(format!(
                "weekday {:?} is defined twice",
                weekday_name(day)
            )));
        }
        self.days_set[index] = true;
        self.hours.days[index] = hours;
        Ok(self)
    }

    /// Insert an exception, erroring on a duplicate key.
    fn set_exception(
        mut self,
        key: ExceptionKey,
        day: OpeningHoursForDay,
    ) -> Result<Self, OpeningHoursError> {
        if self.hours.exceptions.contains_key(&key) {
            return Err(OpeningHoursError::DuplicateDefinition(key.formatted()));
        }
        self.hours.exceptions.insert(key, day);
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use proptest::prelude::*;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_time(NaiveTime::from_hms_opt(h, min, 0).unwrap())
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn weekday_hours() -> OpeningHours {
        // 2026-12-07 is a Monday.
        OpeningHours::builder()
            .monday("09:00-12:00")
            .unwrap()
            .tuesday("09:00-17:00")
            .unwrap()
            .build()
    }

    fn nightclub_hours() -> OpeningHours {
        OpeningHours::builder()
            .overflow(true)
            .day(Weekday::Fri, &["22:00-02:00"])
            .unwrap()
            .build()
    }

    #[test]
    fn open_during_hours_closed_outside() {
        let h = weekday_hours();
        assert!(h.is_open_at(at(2026, 12, 7, 10, 0)));
        assert!(!h.is_open_at(at(2026, 12, 7, 8, 59)));
        assert!(!h.is_open_at(at(2026, 12, 7, 12, 0))); // end is exclusive
        assert!(h.is_open_at(at(2026, 12, 8, 16, 59)));
        assert!(!h.is_open_at(at(2026, 12, 9, 10, 0))); // Wednesday: no hours
    }

    #[test]
    fn split_day_with_two_ranges() {
        let h = OpeningHours::builder()
            .day(Weekday::Mon, &["09:00-12:00", "13:00-17:00"])
            .unwrap()
            .build();
        assert!(h.is_open_at(at(2026, 12, 7, 11, 0)));
        assert!(!h.is_open_at(at(2026, 12, 7, 12, 30)));
        assert!(h.is_open_at(at(2026, 12, 7, 14, 0)));
    }

    #[test]
    fn overnight_range_spills_past_midnight() {
        let h = nightclub_hours();
        // 2026-12-11 is a Friday.
        assert!(h.is_open_at(at(2026, 12, 11, 23, 0)));
        assert!(h.is_open_at(at(2026, 12, 12, 1, 0))); // Saturday 01:00
        assert!(!h.is_open_at(at(2026, 12, 12, 3, 0)));
        assert!(!h.is_open_at(at(2026, 12, 11, 21, 0)));
    }

    #[test]
    fn overnight_spill_needs_overflow_flag() {
        let h = OpeningHours::builder()
            .day(Weekday::Fri, &["22:00-02:00"])
            .unwrap()
            .build();
        assert!(h.is_open_at(at(2026, 12, 11, 23, 0)));
        assert!(!h.is_open_at(at(2026, 12, 12, 1, 0)));
        // But the range lookup still reports the spill.
        assert!(h.current_open_range(at(2026, 12, 12, 1, 0)).is_some());
    }

    #[test]
    fn next_open_at_skips_the_current_range() {
        let h = weekday_hours();
        assert_eq!(
            h.next_open_at(at(2026, 12, 7, 7, 0)),
            Some(at(2026, 12, 7, 9, 0))
        );
        // Monday 13:00 is after Monday's only range; next is Tuesday 09:00.
        assert_eq!(
            h.next_open_at(at(2026, 12, 7, 13, 0)),
            Some(at(2026, 12, 8, 9, 0))
        );
        // Already open: the current range is skipped, so the next
        // opening is Tuesday 09:00.
        assert_eq!(
            h.next_open_at(at(2026, 12, 7, 10, 0)),
            Some(at(2026, 12, 8, 9, 0))
        );
        // Exactly at an opening time: still the next range.
        assert_eq!(
            h.next_open_at(at(2026, 12, 7, 9, 0)),
            Some(at(2026, 12, 8, 9, 0))
        );
    }

    #[test]
    fn next_close_at_finds_closing_time() {
        let h = weekday_hours();
        assert_eq!(
            h.next_close_at(at(2026, 12, 7, 10, 0)),
            Some(at(2026, 12, 7, 12, 0))
        );
        // Closed now: next close is after the next opening.
        assert_eq!(
            h.next_close_at(at(2026, 12, 7, 13, 0)),
            Some(at(2026, 12, 8, 17, 0))
        );
    }

    #[test]
    fn overnight_close_is_the_next_day() {
        let h = nightclub_hours();
        assert_eq!(
            h.next_close_at(at(2026, 12, 11, 23, 30)),
            Some(at(2026, 12, 12, 2, 0))
        );
    }

    #[test]
    fn previous_open_and_close() {
        let h = weekday_hours();
        // Inside Monday's range: previous open is its start.
        assert_eq!(
            h.previous_open_at(at(2026, 12, 7, 10, 0)),
            Some(at(2026, 12, 7, 9, 0))
        );
        // Before Monday opens: the previous opening is the previous
        // Tuesday, 6 days back, inside the 8-day horizon.
        assert_eq!(
            h.previous_open_at(at(2026, 12, 7, 8, 0)),
            Some(at(2026, 12, 1, 9, 0))
        );
        // Previous close before Tuesday opens: Monday's close.
        assert_eq!(
            h.previous_close_at(at(2026, 12, 8, 8, 0)),
            Some(at(2026, 12, 7, 12, 0))
        );
        // Exactly at a closing boundary: the boundary counts.
        assert_eq!(
            h.previous_close_at(at(2026, 12, 7, 12, 0)),
            Some(at(2026, 12, 7, 12, 0))
        );
    }

    #[test]
    fn empty_schedule_is_never_open() {
        let h = OpeningHours::builder().build();
        assert!(!h.is_open_at(at(2026, 12, 7, 10, 0)));
        assert_eq!(h.next_open_at(at(2026, 12, 7, 10, 0)), None);
        assert!(h.is_always_closed());
        assert!(!h.is_always_open());
    }

    #[test]
    fn invalid_range_is_an_error() {
        assert!(matches!(
            TimeRange::parse("notarange"),
            Err(OpeningHoursError::InvalidRange(_))
        ));
        assert!(matches!(
            TimeRange::parse("25:00-26:00"),
            Err(OpeningHoursError::InvalidTime(_))
        ));
        assert!(matches!(
            TimeRange::parse("24:00-02:00"),
            Err(OpeningHoursError::InvalidRange(_))
        ));
    }

    #[test]
    fn time_24_00() {
        assert_eq!(Time::parse("24:00").unwrap(), Time::END_OF_DAY);
        assert_eq!(Time::END_OF_DAY.to_string(), "24:00");
        assert!(Time::parse("24:01").is_err());
        assert!(Time::END_OF_DAY.to_naive_time().is_none());
        let range = TimeRange::parse("22:00-24:00").unwrap();
        assert!(!range.overflows_next_day());
        assert_eq!(range.duration_minutes(), 120);
    }

    #[test]
    fn full_day_range_is_24_hours() {
        let h = OpeningHours::builder()
            .day(Weekday::Mon, &["00:00-24:00"])
            .unwrap()
            .build();
        assert!(h.is_open_at(at(2026, 12, 7, 0, 0)));
        assert!(h.is_open_at(at(2026, 12, 7, 23, 59)));
        assert!(!h.is_open_at(at(2026, 12, 8, 0, 0)));
        assert!(!h.is_always_open()); // only Monday is full-day
    }

    #[test]
    fn always_open_needs_every_day() {
        let h = OpeningHours::builder()
            .weekdays(
                &[
                    Weekday::Mon,
                    Weekday::Tue,
                    Weekday::Wed,
                    Weekday::Thu,
                    Weekday::Fri,
                    Weekday::Sat,
                    Weekday::Sun,
                ],
                &["00:00-24:00"],
            )
            .unwrap()
            .build();
        assert!(h.is_always_open());
        assert!(!h.is_always_closed());
    }

    #[test]
    fn overlapping_ranges_are_rejected_and_merged() {
        let err = OpeningHours::builder()
            .day(Weekday::Mon, &["09:00-12:00", "11:00-13:00"])
            .unwrap_err();
        assert!(matches!(err, OpeningHoursError::OverlappingRanges(_)));
        // Touching ranges are fine.
        let h = OpeningHours::builder()
            .day(Weekday::Mon, &["09:00-12:00", "12:00-13:00"])
            .unwrap()
            .build();
        assert!(h.is_open_at(at(2026, 12, 7, 12, 30)));
        // Merging combines the overlap.
        let merged = OpeningHours::builder()
            .merge_overlapping_ranges(true)
            .day(Weekday::Mon, &["09:00-12:00", "11:00-13:00"])
            .unwrap()
            .build();
        assert_eq!(merged.ranges_for_day(Weekday::Mon).len(), 1);
        assert_eq!(
            merged.ranges_for_day(Weekday::Mon)[0].to_string(),
            "09:00-13:00"
        );
    }

    #[test]
    fn exceptions_override_the_week() {
        let h = OpeningHours::builder()
            .monday("09:00-17:00")
            .unwrap()
            .close_on(date(2026, 12, 7))
            .unwrap()
            .recurring_exception(12, 25, &["10:00-14:00"])
            .unwrap()
            .build();
        // Monday 2026-12-07 is closed by exception.
        assert!(!h.is_open_at(at(2026, 12, 7, 10, 0)));
        // Christmas 2026 (a Friday) has special hours.
        assert!(h.is_open_at(at(2026, 12, 25, 11, 0)));
        assert!(!h.is_open_at(at(2026, 12, 25, 15, 0)));
        // The next opening after the closed Monday is... the exception
        // only covers that one Monday, so the following Monday.
        assert_eq!(
            h.next_open_at(at(2026, 12, 7, 10, 0)),
            Some(at(2026, 12, 14, 9, 0))
        );
    }

    #[test]
    fn full_date_exception_beats_recurring() {
        let h = OpeningHours::builder()
            .monday("09:00-17:00")
            .unwrap()
            .recurring_exception(12, 7, &["10:00-11:00"])
            .unwrap()
            .close_on(date(2026, 12, 7))
            .unwrap()
            .build();
        assert!(!h.is_open_at(at(2026, 12, 7, 10, 30)));
        // Another year, the recurring exception applies (2027-12-07 is
        // a Tuesday, so only the exception hours count).
        assert!(h.is_open_at(at(2027, 12, 7, 10, 30)));
        assert!(!h.is_open_at(at(2027, 12, 7, 11, 30)));
    }

    #[test]
    fn filter_beats_exception() {
        let h = OpeningHours::builder()
            .monday("09:00-17:00")
            .unwrap()
            .close_on(date(2026, 12, 7))
            .unwrap()
            .filter(|d| {
                if d == date(2026, 12, 7) {
                    Some(OpeningHoursForDay::from_strings(&["08:00-09:00"]).unwrap())
                } else {
                    None
                }
            })
            .build();
        assert!(h.is_open_at(at(2026, 12, 7, 8, 30)));
        assert!(!h.is_open_at(at(2026, 12, 7, 10, 0)));
    }

    #[test]
    fn is_open_on_forms() {
        let h = weekday_hours();
        assert!(h.is_open_on("monday").unwrap());
        assert!(h.is_open_on("Monday").unwrap());
        assert!(!h.is_open_on("sunday").unwrap());
        assert!(h.is_open_on("2026-12-07").unwrap());
        assert!(!h.is_open_on("2026-12-09").unwrap());
        assert!(h.is_open_on("12-07").unwrap());
        assert!(h.is_closed_on("sunday").unwrap());
        assert!(h.is_open_on("funday").is_err());
    }

    #[test]
    fn week_grouping() {
        let h = OpeningHours::builder()
            .weekdays(
                &[
                    Weekday::Mon,
                    Weekday::Tue,
                    Weekday::Wed,
                    Weekday::Thu,
                    Weekday::Fri,
                ],
                &["09:00-17:00"],
            )
            .unwrap()
            .saturday("10:00-14:00")
            .unwrap()
            .build();
        let combined = h.for_week_combined();
        assert_eq!(combined.len(), 3); // weekdays, Saturday, Sunday (closed)
        assert_eq!(combined[0].0.len(), 5);
        let consecutive = h.for_week_consecutive_days();
        assert_eq!(consecutive.len(), 3);
        assert_eq!(h.regular_closing_days(), vec![Weekday::Sun]);
        assert_eq!(h.regular_closing_days_iso(), vec![7]);
    }

    #[test]
    fn current_open_range_overnight() {
        let h = nightclub_hours();
        let range = h.current_open_range(at(2026, 12, 11, 23, 30)).unwrap();
        assert_eq!(range.start(), at(2026, 12, 11, 22, 0));
        assert_eq!(range.end(), at(2026, 12, 12, 2, 0));
        let spill = h.current_open_range(at(2026, 12, 12, 1, 0)).unwrap();
        assert_eq!(spill.start(), at(2026, 12, 11, 22, 0));
        assert_eq!(spill.end(), at(2026, 12, 12, 2, 0));
        assert!(h.current_open_range(at(2026, 12, 12, 3, 0)).is_none());
    }

    #[test]
    fn diff_open_and_closed() {
        let h = weekday_hours();
        // Monday 08:00 to 13:00: open 09:00-12:00 = 3 hours.
        assert_eq!(
            h.diff_in_open_hours(at(2026, 12, 7, 8, 0), at(2026, 12, 7, 13, 0)),
            3.0
        );
        assert_eq!(
            h.diff_in_closed_hours(at(2026, 12, 7, 8, 0), at(2026, 12, 7, 13, 0)),
            2.0
        );
        // Reversed: the sign flips.
        assert_eq!(
            h.diff_in_open_minutes(at(2026, 12, 7, 13, 0), at(2026, 12, 7, 8, 0)),
            -180.0
        );
        // Overnight ranges count their night part.
        let n = nightclub_hours();
        assert_eq!(
            n.diff_in_open_hours(at(2026, 12, 11, 21, 0), at(2026, 12, 12, 3, 0)),
            4.0
        );
    }

    #[test]
    fn json_create_and_round_trip() {
        let h = OpeningHours::create(json!({
            "monday to friday": ["09:00-12:00", "13:00-18:00"],
            "saturday": ["10:00-14:00"],
            "exceptions": {
                "2016-12-25": [],
                "01-01": [],
                "12-25": ["09:00-12:00"]
            },
            "overflow": true,
        }))
        .unwrap();
        assert!(h.is_open_at(at(2026, 12, 7, 10, 0)));
        // The full-date exception closes 2016-12-25.
        assert!(!h.is_open_at(at(2016, 12, 25, 10, 0)));
        // The recurring 12-25 exception gives special hours instead.
        assert!(h.is_open_at(at(2026, 12, 25, 10, 0)));
        assert!(h.is_open_at(at(2027, 12, 25, 10, 0))); // recurring exception
        assert!(h.overflow());
        let back = OpeningHours::create(h.to_definition()).unwrap();
        assert_eq!(back.to_definition(), h.to_definition());
    }

    #[test]
    fn json_create_rejects_duplicates_and_overlaps() {
        assert!(matches!(
            OpeningHours::create(json!({
                "monday": ["09:00-12:00"],
                "monday to wednesday": ["09:00-12:00"],
            })),
            Err(OpeningHoursError::DuplicateDefinition(_))
        ));
        assert!(matches!(
            OpeningHours::create(json!({
                "monday": ["09:00-12:00", "11:00-13:00"],
            })),
            Err(OpeningHoursError::OverlappingRanges(_))
        ));
        let merged = OpeningHours::create_and_merge_overlapping_ranges(
            json!({"monday": ["09:00-12:00", "11:00-13:00"]}),
            true,
        )
        .unwrap();
        assert_eq!(merged.ranges_for_day(Weekday::Mon).len(), 1);
    }

    #[test]
    fn structured_data_round_trip() {
        let h = OpeningHours::create_from_structured_data(json!([
            {
                "@type": "OpeningHoursSpecification",
                "opens": "08:00", "closes": "12:00",
                "dayOfWeek": ["https://schema.org/Monday", "Tuesday"]
            },
            {
                "@type": "OpeningHoursSpecification",
                "opens": "00:00", "closes": "00:00",
                "validFrom": "2023-12-25", "validThrough": "2023-12-25"
            }
        ]))
        .unwrap();
        assert!(h.is_open_at(at(2026, 12, 7, 10, 0))); // Monday
        assert!(h.is_open_at(at(2026, 12, 8, 10, 0))); // Tuesday
        assert!(!h.is_open_at(at(2023, 12, 25, 10, 0))); // Christmas exception
        let exported = h.as_structured_data();
        let back = OpeningHours::create_from_structured_data(exported).unwrap();
        assert_eq!(back.to_definition(), h.to_definition());
    }

    #[test]
    fn structured_data_rules() {
        // 23:59 closes at the end of the day; seconds are stripped.
        let h = OpeningHours::create_from_structured_data(json!([{
            "dayOfWeek": "Monday",
            "opens": "08:00:30",
            "closes": "23:59"
        }]))
        .unwrap();
        assert!(h.is_open_at(at(2026, 12, 7, 23, 59)));
        assert!(!h.is_open_at(at(2026, 12, 8, 0, 0)));
        // PublicHolidays is unsupported.
        assert!(matches!(
            OpeningHours::create_from_structured_data(json!([{
                "dayOfWeek": "PublicHolidays",
                "opens": "08:00",
                "closes": "12:00"
            }])),
            Err(OpeningHoursError::InvalidStructuredData(_))
        ));
    }

    #[test]
    fn timezone_aware_queries() {
        use chrono_tz::Tz;
        let mut h = OpeningHours::builder()
            .monday("09:00-17:00")
            .unwrap()
            .build();
        h.set_timezone(Some(Tz::America__New_York));
        // Monday 2026-12-07 14:00 UTC is 09:00 in New York (EST).
        let utc_14 = Tz::UTC.with_ymd_and_hms(2026, 12, 7, 14, 0, 0).unwrap();
        assert!(h.is_open_at_tz(utc_14));
        let utc_13 = Tz::UTC.with_ymd_and_hms(2026, 12, 7, 13, 59, 0).unwrap();
        assert!(!h.is_open_at_tz(utc_13));
        // Next opening from Sunday in New York terms.
        let sunday = Tz::America__New_York
            .with_ymd_and_hms(2026, 12, 6, 12, 0, 0)
            .unwrap();
        let next = h.next_open_at_tz(sunday).unwrap();
        assert_eq!(
            next,
            Tz::America__New_York
                .with_ymd_and_hms(2026, 12, 7, 9, 0, 0)
                .unwrap()
        );
    }

    #[test]
    fn search_options_cap_and_until() {
        let h = weekday_hours();
        let from = at(2026, 12, 7, 7, 0);
        // Cap before the next opening: the cap comes back instead.
        let capped = h
            .next_open_at_with(
                from,
                SearchOptions {
                    cap: Some(at(2026, 12, 7, 8, 0)),
                    search_until: None,
                },
            )
            .unwrap();
        assert_eq!(capped, at(2026, 12, 7, 8, 0));
        // Search-until before the next opening: no result.
        assert_eq!(
            h.next_open_at_with(
                from,
                SearchOptions {
                    cap: None,
                    search_until: Some(at(2026, 12, 7, 8, 0)),
                },
            ),
            None
        );
    }

    #[test]
    fn day_limit_is_366_with_exceptions() {
        let h = OpeningHours::builder()
            .monday("09:00-17:00")
            .unwrap()
            .close_on(date(2026, 12, 7))
            .unwrap()
            .build();
        assert_eq!(h.day_limit(), 366);
        assert_eq!(OpeningHours::builder().build().day_limit(), 8);
    }

    #[test]
    fn calendar_edges_do_not_panic() {
        let h = weekday_hours();
        // First and last representable dates. 0001-01-01 is a Monday in
        // the proleptic Gregorian calendar, so it is open at 10:00;
        // 0001-01-03 is a Wednesday, so it is closed. Chrono dates run
        // past year 1 and year 9999, so the searches walk into year 0
        // and year 10000 instead of stopping: 9999-12-31 is a Friday,
        // so the next opening is Monday 10000-01-03.
        assert!(h.is_open_at(at(1, 1, 1, 10, 0)));
        assert!(!h.is_open_at(at(1, 1, 3, 10, 0)));
        assert_eq!(
            h.previous_open_at(at(1, 1, 1, 8, 0)),
            Some(at(0, 12, 26, 9, 0))
        );
        assert_eq!(
            h.next_open_at(at(9999, 12, 31, 10, 0)),
            Some(at(10000, 1, 3, 9, 0))
        );
        assert_eq!(
            h.next_close_at(at(9999, 12, 31, 10, 0)),
            Some(at(10000, 1, 3, 12, 0))
        );
        assert_eq!(
            h.previous_close_at(at(1, 1, 1, 10, 0)),
            Some(at(0, 12, 26, 17, 0))
        );
        // diff across the whole span does not panic (it is slow by
        // design: one iteration per day, so keep the span small here).
        assert_eq!(
            h.diff_in_open_hours(at(2026, 12, 7, 0, 0), at(2026, 12, 8, 0, 0)),
            3.0
        );
    }

    proptest! {
        #[test]
        fn fuzz_time_range_parse_never_panics(s in ".*") {
            // Any string must parse or fail cleanly, never panic.
            let _ = TimeRange::parse(&s);
        }

        #[test]
        fn fuzz_time_parse_never_panics(s in ".*") {
            let _ = Time::parse(&s);
        }

        #[test]
        fn fuzz_json_create_never_panics(s in ".*") {
            // Arbitrary JSON text must fail cleanly, never panic.
            if let Ok(value) = serde_json::from_str::<Value>(&s) {
                let _ = OpeningHours::create(value);
            }
        }
    }
}
