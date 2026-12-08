//! A date/time period with precision and boundary control.
//!
//! A [`Period`] stores a raw `start` and `end` ([`chrono::DateTime<Utc>`])
//! plus a [`Precision`] and [`Boundaries`]. Every comparison first reduces
//! the period to its *effective* half-open interval:
//!
//! * the effective start is the start rounded down to the precision, moved
//!   one precision unit inward when the start is excluded;
//! * the effective end is the end rounded down to the precision, moved one
//!   precision unit outward when the end is included.
//!
//! So `Period::new` (second precision, end excluded) behaves exactly like
//! the original half-open `[start, end)` interval, while
//! `Period::make` with day precision and no exclusions behaves like
//! Spatie's `Period::make('2021-01-01', '2021-01-31')`: both endpoint
//! days are included and `length()` is 31.
//!
//! Instants are compared at whole-second resolution at the finest
//! precision; sub-second parts are truncated when a period is reduced to
//! its effective interval. Periods are immutable: every operation returns
//! a new period or collection.
//!
//! Unlike Spatie's package, periods of different precisions *can* be
//! compared: each period is reduced to its own effective interval first,
//! then the intervals are compared. No precision-mismatch error exists.

use chrono::{DateTime, Datelike, Duration, Months, NaiveDate, Utc};
use std::fmt;
use std::str::FromStr;

use crate::collection::PeriodCollection;
use crate::error::{truncate_input, PeriodError};
use crate::{Boundaries, Precision};

/// A date/time interval with precision and boundary control.
///
/// `Period::new` creates the usual half-open interval `[start, end)` at
/// second precision. Use [`Period::make`] when you need another precision
/// or boundary style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Period {
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    precision: Precision,
    boundaries: Boundaries,
}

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

/// Build a period whose effective interval is exactly `[start, end)`.
///
/// The result keeps the caller's precision and boundary style when that
/// style can represent the interval; near the edges of the timeline
/// (where moving an endpoint by one unit would overflow) it falls back
/// to a plain half-open period with the same effective interval.
/// Returns `None` when the interval is empty.
pub(crate) fn from_effective(
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    precision: Precision,
    boundaries: Boundaries,
) -> Option<Period> {
    if start >= end {
        return None;
    }
    let raw_start = if boundaries.start_included() {
        Some(start)
    } else {
        precision.sub_one(start)
    };
    let raw_end = if boundaries.end_included() {
        precision.sub_one(end)
    } else {
        Some(end)
    };
    match (raw_start, raw_end) {
        (Some(rs), Some(re)) => {
            // `rs <= re` always holds here: the effective interval spans
            // at least one precision unit, so `re >= end - 1 unit >=
            // start >= rs`. `new` still validates, defensively.
            let mut p = Period::new(rs, re).ok()?;
            p.precision = precision;
            p.boundaries = boundaries;
            Some(p)
        }
        _ => Period::new(start, end).ok(),
    }
}

impl Period {
    /// Create a period from `start` (inclusive) to `end` (exclusive),
    /// at second precision.
    ///
    /// Returns an error if `end` is before `start`; an empty period
    /// (`start == end`) is allowed.
    pub fn new(start: DateTime<Utc>, end: DateTime<Utc>) -> Result<Self, PeriodError> {
        if end < start {
            return Err(PeriodError::EndBeforeStart { start, end });
        }
        Ok(Self {
            start,
            end,
            precision: Precision::Second,
            boundaries: Boundaries::ExcludeEnd,
        })
    }

    /// Create a period with explicit precision and boundaries.
    ///
    /// Both endpoints are rounded *down* to the precision first, matching
    /// Spatie's `Period::make` (and period-go's `Parse`): a day-precision
    /// period made from `2026-01-01 10:30` starts at `2026-01-01 00:00`.
    /// Returns an error if `end` is before `start`.
    pub fn make(
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        precision: Precision,
        boundaries: Boundaries,
    ) -> Result<Self, PeriodError> {
        let start = precision.floor(start);
        let end = precision.floor(end);
        let mut p = Self::new(start, end)?;
        p.precision = precision;
        p.boundaries = boundaries;
        Ok(p)
    }

    /// Create a period from date strings, as in Spatie's
    /// `Period::make('2021-01-01', '2021-01-31')`.
    ///
    /// Each side accepts `YYYY-MM-DD` (midnight UTC) or an RFC 3339
    /// timestamp. The period uses day precision with both endpoints
    /// included, so `from_date_strs("2026-01-01", "2026-01-31")` has
    /// length 31.
    pub fn from_date_strs(start: &str, end: &str) -> Result<Self, PeriodError> {
        let start = parse_instant(start).ok_or_else(|| PeriodError::InvalidFormat {
            input: truncate_input(start),
        })?;
        let end = parse_instant(end).ok_or_else(|| PeriodError::InvalidFormat {
            input: truncate_input(end),
        })?;
        Self::make(start, end, Precision::Day, Boundaries::ExcludeNone)
    }

    /// Parse `"START..END"`, the format [`fmt::Display`] writes.
    ///
    /// Each side accepts an RFC 3339 timestamp or `YYYY-MM-DD`.
    /// The parsed period uses second precision with the end excluded.
    pub fn parse(input: &str) -> Result<Self, PeriodError> {
        let (a, b) = input
            .split_once("..")
            .ok_or_else(|| PeriodError::InvalidFormat {
                input: truncate_input(input),
            })?;
        let start = parse_instant(a.trim()).ok_or_else(|| PeriodError::InvalidFormat {
            input: truncate_input(input),
        })?;
        let end = parse_instant(b.trim()).ok_or_else(|| PeriodError::InvalidFormat {
            input: truncate_input(input),
        })?;
        Self::new(start, end)
    }

    /// Create a period without validation (for trusted inputs only).
    ///
    /// When `end < start`, relational methods (`contains`, `overlaps`,
    /// `intersect`, …) return conservative results (`false` / `None` /
    /// empty collections) rather than applying interval logic to an
    /// invalid range. The period keeps second precision with the end
    /// excluded. Prefer [`Period::new`] for any data that is not already
    /// validated.
    pub fn new_unchecked(start: DateTime<Utc>, end: DateTime<Utc>) -> Self {
        Self {
            start,
            end,
            precision: Precision::Second,
            boundaries: Boundaries::ExcludeEnd,
        }
    }

