//! Integration tests for rupirate-opening-hours: the builder API,
//! exceptions, filters, week views, next/previous searches, diffs, the
//! JSON factory, structured data, and timezones.
//!
//! All dates are for 2026 unless a test says otherwise. 2026-12-07 is
//! a Monday; 2026-12-25 is a Friday.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Weekday};
use chrono_tz::Tz;
use rupirate_opening_hours::{
    OpeningHours, OpeningHoursError, OpeningHoursForDay, SearchOptions, Time, TimeRange,
};
use serde_json::json;

fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, m, d)
        .unwrap()
        .and_time(NaiveTime::from_hms_opt(h, min, 0).unwrap())
}

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn shop() -> OpeningHours {
    // A shop: weekdays 09:00-12:00 and 13:00-18:00, Saturday
    // 10:00-14:00, Sunday closed.
    OpeningHours::builder()
        .weekdays(
            &[
                Weekday::Mon,
                Weekday::Tue,
                Weekday::Wed,
                Weekday::Thu,
                Weekday::Fri,
            ],
            &["09:00-12:00", "13:00-18:00"],
        )
        .unwrap()
        .saturday("10:00-14:00")
        .unwrap()
        .build()
}

// ---------------------------------------------------------------- Time

#[test]
fn time_parsing_and_formatting() {
    assert_eq!(Time::parse("09:05").unwrap().to_string(), "09:05");
    assert_eq!(Time::parse("9:05").unwrap().to_string(), "09:05");
    assert_eq!(Time::parse(" 09:05 ").unwrap().to_string(), "09:05");
    assert_eq!(Time::parse("24:00").unwrap().format("%H:%M"), "24:00");
    assert_eq!(Time::parse("09:05").unwrap().format("%Hh%M"), "09h05");
    assert_eq!(Time::from_hms(9, 5).unwrap().total_minutes(), 545);
    assert!(Time::from_hms(24, 1).is_none());
    assert!(Time::from_minutes(1441).is_none());
    assert_eq!(
        Time::MIDNIGHT.to_naive_time().unwrap().to_string(),
        "00:00:00"
    );
}

#[test]
fn time_range_semantics() {
    let day = TimeRange::parse("09:00-17:00").unwrap();
    assert_eq!(day.duration_minutes(), 480);
    assert!(!day.overflows_next_day());
    assert!(!day.is_reversed());
    assert!(day.contains_time(Time::parse("09:00").unwrap()));
    assert!(!day.contains_time(Time::parse("17:00").unwrap()));
    assert!(!day.contains_night_time(Time::parse("01:00").unwrap()));

    let night = TimeRange::parse("22:00-02:00").unwrap();
    assert_eq!(night.duration_minutes(), 240);
    assert!(night.overflows_next_day());
    assert!(night.is_reversed());
    assert!(night.contains_time(Time::parse("23:00").unwrap()));
    assert!(!night.contains_time(Time::parse("01:00").unwrap()));
    assert!(night.contains_night_time(Time::parse("01:00").unwrap()));

    let full = TimeRange::from_midnight();
    assert_eq!(full.to_string(), "00:00-24:00");
    assert_eq!(full.duration_minutes(), 1440);

    // Overlap is symmetric and ignores touching ranges.
    assert!(TimeRange::parse("09:00-12:00")
        .unwrap()
        .overlaps(&TimeRange::parse("11:00-13:00").unwrap()));
    assert!(!TimeRange::parse("09:00-12:00")
        .unwrap()
        .overlaps(&TimeRange::parse("12:00-13:00").unwrap()));
    assert!(TimeRange::parse("10:00-11:00")
        .unwrap()
        .overlaps(&TimeRange::parse("09:00-12:00").unwrap()));
}

