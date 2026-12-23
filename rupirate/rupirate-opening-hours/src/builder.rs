use chrono::{Datelike, Duration, NaiveDate, Weekday};
use chrono_tz::Tz;
use serde_json::Value;

use crate::error::OpeningHoursError;
use crate::schedule::{weekday_name, ExceptionKey, OpeningHours};
use crate::time::{OpeningHoursForDay, TimeRange};

/// Builder for [`OpeningHours`].
///
/// Each `day` / weekday call replaces that weekday's ranges. Ranges on
/// one day must not overlap; set
/// [`merge_overlapping_ranges`](Self::merge_overlapping_ranges) to merge
/// them instead of erroring.
#[derive(Debug, Default)]
pub struct OpeningHoursBuilder {
    pub(crate) hours: OpeningHours,
    pub(crate) merge_overlapping: bool,
    pub(crate) ignore_data: bool,
    /// Weekdays already set through `set_day_checked` (JSON factory).
    pub(crate) days_set: [bool; 7],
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
    /// exception is present). Values above
    /// [`OpeningHours::MAX_DAY_LIMIT`] are clamped.
    pub fn day_limit(mut self, limit: usize) -> Self {
        self.hours.day_limit = Some(limit.min(OpeningHours::MAX_DAY_LIMIT));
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
        F: Fn(NaiveDate) -> Option<OpeningHoursForDay> + Send + Sync + 'static,
    {
        self.hours.filters.push(Box::new(filter));
        self
    }

    /// Close the business on every public holiday in `holidays`
    /// (any year: `Holidays::is_holiday` uses the date's own year).
    /// Requires the `holidays` feature.
    #[cfg(feature = "holidays")]
    pub fn close_on_holidays(mut self, holidays: rupirate_holidays::Holidays) -> Self {
        // Cache holiday dates per year: is_holiday regenerates a
        // year's table per call, and diff/next-open walks call the
        // filter once per day (millennia = millions of regenerations).
        let cache = std::sync::Mutex::new(std::collections::HashMap::<
            i32,
            std::collections::HashSet<NaiveDate>,
        >::new());
        self.hours.filters.push(Box::new(move |date| {
            let year = date.year();
            let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
            let dates = cache.entry(year).or_insert_with(|| {
                let start = NaiveDate::from_ymd_opt(year, 1, 1);
                let end = NaiveDate::from_ymd_opt(year, 12, 31);
                match (start, end) {
                    (Some(start), Some(end)) => holidays
                        .get_in_range(start, end)
                        .map(|list| list.into_iter().map(|h| h.date).collect())
                        .unwrap_or_default(),
                    _ => Default::default(),
                }
            });
            if dates.contains(&date) {
                Some(OpeningHoursForDay::new())
            } else {
                None
            }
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
    pub(crate) fn set_day_checked(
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
    pub(crate) fn set_exception(
        mut self,
        key: ExceptionKey,
        day: OpeningHoursForDay,
    ) -> Result<Self, OpeningHoursError> {
        if self.hours.exceptions.contains_key(&key) {
            return Err(OpeningHoursError::DuplicateDefinition(key.formatted()));
        }
        if self.hours.exceptions.len() >= crate::definition::MAX_EXCEPTIONS {
            return Err(OpeningHoursError::InvalidDefinition(
                "too many exceptions".to_string(),
            ));
        }
        self.hours.exceptions.insert(key, day);
        Ok(self)
    }
}