    /// `true` when `end >= start` (the invariant enforced by [`Period::new`]).
    pub fn is_valid(&self) -> bool {
        self.end >= self.start
    }

    /// Create a period starting at `start` lasting `duration`.
    ///
    /// Returns an error when `duration` is negative (that would put `end`
    /// before `start`) or when adding `duration` overflows the timeline.
    pub fn starting_at(start: DateTime<Utc>, duration: Duration) -> Result<Self, PeriodError> {
        let end = start
            .checked_add_signed(duration)
            .ok_or(PeriodError::EndBeforeStart {
                start,
                // Overflow has no representable end; surface the same
                // invariant callers already handle for invalid ranges.
                end: start,
            })?;
        Self::new(start, end)
    }

    /// Create a period ending at `end` lasting `duration`.
    ///
    /// Returns an error when `duration` is negative or when subtracting
    /// it underflows the timeline.
    pub fn ending_at(end: DateTime<Utc>, duration: Duration) -> Result<Self, PeriodError> {
        let start = end
            .checked_sub_signed(duration)
            .ok_or(PeriodError::EndBeforeStart { start: end, end })?;
        Self::new(start, end)
    }

    /// The raw start instant, as passed to the constructor.
    pub fn start(&self) -> DateTime<Utc> {
        self.start
    }

    /// The raw end instant, as passed to the constructor.
    pub fn end(&self) -> DateTime<Utc> {
        self.end
    }

    /// The precision this period compares at.
    pub fn precision(&self) -> Precision {
        self.precision
    }

    /// The boundary style of this period.
    pub fn boundaries(&self) -> Boundaries {
        self.boundaries
    }

    /// The same period with a different precision.
    ///
    /// The raw endpoints do not move; the effective interval can shrink
    /// or grow because rounding and boundary shifts are re-applied at
    /// the new precision.
    pub fn with_precision(&self, precision: Precision) -> Period {
        Period { precision, ..*self }
    }

    /// The same period with a different boundary style.
    ///
    /// The raw endpoints do not move; the effective interval changes to
    /// match the new inclusions.
    pub fn with_boundaries(&self, boundaries: Boundaries) -> Period {
        Period {
            boundaries,
            ..*self
        }
    }

    /// The first instant the period covers.
    ///
    /// This is the start rounded down to the precision, moved one unit
    /// inward when the start is excluded. For a half-open period it is
    /// the (floored) start itself.
    pub fn effective_start(&self) -> DateTime<Utc> {
        self.effective().0
    }

    /// The first instant past the end of the period.
    ///
    /// This is the end rounded down to the precision, moved one unit
    /// outward when the end is included. Together with
    /// [`Period::effective_start`] it is the half-open interval every
    /// comparison in this crate uses.
    pub fn effective_end(&self) -> DateTime<Utc> {
        self.effective().1
    }

    /// The first included instant, same as [`Period::effective_start`].
    pub fn included_start(&self) -> DateTime<Utc> {
        self.effective_start()
    }

    /// The last included instant: one precision unit before the
    /// effective end.
    ///
    /// For an effectively empty period there is no included instant;
    /// the value returned is one unit before the effective end.
    pub fn included_end(&self) -> DateTime<Utc> {
        let end = self.effective_end();
        self.precision.sub_one(end).unwrap_or(end)
    }

    /// `true` when the start instant is part of the period.
    pub fn is_start_included(&self) -> bool {
        self.boundaries.start_included()
    }

    /// `true` when the start instant is not part of the period.
    pub fn is_start_excluded(&self) -> bool {
        self.boundaries.start_excluded()
    }

    /// `true` when the end instant is part of the period.
    pub fn is_end_included(&self) -> bool {
        self.boundaries.end_included()
    }

    /// `true` when the end instant is not part of the period.
    pub fn is_end_excluded(&self) -> bool {
        self.boundaries.end_excluded()
    }

    /// The end rounded *up* to the given precision.
    ///
    /// An end already aligned to the precision is returned unchanged;
    /// otherwise it moves to the start of the next unit. Saturates at
    /// the end of the timeline instead of overflowing.
    pub fn ceiling_end(&self, precision: Precision) -> DateTime<Utc> {
        let floored = precision.floor(self.end);
        if floored == self.end {
            self.end
        } else {
            precision
                .add_one(floored)
                .unwrap_or(DateTime::<Utc>::MAX_UTC)
        }
    }

    /// Length of the period as a raw [`Duration`] (`end - start`).
    pub fn duration(&self) -> Duration {
        self.end - self.start
    }

    /// Length of the period's effective interval as a [`Duration`].
    pub fn effective_duration(&self) -> Duration {
        let (s, e) = self.effective();
        if e <= s {
            Duration::zero()
        } else {
            e - s
        }
    }

    /// Number of precision units the effective interval spans.
    ///
    /// A day-precision period from 2026-01-01 to 2026-01-31 with both
    /// endpoints included has length 31. An effectively empty period
    /// has length 0. Invalid periods have length 0.
    pub fn length(&self) -> i64 {
        if !self.is_valid() {
            return 0;
        }
        let (s, e) = self.effective();
        self.precision.units_between(s, e)
    }