#[test]
fn day_level_queries() {
    let day = OpeningHoursForDay::from_strings(&["09:00-12:00", "13:00-17:00"]).unwrap();
    assert_eq!(day.len(), 2);
    assert!(!day.is_empty());
    assert_eq!(day[0].to_string(), "09:00-12:00");
    assert_eq!(day[1].to_string(), "13:00-17:00");
    assert!(day.is_open_at(Time::parse("10:00").unwrap()));
    assert!(!day.is_open_at(Time::parse("12:30").unwrap()));
    assert_eq!(
        day.next_open(Time::parse("10:00").unwrap()),
        Some(Time::parse("13:00").unwrap())
    );
    assert_eq!(
        day.next_close(Time::parse("10:00").unwrap()),
        Some(Time::parse("12:00").unwrap())
    );
    assert_eq!(
        day.previous_open(Time::parse("14:00").unwrap()),
        Some(Time::parse("13:00").unwrap())
    );
    assert_eq!(
        day.previous_close(Time::parse("14:00").unwrap()),
        Some(Time::parse("12:00").unwrap())
    );
    assert!(day.for_time(Time::parse("10:00").unwrap()).is_some());
    assert!(day.for_time(Time::parse("12:30").unwrap()).is_none());
    assert!(OpeningHoursForDay::new().is_empty());
    assert_eq!(OpeningHoursForDay::new().next_open(Time::MIDNIGHT), None);
}

// ------------------------------------------------------------- Builder

#[test]
fn builder_day_data_and_weekdays() {
    let h = OpeningHours::builder()
        .day_with_data(Weekday::Mon, &["09:00-12:00"], json!("Typical Monday"))
        .unwrap()
        .weekdays(&[Weekday::Tue, Weekday::Wed], &["09:00-17:00"])
        .unwrap()
        .build();
    assert_eq!(
        h.for_day(Weekday::Mon).data(),
        Some(&json!("Typical Monday"))
    );
    assert_eq!(
        h.ranges_for_day(Weekday::Tue),
        vec![TimeRange::parse("09:00-17:00").unwrap()]
    );
    assert!(h.for_day(Weekday::Sun).is_empty());
}

#[test]
fn builder_replaces_a_day() {
    let h = OpeningHours::builder()
        .monday("09:00-12:00")
        .unwrap()
        .monday("10:00-14:00")
        .unwrap()
        .build();
    assert_eq!(
        h.ranges_for_day(Weekday::Mon),
        vec![TimeRange::parse("10:00-14:00").unwrap()]
    );
}

// ----------------------------------------------------------- Exceptions

#[test]
fn exception_ranges_expand() {
    let h = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .exception_range(date(2026, 12, 24), date(2026, 12, 26), &[])
        .unwrap()
        .recurring_exception_range((12, 24), (12, 26), &[])
        .unwrap()
        .build();
    // Christmas Eve through Boxing Day 2026 are closed...
    assert!(!h.is_open_at(at(2026, 12, 24, 10, 0)));
    assert!(!h.is_open_at(at(2026, 12, 25, 10, 0)));
    // ...and every Christmas after that, via the recurring range.
    assert!(!h.is_open_at(at(2027, 12, 24, 10, 0)));
    assert!(!h.is_open_at(at(2027, 12, 26, 10, 0)));
    assert!(h.is_open_at(at(2027, 12, 27, 10, 0))); // 2027-12-27 is a Monday
    assert_eq!(h.exceptions().len(), 6);
    assert_eq!(h.exceptional_closing_dates().len(), 6);
}

#[test]
fn exception_precedence_order() {
    // Weekly Monday 09:00-17:00; recurring 12-07 10:00-11:00; full
    // 2026-12-07 closed; a filter reopens 08:00-09:00 that day.
    let h = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .recurring_exception(12, 7, &["10:00-11:00"])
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
    assert!(h.is_open_at(at(2026, 12, 7, 8, 30))); // filter wins
    assert!(!h.is_open_at(at(2026, 12, 7, 10, 30))); // full beats recurring
    assert!(h.is_open_at(at(2027, 12, 7, 10, 30))); // recurring applies
    assert!(!h.is_open_at(at(2027, 12, 7, 12, 0)));
}

