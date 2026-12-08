//! Tests that mirror the code examples in README.md and
//! DOCUMENTATION.md, so the examples stay compilable and correct as
//! the API changes.

use chrono::{Datelike, NaiveDate, NaiveTime, TimeZone, Weekday};
use chrono_tz::Tz;
use rupirate_opening_hours::{
    OpeningHours, OpeningHoursError, OpeningHoursForDay, SearchOptions, Time, TimeRange,
};
use serde_json::json;

fn dt(y: i32, m: u32, d: u32, h: u32, min: u32) -> chrono::NaiveDateTime {
    NaiveDate::from_ymd_opt(y, m, d)
        .unwrap()
        .and_time(NaiveTime::from_hms_opt(h, min, 0).unwrap())
}

// ---------------------------------------------------------------- README

#[test]
fn readme_quick_start() {
    let hours = OpeningHours::builder()
        .monday("07:00-12:00")
        .unwrap()
        .tuesday("07:00-12:00")
        .unwrap()
        .saturday("08:00-14:00")
        .unwrap()
        .close_on(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap())
        .unwrap()
        .build();

    let monday_10am = NaiveDate::from_ymd_opt(2026, 12, 7)
        .unwrap()
        .and_time(NaiveTime::from_hms_opt(10, 0, 0).unwrap());
    assert!(hours.is_open_at(monday_10am));
    assert_eq!(
        hours.next_close_at(monday_10am),
        Some(
            NaiveDate::from_ymd_opt(2026, 12, 7)
                .unwrap()
                .and_time(NaiveTime::from_hms_opt(12, 0, 0).unwrap())
        )
    );
}

// ---------------------------------------------------------- Introduction

#[test]
fn doc_introduction_harbor_diner() {
    let hours = OpeningHours::builder()
        .weekdays(
            &[Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu],
            &["07:00-12:00", "13:00-21:00"],
        )
        .unwrap()
        .day(Weekday::Fri, &["07:00-12:00", "13:00-02:00"])
        .unwrap()
        .saturday("08:00-02:00")
        .unwrap()
        .sunday("08:00-18:00")
        .unwrap()
        .overflow(true)
        .build();
    assert!(hours.is_open_at(dt(2026, 12, 7, 10, 0))); // Monday
    assert!(!hours.is_open_at(dt(2026, 12, 7, 12, 30))); // lunch gap
    assert!(hours.is_open_at(dt(2026, 12, 11, 23, 0))); // Friday night
    assert!(hours.is_open_at(dt(2026, 12, 12, 1, 0))); // Saturday 01:00
}

// ------------------------------------------------------- Getting Started

#[test]
fn doc_getting_started() {
    let hours = OpeningHours::builder()
        .monday("09:00-12:00")
        .unwrap()
        .tuesday("09:00-17:00")
        .unwrap()
        .build();

    let monday_10am = NaiveDate::from_ymd_opt(2026, 12, 7)
        .unwrap()
        .and_time(NaiveTime::from_hms_opt(10, 0, 0).unwrap());
    assert!(hours.is_open_at(monday_10am));
}

// ------------------------------------------------- Building a schedule

#[test]
fn doc_weekday_methods() {
    let hours = OpeningHours::builder()
        .monday("09:00-12:00")
        .unwrap()
        .tuesday("09:00-17:00")
        .unwrap()
        .wednesday("09:00-17:00")
        .unwrap()
        .thursday("09:00-17:00")
        .unwrap()
        .friday("09:00-17:00")
        .unwrap()
        .saturday("10:00-14:00")
        .unwrap()
        .sunday("10:00-14:00")
        .unwrap()
        .build();
    assert!(hours.is_open_at(dt(2026, 12, 13, 11, 0))); // Sunday
}

#[test]
fn doc_split_days() {
    let hours = OpeningHours::builder()
        .day(Weekday::Mon, &["07:00-12:00", "13:00-21:00"])
        .unwrap()
        .build();
    assert!(hours.is_open_at(dt(2026, 12, 7, 14, 0)));
    assert!(!hours.is_open_at(dt(2026, 12, 7, 12, 30)));

    let hours = OpeningHours::builder()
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
        .build();
    assert!(hours.is_open_at(dt(2026, 12, 9, 10, 0))); // Wednesday
}