    /// The effective length split into calendar units.
    ///
    /// See [`PeriodDuration`]. Invalid and effectively empty periods
    /// decompose to zero.
    pub fn duration_parts(&self) -> PeriodDuration {
        if !self.is_valid() {
            return PeriodDuration::zero();
        }
        let (s, e) = self.effective();
        if e <= s {
            return PeriodDuration::zero();
        }
        // Whole years first: the anniversary in the end year must not
        // pass the end. Calendar months are added with chrono's clamping
        // (31 Jan + 1 month is 28 Feb); near the end of the timeline the
        // addition can overflow, so step back until it fits.
        let mut years = e.year() - s.year();
        let mut cursor = add_calendar_months(s, years as i64 * 12);
        while cursor.is_none() && years > 0 {
            years -= 1;
            cursor = add_calendar_months(s, years as i64 * 12);
        }
        let mut cursor = cursor.unwrap_or(s);
        if cursor > e {
            years -= 1;
            cursor = add_calendar_months(s, years as i64 * 12).unwrap_or(s);
        }
        let mut months =
            (e.year() - cursor.year()) as i64 * 12 + (e.month() as i64 - cursor.month() as i64);
        let mut month_cursor = add_calendar_months(cursor, months);
        while month_cursor.is_none() && months > 0 {
            months -= 1;
            month_cursor = add_calendar_months(cursor, months);
        }
        let mut month_cursor = month_cursor.unwrap_or(cursor);
        if month_cursor > e {
            months -= 1;
            month_cursor = add_calendar_months(cursor, months).unwrap_or(cursor);
        }
        cursor = month_cursor;
        let days = (e - cursor).num_days();
        cursor += Duration::days(days);
        let rest = e - cursor;
        let hours = rest.num_hours();
        let minutes = rest.num_minutes() % 60;
        let seconds = rest.num_seconds() % 60;
        PeriodDuration {
            years: years as i64,
            months,
            days,
            hours,
            minutes,
            seconds,
        }
    }

    /// `true` when the period has zero raw length (`start == end`).
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// `true` when the period covers no instant at its precision and
    /// boundaries (for example a single day with both endpoints
    /// excluded, or any empty period).
    pub fn is_effectively_empty(&self) -> bool {
        let (s, e) = self.effective();
        s >= e
    }

    /// The effective interval `[effective_start, effective_end)`.
    fn effective(&self) -> (DateTime<Utc>, DateTime<Utc>) {
        let eff_start = if self.boundaries.start_included() {
            self.precision.floor(self.start)
        } else {
            self.precision
                .add_one(self.precision.floor(self.start))
                .unwrap_or(DateTime::<Utc>::MAX_UTC)
        };
        let eff_end = if self.boundaries.end_included() {
            self.precision
                .add_one(self.precision.floor(self.end))
                .unwrap_or(DateTime::<Utc>::MAX_UTC)
        } else {
            self.precision.floor(self.end)
        };
        (eff_start, eff_end)
    }

    /// Does the period contain the instant `at`?
    ///
    /// The instant is rounded down to the period's precision first, so
    /// at day precision any time on an included day is contained.
    /// Effectively empty periods contain nothing.
    pub fn contains(&self, at: DateTime<Utc>) -> bool {
        if !self.is_valid() {
            return false;
        }
        let (s, e) = self.effective();
        let at = self.precision.floor(at);
        at >= s && at < e
    }

    /// Does this period fully contain `other`?
    ///
    /// An effectively empty `other` is contained when its instant lies
    /// strictly inside this period, or when both periods are the same
    /// empty instant.
    pub fn contains_period(&self, other: &Period) -> bool {
        if !self.is_valid() || !other.is_valid() {
            return false;
        }
        let (s1, e1) = self.effective();
        let (s2, e2) = other.effective();
        if s2 >= e2 {
            // `other` covers no instant: it is contained when its
            // instant lies inside this period.
            return (s2 >= s1 && s2 < e1) || (s1 >= e1 && s2 == s1);
        }
        s1 <= s2 && e2 <= e1
    }

    /// Do the two periods share any instant? Back-to-back periods
    /// (one ending exactly when the other starts) do not overlap.
    /// Effectively empty periods overlap nothing.
    pub fn overlaps(&self, other: &Period) -> bool {
        if !self.is_valid() || !other.is_valid() {
            return false;
        }
        let (s1, e1) = self.effective();
        let (s2, e2) = other.effective();
        if s1 >= e1 || s2 >= e2 {
            return false;
        }
        s1 < e2 && s2 < e1
    }

    /// Does this period overlap any of `others`?
    pub fn overlaps_with_any(&self, others: &[Period]) -> bool {
        others.iter().any(|o| self.overlaps(o))
    }

    /// Do the two periods touch without overlapping (one ends exactly
    /// where the other starts)? Effectively empty periods touch nothing.
    pub fn touches(&self, other: &Period) -> bool {
        self.touches_or_overlaps(other) && !self.overlaps(other)
    }

    /// Do the two periods touch or overlap (no gap between them)?
    /// Effectively empty periods touch and overlap nothing.
    pub fn touches_or_overlaps(&self, other: &Period) -> bool {
        if !self.is_valid() || !other.is_valid() {
            return false;
        }
        let (s1, e1) = self.effective();
        let (s2, e2) = other.effective();
        if s1 >= e1 || s2 >= e2 {
            return false;
        }
        s1 <= e2 && s2 <= e1
    }

    /// Do the two periods cover exactly the same instants at the same
    /// precision? This is semantic equality: two periods with different
    /// boundary styles but the same effective interval are equal.
    /// (Derived `PartialEq` compares the raw stored fields instead.)
    pub fn equals(&self, other: &Period) -> bool {
        if !self.is_valid() || !other.is_valid() {
            return false;
        }
        self.precision == other.precision && self.effective() == other.effective()
    }

    /// Does the period start before `date`? The date is rounded down to
    /// the period's precision and compared with the included start.
    pub fn starts_before(&self, date: DateTime<Utc>) -> bool {
        if !self.is_valid() {
            return false;
        }
        self.included_start() < self.precision.floor(date)
    }

    /// Does the period start before or at `date`?
    pub fn starts_before_or_at(&self, date: DateTime<Utc>) -> bool {
        if !self.is_valid() {
            return false;
        }
        self.included_start() <= self.precision.floor(date)
    }

    /// Does the period start after `date`?
    pub fn starts_after(&self, date: DateTime<Utc>) -> bool {
        if !self.is_valid() {
            return false;
        }
        self.included_start() > self.precision.floor(date)
    }

    /// Does the period start after or at `date`?
    pub fn starts_after_or_at(&self, date: DateTime<Utc>) -> bool {
        if !self.is_valid() {
            return false;
        }
        self.included_start() >= self.precision.floor(date)
    }