#[test]
fn exception_validation() {
    assert!(matches!(
        OpeningHours::builder().recurring_exception(2, 30, &["09:00-12:00"]),
        Err(OpeningHoursError::InvalidDate(_))
    ));
    assert!(OpeningHours::builder()
        .recurring_exception(2, 29, &["09:00-12:00"])
        .is_ok());
    assert!(matches!(
        OpeningHours::builder().exception_range(date(2026, 12, 26), date(2026, 12, 24), &[]),
        Err(OpeningHoursError::InvalidDate(_))
    ));
    assert!(matches!(
        OpeningHours::builder().exception_range(date(2026, 1, 1), date(2027, 1, 3), &[]),
        Err(OpeningHoursError::InvalidDate(_))
    ));
    assert!(matches!(
        OpeningHours::builder().recurring_exception_range((12, 26), (12, 24), &[]),
        Err(OpeningHoursError::InvalidDate(_))
    ));
    // A duplicate exception errors.
    let err = OpeningHours::builder()
        .close_on(date(2026, 12, 25))
        .unwrap()
        .close_on(date(2026, 12, 25))
        .unwrap_err();
    assert!(matches!(err, OpeningHoursError::DuplicateDefinition(_)));
}

// -------------------------------------------------------------- Filters

#[test]
fn filter_closes_weekends_dynamically() {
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
            &["09:00-17:00"],
        )
        .unwrap()
        .filter(|d| {
            if d.weekday() == Weekday::Sat || d.weekday() == Weekday::Sun {
                Some(OpeningHoursForDay::new())
            } else {
                None
            }
        })
        .build();
    assert_eq!(h.filter_count(), 1);
    assert!(!h.is_open_at(at(2026, 12, 12, 10, 0))); // Saturday
    assert!(h.is_open_at(at(2026, 12, 11, 10, 0))); // Friday
    assert!(!h.is_always_open()); // filters present
    assert!(!h.is_always_closed());
}

// ---------------------------------------------------------- Week views

#[test]
fn week_views() {
    let h = shop();
    assert_eq!(h.for_week().len(), 7);
    assert_eq!(h.for_week()[0].0, Weekday::Mon);
    let combined = h.for_week_combined();
    assert_eq!(combined.len(), 3);
    assert_eq!(combined[0].0.len(), 5); // Mon-Fri
    assert_eq!(combined[1].0, vec![Weekday::Sat]);
    assert_eq!(combined[2].0, vec![Weekday::Sun]);
    let consecutive = h.for_week_consecutive_days();
    assert_eq!(consecutive.len(), 3);
    assert_eq!(h.regular_closing_days(), vec![Weekday::Sun]);
    assert_eq!(h.regular_closing_days_iso(), vec![7]);
    assert!(h.exceptions().is_empty());
    assert!(h.exceptional_closing_dates().is_empty());
}

#[test]
fn consecutive_grouping_does_not_wrap() {
    // Monday and Sunday share hours but are not adjacent, so they stay
    // in separate groups.
    let h = OpeningHours::builder()
        .monday("09:00-12:00")
        .unwrap()
        .sunday("09:00-12:00")
        .unwrap()
        .build();
    let combined = h.for_week_combined();
    assert_eq!(combined.len(), 2); // Mon+Sun together, then the closed days
    let consecutive = h.for_week_consecutive_days();
    assert_eq!(consecutive.len(), 3); // Mon | Tue-Sat closed | Sun
}

// ---------------------------------------------------- Next and previous

#[test]
fn next_open_skips_current_range_split_day() {
    let h = shop();
    // Monday 10:00 is inside 09:00-12:00: the next opening is 13:00.
    assert_eq!(
        h.next_open_at(at(2026, 12, 7, 10, 0)),
        Some(at(2026, 12, 7, 13, 0))
    );
    // Monday 12:30 is between ranges: the next opening is 13:00.
    assert_eq!(
        h.next_open_at(at(2026, 12, 7, 12, 30)),
        Some(at(2026, 12, 7, 13, 0))
    );
    // Sunday: the next opening is Monday 09:00.
    assert_eq!(
        h.next_open_at(at(2026, 12, 13, 10, 0)),
        Some(at(2026, 12, 14, 9, 0))
    );
}