#[test]
fn doc_replacing_a_day() {
    let hours = OpeningHours::builder()
        .monday("09:00-12:00")
        .unwrap()
        .monday("10:00-14:00")
        .unwrap()
        .build();
    assert_eq!(hours.ranges_for_day(Weekday::Mon).len(), 1);
    assert!(!hours.is_open_at(dt(2026, 12, 7, 9, 30)));
    assert!(hours.is_open_at(dt(2026, 12, 7, 11, 0)));
}

// ---------------------------------------------------- Times and ranges

#[test]
fn doc_time_type() {
    let nine = Time::parse("09:00").unwrap();
    assert_eq!(nine.hours(), 9);
    assert_eq!(nine.minutes(), 0);
    assert_eq!(nine.to_string(), "09:00");
    assert_eq!(Time::END_OF_DAY.to_string(), "24:00");
}

#[test]
fn doc_time_range() {
    let range = TimeRange::parse("09:00-17:00").unwrap();
    assert_eq!(range.duration_minutes(), 480);
    assert!(!range.overflows_next_day());

    let night = TimeRange::parse("22:00-02:00").unwrap();
    assert!(night.overflows_next_day());
    assert_eq!(night.duration_minutes(), 240);
}

#[test]
fn doc_overlapping_ranges() {
    let err = OpeningHours::builder()
        .day(Weekday::Mon, &["09:00-12:00", "11:00-13:00"])
        .unwrap_err();
    assert!(matches!(err, OpeningHoursError::OverlappingRanges(_)));
}

// ---------------------------------------------- Checking if you are open

#[test]
fn doc_checking_open() {
    let hours = OpeningHours::builder()
        .monday("09:00-12:00")
        .unwrap()
        .tuesday("09:00-17:00")
        .unwrap()
        .build();

    let at = |h: u32, m: u32| {
        NaiveDate::from_ymd_opt(2026, 12, 7)
            .unwrap()
            .and_time(NaiveTime::from_hms_opt(h, m, 0).unwrap())
    };
    assert!(hours.is_open_at(at(10, 0)));
    assert!(!hours.is_open_at(at(12, 0)));
    assert!(hours.is_closed_at(at(8, 0)));
}

#[test]
fn doc_is_open_on() {
    let hours = OpeningHours::builder()
        .monday("09:00-12:00")
        .unwrap()
        .build();

    assert!(hours.is_open_on("monday").unwrap());
    assert!(hours.is_open_on("Monday").unwrap());
    assert!(hours.is_open_on("2026-12-07").unwrap());
    assert!(hours.is_open_on("12-07").unwrap());
    assert!(hours.is_closed_on("sunday").unwrap());
}

#[test]
fn doc_for_date_time() {
    let hours = OpeningHours::builder()
        .overflow(true)
        .friday("22:00-02:00")
        .unwrap()
        .build();

    let saturday_1am = NaiveDate::from_ymd_opt(2026, 12, 12)
        .unwrap()
        .and_time(NaiveTime::from_hms_opt(1, 0, 0).unwrap());
    assert_eq!(hours.for_date_time(saturday_1am).len(), 1);
}

// ------------------------------------------------------------ Exceptions

#[test]
fn doc_exceptions_single_dates() {
    let hours = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .close_on(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap())
        .unwrap()
        .exception(
            NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(),
            &["09:00-12:00"],
        )
        .unwrap()
        .build();
    assert!(!hours.is_open_at(dt(2026, 12, 25, 10, 0)));
    assert!(hours.is_open_at(dt(2026, 12, 24, 10, 0)));
    assert!(!hours.is_open_at(dt(2026, 12, 24, 13, 0)));
}

#[test]
fn doc_exceptions_recurring() {
    let hours = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .close_on_recurring(1, 1)
        .unwrap()
        .recurring_exception(12, 25, &["10:00-14:00"])
        .unwrap()
        .build();
    assert!(!hours.is_open_at(dt(2027, 1, 1, 10, 0)));
    assert!(hours.is_open_at(dt(2026, 12, 25, 11, 0)));
}

#[test]
fn doc_exceptions_ranges() {
    let hours = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .exception_range(
            NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 26).unwrap(),
            &[],
        )
        .unwrap()
        .recurring_exception_range((12, 24), (12, 26), &[])
        .unwrap()
        .build();
    assert!(!hours.is_open_at(dt(2026, 12, 25, 10, 0)));
    assert!(!hours.is_open_at(dt(2027, 12, 26, 10, 0)));
}

#[test]
fn doc_exceptions_precedence() {
    let hours = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .recurring_exception(12, 7, &["10:00-11:00"])
        .unwrap()
        .close_on(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap())
        .unwrap()
        .build();

    let monday_1030 = NaiveDate::from_ymd_opt(2026, 12, 7)
        .unwrap()
        .and_time(NaiveTime::from_hms_opt(10, 30, 0).unwrap());
    assert!(!hours.is_open_at(monday_1030));
}