    /// Does the period start at `date` (at its precision)?
    pub fn starts_at(&self, date: DateTime<Utc>) -> bool {
        if !self.is_valid() {
            return false;
        }
        self.included_start() == self.precision.floor(date)
    }

    /// Does the period end before `date`? Compares the last included
    /// instant with the date rounded down to the period's precision.
    pub fn ends_before(&self, date: DateTime<Utc>) -> bool {
        if !self.is_valid() {
            return false;
        }
        self.included_end() < self.precision.floor(date)
    }

    /// Does the period end before or at `date`?
    pub fn ends_before_or_at(&self, date: DateTime<Utc>) -> bool {
        if !self.is_valid() {
            return false;
        }
        self.included_end() <= self.precision.floor(date)
    }

    /// Does the period end after `date`?
    pub fn ends_after(&self, date: DateTime<Utc>) -> bool {
        if !self.is_valid() {
            return false;
        }
        self.included_end() > self.precision.floor(date)
    }

    /// Does the period end after or at `date`?
    pub fn ends_after_or_at(&self, date: DateTime<Utc>) -> bool {
        if !self.is_valid() {
            return false;
        }
        self.included_end() >= self.precision.floor(date)
    }

    /// Does the period end at `date` (at its precision)?
    pub fn ends_at(&self, date: DateTime<Utc>) -> bool {
        if !self.is_valid() {
            return false;
        }
        self.included_end() == self.precision.floor(date)
    }

    /// The intersection of the two periods, or `None` if they do not
    /// overlap. The result keeps this period's precision and boundaries
    /// when they can represent the intersection.
    pub fn intersect(&self, other: &Period) -> Option<Period> {
        if !self.overlaps(other) {
            return None;
        }
        let (s1, e1) = self.effective();
        let (s2, e2) = other.effective();
        from_effective(s1.max(s2), e1.min(e2), self.precision, self.boundaries)
    }

    /// The intersection of this period with every period in `others`,
    /// or `None` when there is no instant common to all of them.
    /// With no `others` the result is a copy of this period (or `None`
    /// when this period is invalid).
    pub fn overlap(&self, others: &[Period]) -> Option<Period> {
        if !self.is_valid() {
            return None;
        }
        let mut acc = *self;
        for other in others {
            acc = acc.intersect(other)?;
        }
        Some(acc)
    }

    /// The pairwise intersections with each period in `others`,
    /// skipping pairs that do not overlap.
    pub fn overlap_any(&self, others: &[Period]) -> PeriodCollection {
        PeriodCollection::from_periods(others.iter().filter_map(|o| self.intersect(o)).collect())
    }

    /// The smallest period covering both, or `None` if there is a gap
    /// between them. The result keeps this period's precision and
    /// boundaries when they can represent the union.
    pub fn union(&self, other: &Period) -> Option<Period> {
        if !self.touches_or_overlaps(other) {
            return None;
        }
        let (s1, e1) = self.effective();
        let (s2, e2) = other.effective();
        from_effective(s1.min(s2), e1.max(e2), self.precision, self.boundaries)
    }

    /// The gap between the two periods, or `None` if they overlap or
    /// touch. The gap runs from the end of the earlier period to the
    /// start of the later one.
    pub fn gap(&self, other: &Period) -> Option<Period> {
        if !self.is_valid() || !other.is_valid() || self.touches_or_overlaps(other) {
            return None;
        }
        let (s1, e1) = self.effective();
        let (s2, e2) = other.effective();
        if e1 <= s2 {
            from_effective(e1, s2, self.precision, self.boundaries)
        } else {
            from_effective(e2, s1, self.precision, self.boundaries)
        }
    }

    /// The parts of this period that are not covered by any period in
    /// `others`, in ascending order. Invalid periods and periods that
    /// cover nothing are ignored. Subtracting everything leaves an
    /// empty collection.
    pub fn subtract(&self, others: &[Period]) -> PeriodCollection {
        if !self.is_valid() {
            return PeriodCollection::new();
        }
        let (start, end) = self.effective();
        if start >= end {
            return PeriodCollection::new();
        }
        let mut pieces = vec![(start, end)];
        for other in others {
            if !other.is_valid() {
                continue;
            }
            let (os, oe) = other.effective();
            if os >= oe {
                continue;
            }
            let mut next: Vec<(DateTime<Utc>, DateTime<Utc>)> = Vec::new();
            for (ps, pe) in pieces {
                if oe <= ps || os >= pe {
                    next.push((ps, pe));
                    continue;
                }
                if os > ps {
                    next.push((ps, os));
                }
                if oe < pe {
                    next.push((oe, pe));
                }
            }
            pieces = next;
            if pieces.is_empty() {
                break;
            }
        }
        PeriodCollection::from_effective_pieces(pieces, self.precision, self.boundaries)
    }

    /// The parts covered by exactly one of the two periods, in
    /// ascending order: this period minus `other`, plus `other` minus
    /// this period.
    pub fn diff_symmetric(&self, other: &Period) -> PeriodCollection {
        let mut all = self.subtract(std::slice::from_ref(other)).into_inner();
        all.extend(other.subtract(std::slice::from_ref(self)).into_inner());
        all.sort_by_key(|p| (p.effective_start(), p.effective_end()));
        PeriodCollection::from_periods(all)
    }

    /// A new period with the same effective length that happens right
    /// after this one: it starts at this period's effective end and
    /// lasts as long as this period's effective interval.
    ///
    /// Returns an error when the renewed period would overflow the
    /// timeline. Renewing an effectively empty period returns a copy
    /// of it: zero length has no "after".
    pub fn renew(&self) -> Result<Period, PeriodError> {
        if !self.is_valid() {
            return Err(PeriodError::EndBeforeStart {
                start: self.start,
                end: self.end,
            });
        }
        let (s, e) = self.effective();
        if s >= e {
            return Ok(*self);
        }
        let len = e - s;
        let new_end = e
            .checked_add_signed(len)
            .ok_or(PeriodError::EndBeforeStart { start: e, end: e })?;
        from_effective(e, new_end, self.precision, self.boundaries)
            .ok_or(PeriodError::EndBeforeStart { start: e, end: e })
    }