#[test]
fn next_close_split_day() {
    let h = shop();
    assert_eq!(
        h.next_close_at(at(2026, 12, 7, 10, 0)),
        Some(at(2026, 12, 7, 12, 0))
    );
    assert_eq!(
        h.next_close_at(at(2026, 12, 7, 14, 0)),
        Some(at(2026, 12, 7, 18, 0))
    );
    // Saturday 15:00 is after Saturday's hours: next close is Monday's.
    assert_eq!(
        h.next_close_at(at(2026, 12, 12, 15, 0)),
        Some(at(2026, 12, 14, 12, 0))
    );
}

#[test]
fn previous_searches_with_overnight() {
    let h = OpeningHours::builder()
        .overflow(true)
        .day(Weekday::Fri, &["22:00-02:00"])
        .unwrap()
        .build();
    // Saturday 01:00 is inside Friday night's range.
    assert_eq!(
        h.previous_open_at(at(2026, 12, 12, 1, 0)),
        Some(at(2026, 12, 11, 22, 0))
    );
    // No close has happened yet that night: the last close was the
    // previous Friday night's, Saturday 02:00.
    assert_eq!(
        h.previous_close_at(at(2026, 12, 12, 1, 0)),
        Some(at(2026, 12, 5, 2, 0))
    );
    assert_eq!(
        h.previous_close_at(at(2026, 12, 12, 3, 0)),
        Some(at(2026, 12, 12, 2, 0))
    );
}

#[test]
fn search_options_on_previous() {
    let h = shop();
    // Cap below the previous opening: the cap comes back instead.
    let capped = h
        .previous_open_at_with(
            at(2026, 12, 7, 10, 0),
            SearchOptions {
                cap: Some(at(2026, 12, 7, 9, 30)),
                search_until: None,
            },
        )
        .unwrap();
    assert_eq!(capped, at(2026, 12, 7, 9, 30));
    // Search-until above the previous opening: no result.
    assert_eq!(
        h.previous_open_at_with(
            at(2026, 12, 7, 10, 0),
            SearchOptions {
                cap: None,
                search_until: Some(at(2026, 12, 7, 9, 30)),
            },
        ),
        None
    );
}

#[test]
fn day_limit_zero_finds_nothing() {
    let mut h = shop();
    h.set_day_limit(0);
    assert_eq!(h.next_open_at(at(2026, 12, 7, 7, 0)), None);
    assert_eq!(h.previous_open_at(at(2026, 12, 7, 10, 0)), None);
}

// ----------------------------------------------------------------- Diff

#[test]
fn diff_across_a_week() {
    let h = shop();
    // One full week starting Monday 00:00: 5 weekdays x 8h + Saturday 4h.
    assert_eq!(
        h.diff_in_open_hours(at(2026, 12, 7, 0, 0), at(2026, 12, 14, 0, 0)),
        44.0
    );
    assert_eq!(
        h.diff_in_open_minutes(at(2026, 12, 7, 0, 0), at(2026, 12, 14, 0, 0)),
        2640.0
    );
    assert_eq!(
        h.diff_in_closed_hours(at(2026, 12, 7, 0, 0), at(2026, 12, 14, 0, 0)),
        168.0 - 44.0
    );
    assert_eq!(
        h.diff_in_open_days(at(2026, 12, 7, 0, 0), at(2026, 12, 14, 0, 0)),
        44.0 / 24.0
    );
}

#[test]
fn diff_does_not_double_count_spills() {
    // Friday 22:00-02:00 plus Saturday 01:00-03:00 overlap 01:00-02:00.
    let h = OpeningHours::builder()
        .overflow(true)
        .day(Weekday::Fri, &["22:00-02:00"])
        .unwrap()
        .day(Weekday::Sat, &["01:00-03:00"])
        .unwrap()
        .build();
    // Friday 21:00 to Saturday 04:00: open 22:00-03:00 = 5 hours, not 6.
    assert_eq!(
        h.diff_in_open_hours(at(2026, 12, 11, 21, 0), at(2026, 12, 12, 4, 0)),
        5.0
    );
}

