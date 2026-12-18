use std::fmt;
use std::str::FromStr;

use chrono::{Duration, NaiveDateTime, NaiveTime, Timelike};
use serde_json::Value;

use crate::error::OpeningHoursError;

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

    /// Parse `"HH:MM"`. A single-digit hour (`"9:00"`) is accepted; the
    /// minute must be two digits. Signs and inner whitespace are not
    /// accepted. `24:00` is accepted; `24:01` is not.
    pub fn parse(s: &str) -> Result<Time, OpeningHoursError> {
        let s = s.trim();
        let invalid = || OpeningHoursError::InvalidTime(s.to_string());
        let (h, m) = s.split_once(':').ok_or_else(invalid)?;
        if h.is_empty() || h.len() > 2 || !h.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid());
        }
        if m.len() != 2 || !m.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid());
        }
        let hour: u32 = h.parse().map_err(|_| invalid())?;
        let minute: u32 = m.parse().map_err(|_| invalid())?;
        Self::from_hms(hour, minute).ok_or_else(invalid)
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
    pub(crate) start: Time,
    pub(crate) end: Time,
    pub(crate) data: Option<Value>,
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

    /// Is this a full-day range (`00:00-24:00` or `00:00-00:00`)?
    pub fn is_full_day(&self) -> bool {
        self.start.is_midnight() && (self.end.is_end_of_day() || self.end.is_midnight())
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
    pub(crate) ranges: Vec<TimeRange>,
    pub(crate) data: Option<Value>,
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
        crate::definition::parse_day_definition(value, false, false)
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

    /// The ranges as a slice, in start-time order.
    pub fn ranges(&self) -> &[TimeRange] {
        &self.ranges
    }

    /// Is this day open around the clock (one full-day range)?
    pub fn is_full_day(&self) -> bool {
        self.ranges.len() == 1 && self.ranges[0].is_full_day()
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

impl SearchOptions {
    /// No cap and no cutoff.
    pub fn new() -> Self {
        SearchOptions::default()
    }

    /// Cap the result at `cap`: a later opening or closing returns
    /// `cap` itself instead.
    pub fn with_cap(mut self, cap: NaiveDateTime) -> Self {
        self.cap = Some(cap);
        self
    }

    /// Fail the search (`None`) when it would pass `until`.
    pub fn with_search_until(mut self, until: NaiveDateTime) -> Self {
        self.search_until = Some(until);
        self
    }
}