    /// A new period with the same start but a different end.
    pub fn with_end(&self, end: DateTime<Utc>) -> Result<Period, PeriodError> {
        let mut p = Period::new(self.start, end)?;
        p.precision = self.precision;
        p.boundaries = self.boundaries;
        Ok(p)
    }

    /// A new period with the same end but a different start.
    pub fn with_start(&self, start: DateTime<Utc>) -> Result<Period, PeriodError> {
        let mut p = Period::new(start, self.end)?;
        p.precision = self.precision;
        p.boundaries = self.boundaries;
        Ok(p)
    }

    /// Iterate over every instant in the period at its precision,
    /// starting at the included start.
    ///
    /// A day-precision period from 2026-01-01 to 2026-01-31 with both
    /// endpoints included yields 31 dates. The iterator stops
    /// (instead of overflowing) at the end of the timeline. Iterating
    /// a long period at a fine precision yields many items; prefer
    /// [`Period::length`] when you only need the count.
    pub fn iter(&self) -> PeriodIter {
        let (start, end) = if self.is_valid() {
            self.effective()
        } else {
            (self.start, self.start)
        };
        PeriodIter {
            current: start,
            end,
            precision: self.precision,
        }
    }
}

/// Iterator over the instants of a period at its precision.
///
/// See [`Period::iter`].
#[derive(Debug, Clone)]
pub struct PeriodIter {
    current: DateTime<Utc>,
    end: DateTime<Utc>,
    precision: Precision,
}

impl Iterator for PeriodIter {
    type Item = DateTime<Utc>;

    fn next(&mut self) -> Option<DateTime<Utc>> {
        if self.current >= self.end {
            return None;
        }
        let cur = self.current;
        match self.precision.add_one(cur) {
            Some(next) => self.current = next,
            // Overflow: yield this last instant, then stop.
            None => self.current = self.end,
        }
        Some(cur)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.precision.units_between(self.current, self.end);
        if remaining < 0 {
            (0, Some(0))
        } else if remaining as u64 > usize::MAX as u64 {
            (usize::MAX, None)
        } else {
            (remaining as usize, Some(remaining as usize))
        }
    }
}

impl IntoIterator for &Period {
    type Item = DateTime<Utc>;
    type IntoIter = PeriodIter;

    fn into_iter(self) -> PeriodIter {
        self.iter()
    }
}

impl fmt::Display for Period {
    /// Writes `START..END` in RFC 3339, which [`Period::parse`] reads back.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start.to_rfc3339(), self.end.to_rfc3339())
    }
}

impl FromStr for Period {
    type Err = PeriodError;

    fn from_str(s: &str) -> Result<Self, PeriodError> {
        Period::parse(s)
    }
}

/// Parse one instant: RFC 3339, or a bare `YYYY-MM-DD` date at midnight UTC.
fn parse_instant(s: &str) -> Option<DateTime<Utc>> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(date) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return date.and_hms_opt(0, 0, 0).map(|d| d.and_utc());
    }
    None
}