#[test]
fn diff_subsecond_precision() {
    let h = shop();
    let start = at(2026, 12, 7, 9, 0) + Duration::milliseconds(500);
    let end = at(2026, 12, 7, 10, 0);
    let seconds = h.diff_in_open_seconds(start, end);
    assert!((seconds - 3599.5).abs() < 1e-9, "got {seconds}");
}

// --------------------------------------------------------- JSON factory

#[test]
fn json_create_with_data_and_timezones() {
    let h = OpeningHours::create(json!({
        "monday": {
            "hours": ["09:00-12:00", "13:00-18:00"],
            "data": "Typical Monday"
        },
        "tuesday": [
            "09:00-12:00",
            {"hours": "19:00-21:00", "data": "Extra on Tuesday evening"}
        ],
        "timezone": {"input": "Europe/Brussels", "output": "UTC"},
    }))
    .unwrap();
    assert_eq!(
        h.for_day(Weekday::Mon).data(),
        Some(&json!("Typical Monday"))
    );
    assert_eq!(
        h.for_day(Weekday::Tue)[1].data(),
        Some(&json!("Extra on Tuesday evening"))
    );
    assert_eq!(h.timezone(), Some(Tz::Europe__Brussels));
    assert_eq!(h.output_timezone(), Some(Tz::UTC));
    // Round-trip keeps the data.
    let back = OpeningHours::create(h.to_definition()).unwrap();
    assert_eq!(back.to_definition(), h.to_definition());
}

#[test]
fn json_day_ranges_and_dash_separator() {
    let h = OpeningHours::create(json!({
        "monday - wednesday": ["09:00-17:00"],
        "saturday to sunday": ["10:00-14:00"],
    }))
    .unwrap();
    for day in [Weekday::Mon, Weekday::Tue, Weekday::Wed] {
        assert_eq!(h.ranges_for_day(day).len(), 1);
    }
    assert_eq!(h.ranges_for_day(Weekday::Thu).len(), 0);
    assert_eq!(h.ranges_for_day(Weekday::Sat).len(), 1);
    assert_eq!(h.ranges_for_day(Weekday::Sun).len(), 1);
}

#[test]
fn json_exception_ranges() {
    let h = OpeningHours::create(json!({
        "monday": ["09:00-17:00"],
        "exceptions": {
            "12-24 to 12-26": {"hours": [], "data": "Holidays"},
            "2024-06-25 to 2024-07-01": {"hours": [], "data": "Closed for works"},
            "11-30-12-01": []
        }
    }))
    .unwrap();
    assert!(!h.is_open_at(at(2026, 12, 24, 10, 0)));
    assert!(!h.is_open_at(at(2024, 6, 28, 10, 0)));
    assert!(h.is_open_at(at(2024, 6, 24, 10, 0)));
    assert!(!h.is_open_at(at(2026, 11, 30, 10, 0)));
    assert!(!h.is_open_at(at(2026, 12, 1, 10, 0)));
    assert_eq!(h.exceptions().len(), 3 + 7 + 2);
    // The Christmas range carries its data.
    let christmas = h
        .exceptions()
        .into_iter()
        .find(|(k, _)| k == "12-24")
        .unwrap();
    assert_eq!(christmas.1.data(), Some(&json!("Holidays")));
}

