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

mod builder;
mod definition;
mod error;
mod schedule;
mod structured_data;
mod time;

pub use builder::OpeningHoursBuilder;
pub use error::OpeningHoursError;
pub use schedule::OpeningHours;
pub use time::{DateTimeRange, OpeningHoursForDay, SearchOptions, Time, TimeRange};

/// A filter deciding a date's hours: return `Some(day)` to override the
/// schedule for that date, or `None` when the filter does not apply.
/// Filters must be `Send + Sync` so a schedule can be shared between
/// threads (for example behind an `Arc` in a web handler).
pub type OpeningHoursFilter =
    Box<dyn Fn(chrono::NaiveDate) -> Option<OpeningHoursForDay> + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Weekday};
    use proptest::prelude::*;
    use serde_json::{json, Value};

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