#[test]
fn doc_listing_exceptions() {
    let hours = OpeningHours::builder()
        .close_on(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap())
        .unwrap()
        .close_on_recurring(1, 1)
        .unwrap()
        .build();

    assert_eq!(hours.exceptions().len(), 2);
    assert_eq!(
        hours.exceptional_closing_dates(),
        vec!["2026-12-25".to_string(), "01-01".to_string()]
    );
}

// ---------------------------------------------------------------- Filters

#[test]
fn doc_filters() {
    let hours = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .filter(|date| {
            if date.month() == 12 && date.day() == 25 {
                return Some(OpeningHoursForDay::default());
            }
            None
        })
        .build();
    assert!(!hours.is_open_at(dt(2026, 12, 25, 10, 0)));
    assert!(hours.is_open_at(dt(2026, 12, 7, 10, 0)));
}

// --------------------------------------------------------- Overnight

#[test]
fn doc_overnight_hours() {
    let hours = OpeningHours::builder()
        .overflow(true)
        .day(Weekday::Fri, &["22:00-02:00"])
        .unwrap()
        .build();
    assert!(hours.is_open_at(dt(2026, 12, 12, 1, 0)));
    let closed = OpeningHours::builder()
        .day(Weekday::Fri, &["22:00-02:00"])
        .unwrap()
        .build();
    assert!(!closed.is_open_at(dt(2026, 12, 12, 1, 0)));
}

// ------------------------------------------- Next and previous searches

#[test]
fn doc_next_open_and_close() {
    let hours = OpeningHours::builder()
        .monday("09:00-12:00")
        .unwrap()
        .tuesday("09:00-17:00")
        .unwrap()
        .build();

    let monday_10am = dt(2026, 12, 7, 10, 0);
    assert_eq!(hours.next_open_at(monday_10am), Some(dt(2026, 12, 8, 9, 0)));
    assert_eq!(
        hours.next_close_at(monday_10am),
        Some(dt(2026, 12, 7, 12, 0))
    );
}

#[test]
fn doc_previous_open_and_close() {
    let hours = OpeningHours::builder()
        .monday("09:00-12:00")
        .unwrap()
        .tuesday("09:00-17:00")
        .unwrap()
        .build();

    let tuesday_8am = dt(2026, 12, 8, 8, 0);
    assert_eq!(
        hours.previous_open_at(tuesday_8am),
        Some(dt(2026, 12, 7, 9, 0))
    );
    assert_eq!(
        hours.previous_close_at(tuesday_8am),
        Some(dt(2026, 12, 7, 12, 0))
    );
}

#[test]
fn doc_search_options() {
    let hours = OpeningHours::builder()
        .monday("09:00-12:00")
        .unwrap()
        .build();

    let from = dt(2026, 12, 7, 7, 0);
    let capped = hours
        .next_open_at_with(
            from,
            SearchOptions {
                cap: Some(dt(2026, 12, 7, 8, 0)),
                search_until: None,
            },
        )
        .unwrap();
    assert_eq!(capped, dt(2026, 12, 7, 8, 0));
}

// --------------------------------------------------- Current open range

#[test]
fn doc_current_open_range() {
    let hours = OpeningHours::builder()
        .overflow(true)
        .friday("22:00-02:00")
        .unwrap()
        .build();

    let friday_2330 = dt(2026, 12, 11, 23, 30);
    let range = hours.current_open_range(friday_2330).unwrap();
    assert_eq!(range.start(), dt(2026, 12, 11, 22, 0));
    assert_eq!(range.end(), dt(2026, 12, 12, 2, 0));
}

// ------------------------------------------------------------- Diffs

#[test]
fn doc_diffs() {
    let hours = OpeningHours::builder()
        .monday("09:00-12:00")
        .unwrap()
        .tuesday("09:00-17:00")
        .unwrap()
        .build();

    let start = dt(2026, 12, 7, 8, 0);
    let end = dt(2026, 12, 7, 13, 0);
    assert_eq!(hours.diff_in_open_hours(start, end), 3.0);
    assert_eq!(hours.diff_in_closed_hours(start, end), 2.0);
}

// --------------------------------------------------------- Week views

#[test]
fn doc_week_views() {
    let hours = OpeningHours::builder()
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

    let combined = hours.for_week_combined();
    assert_eq!(combined.len(), 3);
    assert_eq!(combined[0].0.len(), 5);
}