#[test]
fn merge_overlapping_ranges_function() {
    let merged = OpeningHours::merge_overlapping_ranges(
        json!({"monday": ["08:00-11:00", "10:00-12:00"]}),
        true,
    )
    .unwrap();
    assert_eq!(merged["monday"], json!(["08:00-12:00"]));
    // With ignore_data false, ranges with different metadata stay
    // overlapping and creating errors.
    assert!(matches!(
        OpeningHours::create_and_merge_overlapping_ranges(
            json!({"monday": [
                "08:00-11:00",
                {"hours": "10:00-12:00", "data": "different"}
            ]}),
            false
        ),
        Err(OpeningHoursError::OverlappingRanges(_))
    ));
    // With ignore_data true they merge and keep the first range's data.
    let merged = OpeningHours::create_and_merge_overlapping_ranges(
        json!({"monday": [
            {"hours": "08:00-11:00", "data": "first"},
            {"hours": "10:00-12:00", "data": "different"}
        ]}),
        true,
    )
    .unwrap();
    assert_eq!(merged.ranges_for_day(Weekday::Mon).len(), 1);
    assert_eq!(
        merged.ranges_for_day(Weekday::Mon)[0].data(),
        Some(&json!("first"))
    );
}

// ------------------------------------------------------- Structured data

#[test]
fn structured_data_with_validity_and_weekdays() {
    // A spec with dayOfWeek inside a validity window applies only on
    // matching weekdays inside the window.
    let h = OpeningHours::create_from_structured_data(json!([
        {
            "@type": "OpeningHoursSpecification",
            "dayOfWeek": ["Monday"],
            "opens": "08:00",
            "closes": "12:00",
            "validFrom": "2026-12-07",
            "validThrough": "2026-12-21"
        }
    ]))
    .unwrap();
    assert!(h.is_open_at(at(2026, 12, 7, 10, 0))); // Monday in window
    assert!(h.is_open_at(at(2026, 12, 14, 10, 0))); // next Monday in window
    assert!(!h.is_open_at(at(2026, 12, 28, 10, 0))); // Monday past window
    assert!(!h.is_open_at(at(2026, 12, 8, 10, 0))); // Tuesday in window
}

#[test]
fn structured_data_str_and_export() {
    let h = OpeningHours::create_from_structured_data_str(
        r#"[{"dayOfWeek": "Saturday", "opens": "10:00", "closes": "14:00"}]"#,
    )
    .unwrap();
    assert!(h.is_open_at(at(2026, 12, 12, 11, 0)));
    let exported = h.as_structured_data();
    assert_eq!(exported.as_array().unwrap().len(), 1);
    assert_eq!(exported[0]["opens"], json!("10:00"));
    assert_eq!(exported[0]["closes"], json!("14:00"));
    assert_eq!(
        exported[0]["dayOfWeek"][0],
        json!("https://schema.org/Saturday")
    );
    assert!(OpeningHours::create_from_structured_data_str("not json").is_err());
}

// -------------------------------------------------------------- Timezones

#[test]
fn timezone_spring_forward_gap() {
    // 2026-03-08 is the US spring-forward day: 02:00-03:00 in New York
    // does not exist.
    let mut h = OpeningHours::builder()
        .sunday("02:30-04:00")
        .unwrap()
        .day_limit(14)
        .build();
    h.set_timezone(Some(Tz::America__New_York));
    let saturday = Tz::America__New_York
        .with_ymd_and_hms(2026, 3, 7, 12, 0, 0)
        .unwrap();
    // The 02:30 opening on March 8 falls in the gap and is skipped;
    // the next opening is Sunday March 15 at 02:30 (EDT).
    let next = h.next_open_at_tz(saturday).unwrap();
    assert_eq!(
        next,
        Tz::America__New_York
            .with_ymd_and_hms(2026, 3, 15, 2, 30, 0)
            .unwrap()
    );
}