/// Add whole calendar months to `dt` (clamping month ends, as chrono
/// does), or `None` on overflow. `months` must be non-negative.
fn add_calendar_months(dt: DateTime<Utc>, months: i64) -> Option<DateTime<Utc>> {
    if months < 0 || months > u32::MAX as i64 {
        return None;
    }
    dt.checked_add_months(Months::new(months as u32))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use chrono::TimeZone;

    pub(crate) fn dt(y: i32, m: u32, d: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, 0, 0, 0).unwrap()
    }

    fn jan() -> Period {
        Period::new(dt(2026, 1, 1), dt(2026, 2, 1)).unwrap()
    }

    fn mid_jan() -> Period {
        Period::new(dt(2026, 1, 15), dt(2026, 1, 20)).unwrap()
    }

    fn feb() -> Period {
        Period::new(dt(2026, 2, 1), dt(2026, 3, 1)).unwrap()
    }

    #[test]
    fn contains_is_half_open() {
        let p = jan();
        assert!(p.contains(dt(2026, 1, 1)));
        assert!(p.contains(dt(2026, 1, 31)));
        assert!(!p.contains(dt(2026, 2, 1)));
        assert!(!p.contains(dt(2025, 12, 31)));
    }

    #[test]
    fn overlap_and_containment() {
        assert!(jan().overlaps(&mid_jan()));
        assert!(jan().contains_period(&mid_jan()));
        assert!(!mid_jan().contains_period(&jan()));
    }

    #[test]
    fn back_to_back_periods_do_not_overlap() {
        assert!(!jan().overlaps(&feb()));
        assert!(jan().touches_or_overlaps(&feb()));
        assert!(jan().touches(&feb()));
        assert!(!jan().touches(&mid_jan()));
        assert!(jan().intersect(&feb()).is_none());
    }

    #[test]
    fn intersect_and_union() {
        let inter = jan().intersect(&mid_jan()).unwrap();
        assert_eq!(inter, mid_jan());
        let union = jan().union(&feb()).unwrap();
        assert_eq!(union.start(), dt(2026, 1, 1));
        assert_eq!(union.end(), dt(2026, 3, 1));
    }

    #[test]
    fn gap_between_disjoint_periods() {
        let march = Period::new(dt(2026, 3, 1), dt(2026, 4, 1)).unwrap();
        let gap = jan().gap(&march).unwrap();
        assert_eq!(gap.start(), dt(2026, 2, 1));
        assert_eq!(gap.end(), dt(2026, 3, 1));
        assert!(jan().union(&march).is_none());
        assert!(jan().gap(&feb()).is_none());
    }

    #[test]
    fn end_before_start_is_an_error() {
        assert!(matches!(
            Period::new(dt(2026, 2, 1), dt(2026, 1, 1)),
            Err(PeriodError::EndBeforeStart { .. })
        ));
    }

    #[test]
    fn empty_period_is_allowed_and_contains_nothing() {
        let p = Period::new(dt(2026, 1, 1), dt(2026, 1, 1)).unwrap();
        assert!(p.is_empty());
        assert!(p.is_effectively_empty());
        assert!(!p.contains(dt(2026, 1, 1)));
        assert_eq!(p.duration(), Duration::zero());
        assert_eq!(p.length(), 0);
    }

    #[test]
    fn duration_and_starting_at() {
        let p = Period::starting_at(dt(2026, 1, 1), Duration::days(10)).unwrap();
        assert_eq!(p.duration(), Duration::days(10));
        assert_eq!(p.end(), dt(2026, 1, 11));
    }

    #[test]
    fn ending_at_mirrors_starting_at() {
        let p = Period::ending_at(dt(2026, 1, 11), Duration::days(10)).unwrap();
        assert_eq!(p.start(), dt(2026, 1, 1));
        assert_eq!(p.end(), dt(2026, 1, 11));
        assert!(Period::ending_at(dt(2026, 1, 1), Duration::days(-1)).is_err());
    }

    #[test]
    fn starting_at_rejects_negative_duration() {
        let err = Period::starting_at(dt(2026, 1, 10), Duration::days(-3)).unwrap_err();
        assert!(matches!(err, PeriodError::EndBeforeStart { .. }));
    }

    #[test]
    fn invalid_unchecked_is_marked_and_conservative() {
        let inverted = Period::new_unchecked(dt(2026, 3, 1), dt(2026, 2, 1));
        assert!(!inverted.is_valid());
        assert!(!inverted.contains(dt(2026, 2, 15)));
        assert!(!jan().overlaps(&inverted));
        assert!(!jan().contains_period(&inverted));
        assert!(jan().intersect(&inverted).is_none());
        assert!(inverted.intersect(&jan()).is_none());
        assert!(inverted.subtract(&[jan()]).is_empty());
        assert!(inverted.renew().is_err());
        assert_eq!(inverted.length(), 0);
        assert_eq!(inverted.iter().count(), 0);
    }

    #[test]
    fn wide_invalid_unchecked_does_not_overlap_or_intersect_spoof() {
        // Inverted span that would overlap valid jan under broken comparisons.
        let spoof = Period::new_unchecked(dt(2026, 4, 1), dt(2026, 1, 1));
        assert!(!spoof.is_valid());
        assert!(!jan().overlaps(&spoof));
        assert!(jan().intersect(&spoof).is_none());
        assert!(spoof.union(&jan()).is_none());
    }

    #[test]
    fn starting_at_rejects_duration_overflow() {
        let err = Period::starting_at(dt(2026, 1, 1), Duration::MAX).unwrap_err();
        assert!(matches!(err, PeriodError::EndBeforeStart { .. }));
    }

    #[test]
    fn empty_period_is_not_open_access() {
        let empty = Period::new(dt(2026, 1, 15), dt(2026, 1, 15)).unwrap();
        assert!(empty.is_empty());
        assert!(!empty.contains(dt(2026, 1, 15)));
        assert!(!empty.overlaps(&mid_jan()));
        assert!(!empty.touches(&mid_jan()));
        assert!(jan().contains_period(&empty));
        assert!(!empty.contains_period(&jan()));
    }

    #[test]
    fn day_precision_inclusive_boundaries_match_upstream() {
        // Spatie: Period::make('2021-01-01', '2021-01-31') has length 31.
        let p = Period::from_date_strs("2026-01-01", "2026-01-31").unwrap();
        assert_eq!(p.precision(), Precision::Day);
        assert_eq!(p.length(), 31);
        assert_eq!(p.iter().count(), 31);
        assert!(p.contains(dt(2026, 1, 31)));
        // The same dates with the end excluded are 30 days and do not
        // overlap the next month.
        let q = Period::make(
            dt(2026, 1, 1),
            dt(2026, 2, 1),
            Precision::Day,
            Boundaries::ExcludeEnd,
        )
        .unwrap();
        assert_eq!(q.length(), 31);
        let next = Period::make(
            dt(2026, 2, 1),
            dt(2026, 2, 28),
            Precision::Day,
            Boundaries::ExcludeNone,
        )
        .unwrap();
        assert!(!q.overlaps(&next));
        assert!(q.touches(&next));
    }

    #[test]
    fn inclusive_boundaries_overlap_back_to_back() {
        // Spatie default: back-to-back periods WITH included boundaries
        // overlap on the shared day.
        let a = Period::from_date_strs("2026-01-01", "2026-02-01").unwrap();
        let b = Period::from_date_strs("2026-02-01", "2026-02-28").unwrap();
        assert!(a.overlaps(&b));
        assert_eq!(a.length(), 32);
        assert_eq!(b.length(), 28);
    }

    #[test]
    fn excluded_start_moves_inward_one_unit() {
        let p = Period::make(
            dt(2026, 1, 1),
            dt(2026, 1, 31),
            Precision::Day,
            Boundaries::ExcludeStart,
        )
        .unwrap();
        assert_eq!(p.length(), 30);
        assert!(!p.contains(dt(2026, 1, 1)));
        assert!(p.contains(dt(2026, 1, 2)));
        assert_eq!(p.included_start(), dt(2026, 1, 2));
        assert_eq!(p.included_end(), dt(2026, 1, 31));
    }

    #[test]
    fn exclude_all_single_day_is_effectively_empty() {
        let p = Period::make(
            dt(2026, 1, 1),
            dt(2026, 1, 1),
            Precision::Day,
            Boundaries::ExcludeAll,
        )
        .unwrap();
        assert!(p.is_valid());
        assert!(p.is_effectively_empty());
        assert_eq!(p.length(), 0);
        assert_eq!(p.iter().count(), 0);
        assert!(!p.contains(dt(2026, 1, 1)));
        assert!(!p.overlaps(&jan()));
    }

    #[test]
    fn make_rounds_endpoints_down_to_precision() {
        let start = Utc.with_ymd_and_hms(2026, 1, 1, 10, 30, 45).unwrap();
        let end = Utc.with_ymd_and_hms(2026, 1, 3, 15, 0, 0).unwrap();
        let p = Period::make(start, end, Precision::Day, Boundaries::ExcludeEnd).unwrap();
        assert_eq!(p.start(), dt(2026, 1, 1));
        assert_eq!(p.end(), dt(2026, 1, 3));
        assert_eq!(p.length(), 2);
    }

    #[test]
    fn length_counts_units_at_each_precision() {
        let p = Period::make(
            dt(2026, 1, 1),
            dt(2026, 4, 1),
            Precision::Month,
            Boundaries::ExcludeEnd,
        )
        .unwrap();
        assert_eq!(p.length(), 3);
        let y = Period::make(
            dt(2026, 1, 1),
            dt(2029, 1, 1),
            Precision::Year,
            Boundaries::ExcludeEnd,
        )
        .unwrap();
        assert_eq!(y.length(), 3);
        let h = Period::make(
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 1, 1, 5, 30, 0).unwrap(),
            Precision::Hour,
            Boundaries::ExcludeEnd,
        )
        .unwrap();
        assert_eq!(h.length(), 5);
    }

    #[test]
    fn duration_parts_decomposes_calendar_units() {
        // Effective interval [31 Jan, 30 Mar): one whole month (31 Jan
        // to 28 Feb, chrono clamps) plus 30 days.
        let p = Period::from_date_strs("2026-01-31", "2026-03-29").unwrap();
        let parts = p.duration_parts();
        assert_eq!(parts.months, 1);
        assert_eq!(parts.days, 30);
        assert_eq!(parts.years, 0);
        assert_eq!(format!("{parts}"), "1mo 30d");
        let q = Period::make(
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2027, 3, 2, 4, 5, 6).unwrap(),
            Precision::Second,
            Boundaries::ExcludeEnd,
        )
        .unwrap();
        let qp = q.duration_parts();
        assert_eq!(
            (qp.years, qp.months, qp.days, qp.hours, qp.minutes, qp.seconds),
            (1, 2, 1, 4, 5, 6)
        );
    }

    #[test]
    fn starts_and_ends_comparisons_use_included_endpoints() {
        // Day precision with both endpoints included: the included
        // start is 1 Jan and the included end is 31 Jan.
        let p = Period::from_date_strs("2026-01-01", "2026-01-31").unwrap();
        assert!(p.starts_before(dt(2026, 1, 2)));
        assert!(p.starts_before_or_at(dt(2026, 1, 1)));
        assert!(p.starts_at(dt(2026, 1, 1)));
        assert!(p.starts_after(dt(2025, 12, 31)));
        assert!(p.starts_after_or_at(dt(2026, 1, 1)));
        assert!(p.ends_before(dt(2026, 2, 1)));
        assert!(p.ends_before_or_at(dt(2026, 1, 31)));
        assert!(p.ends_at(dt(2026, 1, 31)));
        assert!(p.ends_after(dt(2026, 1, 30)));
        assert!(p.ends_after_or_at(dt(2026, 1, 31)));
        assert!(!p.ends_at(dt(2026, 2, 1)));
        // At second precision the included end is a single second
        // (31 Jan 23:59:59), so it is not "at" 31 Jan 00:00:00.
        assert!(!jan().ends_at(dt(2026, 1, 31)));
        assert!(jan().ends_before(dt(2026, 2, 1)));
    }

    #[test]
    fn equals_is_semantic_not_structural() {
        // Half-open [Jan 1, Feb 1) and inclusive (Dec 31, Jan 31] cover
        // the same days at day precision.
        let a = Period::make(
            dt(2026, 1, 1),
            dt(2026, 2, 1),
            Precision::Day,
            Boundaries::ExcludeEnd,
        )
        .unwrap();
        let b = Period::make(
            dt(2025, 12, 31),
            dt(2026, 1, 31),
            Precision::Day,
            Boundaries::ExcludeStart,
        )
        .unwrap();
        assert!(a.equals(&b));
        assert_ne!(a, b);
        let c = a.with_precision(Precision::Hour);
        assert!(!a.equals(&c));
    }

    #[test]
    fn overlap_folds_many_periods() {
        let a = jan();
        let b = Period::new(dt(2026, 1, 10), dt(2026, 3, 1)).unwrap();
        let c = Period::new(dt(2026, 1, 15), dt(2026, 1, 25)).unwrap();
        let folded = a.overlap(&[b, c]).unwrap();
        assert_eq!(folded, c);
        assert!(a.overlap(&[b, feb()]).is_none());
        assert_eq!(a.overlap(&[]).unwrap(), a);
        assert_eq!(a.overlap_any(&[b, feb()]).len(), 1);
        assert!(a.overlaps_with_any(&[feb(), b]));
        assert!(!a.overlaps_with_any(&[feb()]));
    }

    #[test]
    fn subtract_cuts_middle_and_edges() {
        // Jan minus Jan 10-20 leaves two pieces.
        let cut = Period::new(dt(2026, 1, 10), dt(2026, 1, 20)).unwrap();
        let rest = jan().subtract(&[cut]);
        assert_eq!(rest.len(), 2);
        assert_eq!(rest[0].start(), dt(2026, 1, 1));
        assert_eq!(rest[0].end(), dt(2026, 1, 10));
        assert_eq!(rest[1].start(), dt(2026, 1, 20));
        assert_eq!(rest[1].end(), dt(2026, 2, 1));
        // Subtracting everything leaves nothing.
        assert!(jan().subtract(&[jan()]).is_empty());
        // Subtracting a non-overlapping period changes nothing.
        assert_eq!(jan().subtract(&[feb()]).len(), 1);
        // Subtracting several pieces at once.
        let two = jan().subtract(&[
            Period::new(dt(2026, 1, 5), dt(2026, 1, 6)).unwrap(),
            Period::new(dt(2026, 1, 10), dt(2026, 1, 11)).unwrap(),
        ]);
        assert_eq!(two.len(), 3);
    }

    #[test]
    fn diff_symmetric_is_both_differences() {
        let a = Period::new(dt(2026, 1, 1), dt(2026, 1, 20)).unwrap();
        let b = Period::new(dt(2026, 1, 10), dt(2026, 1, 30)).unwrap();
        let diff = a.diff_symmetric(&b);
        assert_eq!(diff.len(), 2);
        assert_eq!(diff[0].start(), dt(2026, 1, 1));
        assert_eq!(diff[0].end(), dt(2026, 1, 10));
        assert_eq!(diff[1].start(), dt(2026, 1, 20));
        assert_eq!(diff[1].end(), dt(2026, 1, 30));
        // Disjoint periods: the symmetric difference is both periods.
        assert_eq!(jan().diff_symmetric(&feb()).len(), 2);
        // Identical periods: empty.
        assert!(jan().diff_symmetric(&jan()).is_empty());
    }

    #[test]
    fn renew_continues_right_after() {
        // January lasts 31 days, so the renewal runs 1 Feb to 4 Mar.
        let renewed = jan().renew().unwrap();
        assert_eq!(renewed.start(), dt(2026, 2, 1));
        assert_eq!(renewed.end(), dt(2026, 3, 4));
        assert_eq!(renewed.duration(), jan().duration());
        // Inclusive day-precision period renews to the next 31 days.
        let p = Period::from_date_strs("2026-01-01", "2026-01-31").unwrap();
        let r = p.renew().unwrap();
        assert_eq!(r.included_start(), dt(2026, 2, 1));
        assert_eq!(r.length(), 31);
        // Empty renews to itself.
        let empty = Period::new(dt(2026, 1, 1), dt(2026, 1, 1)).unwrap();
        assert_eq!(empty.renew().unwrap(), empty);
    }

    #[test]
    fn iteration_yields_every_step_at_precision() {
        let days: Vec<_> = Period::from_date_strs("2026-01-01", "2026-01-05")
            .unwrap()
            .iter()
            .collect();
        assert_eq!(days.len(), 5);
        assert_eq!(days[0], dt(2026, 1, 1));
        assert_eq!(days[4], dt(2026, 1, 5));
        let months: Vec<_> = Period::make(
            dt(2026, 1, 1),
            dt(2026, 4, 1),
            Precision::Month,
            Boundaries::ExcludeEnd,
        )
        .unwrap()
        .iter()
        .collect();
        assert_eq!(months.len(), 3);
        assert_eq!(months[2], dt(2026, 3, 1));
        let hours: Vec<_> = Period::make(
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 1, 1, 3, 0, 0).unwrap(),
            Precision::Hour,
            Boundaries::ExcludeEnd,
        )
        .unwrap()
        .iter()
        .collect();
        assert_eq!(hours.len(), 3);
        // for-loop form works through IntoIterator.
        let mut count = 0;
        for _ in &jan() {
            count += 1;
        }
        assert_eq!(count, 31 * 24 * 3600);
    }

    #[test]
    fn display_and_parse_round_trip() {
        let p = jan();
        let text = p.to_string();
        assert_eq!(text, "2026-01-01T00:00:00+00:00..2026-02-01T00:00:00+00:00");
        assert_eq!(Period::parse(&text).unwrap(), p);
        assert_eq!(
            "2026-01-01T00:00:00+00:00..2026-02-01T00:00:00+00:00"
                .parse::<Period>()
                .unwrap(),
            p
        );
        // Bare dates parse too.
        assert_eq!(Period::parse("2026-01-01..2026-02-01").unwrap(), p);
    }

    #[test]
    fn parse_rejects_garbage() {
        assert!(matches!(
            Period::parse("not a period"),
            Err(PeriodError::InvalidFormat { .. })
        ));
        assert!(matches!(
            Period::parse("2026-01-01"),
            Err(PeriodError::InvalidFormat { .. })
        ));
        assert!(matches!(
            Period::parse("2026-02-01..2026-01-01"),
            Err(PeriodError::EndBeforeStart { .. })
        ));
        assert!(matches!(
            Period::parse("2026-13-01..2026-02-01"),
            Err(PeriodError::InvalidFormat { .. })
        ));
    }

    #[test]
    fn ceiling_end_rounds_up() {
        let t = Utc.with_ymd_and_hms(2026, 1, 15, 10, 30, 45).unwrap();
        let p = Period::new(dt(2026, 1, 14), t).unwrap();
        assert_eq!(
            p.ceiling_end(Precision::Hour),
            Utc.with_ymd_and_hms(2026, 1, 15, 11, 0, 0).unwrap()
        );
        assert_eq!(p.ceiling_end(Precision::Day), dt(2026, 1, 16));
        assert_eq!(p.ceiling_end(Precision::Second), t);
        // An end already aligned to the precision is unchanged.
        let aligned = Period::new(dt(2026, 1, 14), dt(2026, 1, 16)).unwrap();
        assert_eq!(aligned.ceiling_end(Precision::Day), dt(2026, 1, 16));
    }

    #[test]
    fn with_precision_and_boundaries_keep_raw_endpoints() {
        // Day precision, end included: 1 Jan to 1 Feb covers 32 days.
        let p = jan()
            .with_precision(Precision::Day)
            .with_boundaries(Boundaries::ExcludeNone);
        assert_eq!(p.start(), dt(2026, 1, 1));
        assert_eq!(p.end(), dt(2026, 2, 1));
        assert!(p.is_end_included());
        assert_eq!(p.length(), 32);
        let q = jan().with_precision(Precision::Day);
        assert_eq!(q.length(), 31);
    }

    #[test]
    fn with_start_and_end_keep_style() {
        let p = Period::from_date_strs("2026-01-01", "2026-01-31").unwrap();
        let moved = p.with_start(dt(2026, 1, 5)).unwrap();
        assert_eq!(moved.precision(), Precision::Day);
        assert!(moved.is_end_included());
        assert_eq!(moved.length(), 27);
        assert!(p.with_end(dt(2025, 12, 31)).is_err());
    }

    #[test]
    fn sub_second_instants_compare_at_second_resolution() {
        let start =
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap() + Duration::nanoseconds(500_000_000);
        let p = Period::new(start, dt(2026, 1, 2)).unwrap();
        assert!(p.contains(dt(2026, 1, 1)));
        assert_eq!(p.effective_start(), dt(2026, 1, 1));
    }
}