// -------------------------------------------------------------- Timezones

#[test]
fn doc_timezone_basic() {
    let mut hours = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .build();
    hours.set_timezone(Some(Tz::America__New_York));

    // Monday 2026-12-07 14:00 UTC is 09:00 in New York.
    let utc_14 = Tz::UTC.with_ymd_and_hms(2026, 12, 7, 14, 0, 0).unwrap();
    assert!(hours.is_open_at_tz(utc_14));
}

#[test]
fn doc_timezone_output() {
    let mut hours = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .build();
    hours.set_timezone(Some(Tz::America__New_York));
    hours.set_output_timezone(Some(Tz::UTC));

    let sunday = Tz::America__New_York
        .with_ymd_and_hms(2026, 12, 6, 12, 0, 0)
        .unwrap();
    let next = hours.next_open_at_tz(sunday).unwrap();
    assert_eq!(next.timezone(), Tz::UTC);
}

#[test]
fn doc_timezone_dst_gap() {
    let mut hours = OpeningHours::builder()
        .sunday("02:30-04:00")
        .unwrap()
        .day_limit(14)
        .build();
    hours.set_timezone(Some(Tz::America__New_York));

    // 2026-03-08 is the US spring-forward day: 02:00-03:00 does not exist.
    let saturday = Tz::America__New_York
        .with_ymd_and_hms(2026, 3, 7, 12, 0, 0)
        .unwrap();
    let next = hours.next_open_at_tz(saturday).unwrap();
    assert_eq!(
        next,
        Tz::America__New_York
            .with_ymd_and_hms(2026, 3, 15, 2, 30, 0)
            .unwrap()
    );
}

// --------------------------------------------------------- JSON factory

#[test]
fn doc_json_create() {
    let hours = OpeningHours::create(json!({
        "monday": ["09:00-12:00", "13:00-18:00"],
        "exceptions": {
            "2016-12-25": [],
            "01-01": [],
            "12-25": ["09:00-12:00"]
        }
    }))
    .unwrap();
    assert!(hours.is_open_on("monday").unwrap());
}

#[test]
fn doc_json_timezone_overflow() {
    let hours = OpeningHours::create(json!({
        "monday": ["09:00-12:00", "13:00-18:00"],
        "timezone": { "input": "America/New_York", "output": "Europe/Oslo" },
        "overflow": true,
    }))
    .unwrap();
    assert!(hours.overflow());
}

#[test]
fn doc_json_merge() {
    let hours = OpeningHours::create_and_merge_overlapping_ranges(
        json!({"monday": ["08:00-11:00", "10:00-12:00"]}),
        true,
    )
    .unwrap();
    assert_eq!(hours.ranges_for_day(Weekday::Mon).len(), 1);
}

// ------------------------------------------------------- Structured data

#[test]
fn doc_structured_data_import() {
    let hours = OpeningHours::create_from_structured_data(json!([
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
    assert!(hours.is_open_at(dt(2026, 12, 7, 10, 0)));
    assert!(!hours.is_open_at(dt(2023, 12, 25, 10, 0)));
}

#[test]
fn doc_structured_data_export() {
    let hours = OpeningHours::create_from_structured_data(json!([
        {
            "opens": "08:00", "closes": "12:00",
            "dayOfWeek": ["Monday", "Tuesday"]
        }
    ]))
    .unwrap();
    let exported = hours.as_structured_data();
    assert_eq!(exported.as_array().unwrap().len(), 1);
}

// --------------------------------------------------------------- Metadata

#[test]
fn doc_metadata() {
    let hours = OpeningHours::builder()
        .day_with_data(Weekday::Mon, &["09:00-12:00"], json!("Typical Monday"))
        .unwrap()
        .build();
    assert_eq!(
        hours.for_day(Weekday::Mon).data(),
        Some(&json!("Typical Monday"))
    );
}

// --------------------------------------------------------------- Holidays

#[test]
#[cfg(feature = "holidays")]
fn doc_holidays_feature() {
    use rupirate_holidays::Holidays;

    let calendar = Holidays::for_country("US", 2026).unwrap();
    let hours = OpeningHours::builder()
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
    assert!(!hours.is_open_at(dt(2026, 12, 25, 10, 0)));
}

// ------------------------------------------------------------ Always open

#[test]
fn doc_always_open() {
    let hours = OpeningHours::builder()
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
    assert!(hours.is_always_open());
}