#[test]
fn timezone_fall_back_ambiguous() {
    // 2026-11-01 is the US fall-back day: 01:00-02:00 happens twice.
    let mut h = OpeningHours::builder()
        .sunday("00:00-24:00")
        .unwrap()
        .build();
    h.set_timezone(Some(Tz::America__New_York));
    // Both occurrences of 01:30 are open. `with_ymd_and_hms` would
    // panic on the ambiguous time, so build both occurrences from the
    // local datetime directly.
    let naive = NaiveDate::from_ymd_opt(2026, 11, 1)
        .unwrap()
        .and_time(NaiveTime::from_hms_opt(1, 30, 0).unwrap());
    let first = Tz::America__New_York
        .from_local_datetime(&naive)
        .earliest()
        .unwrap();
    assert!(h.is_open_at_tz(first));
    let second = Tz::America__New_York
        .from_local_datetime(&naive)
        .latest()
        .unwrap();
    assert!(h.is_open_at_tz(second));
    assert_ne!(first, second);
}

#[test]
fn timezone_output_conversion() {
    let mut h = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .build();
    h.set_timezone(Some(Tz::America__New_York));
    h.set_output_timezone(Some(Tz::UTC));
    let sunday = Tz::America__New_York
        .with_ymd_and_hms(2026, 12, 6, 12, 0, 0)
        .unwrap();
    let next = h.next_open_at_tz(sunday).unwrap();
    // Monday 09:00 EST is 14:00 UTC.
    assert_eq!(next.timezone(), Tz::UTC);
    assert_eq!(
        next,
        Tz::UTC.with_ymd_and_hms(2026, 12, 7, 14, 0, 0).unwrap()
    );
}

#[test]
fn timezone_next_close_and_current_range() {
    let mut h = OpeningHours::builder()
        .overflow(true)
        .friday("22:00-02:00")
        .unwrap()
        .build();
    h.set_timezone(Some(Tz::Europe__Brussels));
    let friday_night = Tz::Europe__Brussels
        .with_ymd_and_hms(2026, 12, 11, 23, 30, 0)
        .unwrap();
    let close = h.next_close_at_tz(friday_night).unwrap();
    assert_eq!(
        close,
        Tz::Europe__Brussels
            .with_ymd_and_hms(2026, 12, 12, 2, 0, 0)
            .unwrap()
    );
    let (start, end) = h.current_open_range_tz(friday_night).unwrap();
    assert_eq!(
        start,
        Tz::Europe__Brussels
            .with_ymd_and_hms(2026, 12, 11, 22, 0, 0)
            .unwrap()
    );
    assert_eq!(end, close);
}

#[test]
fn timezone_previous_searches() {
    let mut h = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .build();
    h.set_timezone(Some(Tz::America__New_York));
    // Tuesday 2026-12-08 08:00 NY: the previous opening was Monday 09:00.
    let tuesday = Tz::America__New_York
        .with_ymd_and_hms(2026, 12, 8, 8, 0, 0)
        .unwrap();
    assert_eq!(
        h.previous_open_at_tz(tuesday).unwrap(),
        Tz::America__New_York
            .with_ymd_and_hms(2026, 12, 7, 9, 0, 0)
            .unwrap()
    );
    // Tuesday 2026-12-08 18:00 NY: the previous closing was Monday 17:00.
    let evening = Tz::America__New_York
        .with_ymd_and_hms(2026, 12, 8, 18, 0, 0)
        .unwrap();
    assert_eq!(
        h.previous_close_at_tz(evening).unwrap(),
        Tz::America__New_York
            .with_ymd_and_hms(2026, 12, 7, 17, 0, 0)
            .unwrap()
    );
    assert!(h.is_closed_at_tz(evening));
}

// --------------------------------------------------------------- Holidays

#[test]
#[cfg(feature = "holidays")]
fn holidays_feature_closes_christmas() {
    use rupirate_holidays::Holidays;
    let calendar = Holidays::for_country("US", 2026).unwrap();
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
        .close_on_holidays(calendar)
        .build();
    // Christmas Day 2026 is a US federal holiday: closed.
    assert!(!h.is_open_at(at(2026, 12, 25, 10, 0)));
    // The day before is an ordinary Friday: open.
    assert!(h.is_open_at(at(2026, 12, 24, 10, 0)));
    // New Year's Day 2027 is also a holiday (any year works).
    assert!(!h.is_open_at(at(2027, 1, 1, 10, 0)));
}
