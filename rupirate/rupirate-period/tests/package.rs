//! Integration tests for rupirate-period: the public API used the way a
//! consumer would use it, end to end.

use chrono::{Duration, TimeZone, Utc};
use rupirate_period::{Boundaries, Period, PeriodCollection, Precision};

fn dt(y: i32, m: u32, d: u32) -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(y, m, d, 0, 0, 0).unwrap()
}

#[test]
fn booking_window_overlap_check() {
    // A hotel booking system: does the requested stay clash with an
    // existing booking? Bookings are half-open: checkout day is free
    // for the next guest.
    let existing = Period::new(dt(2026, 6, 10), dt(2026, 6, 15)).unwrap();
    let requested = Period::new(dt(2026, 6, 15), dt(2026, 6, 20)).unwrap();
    assert!(!existing.overlaps(&requested));
    assert!(existing.touches(&requested));
    let clash = Period::new(dt(2026, 6, 14), dt(2026, 6, 18)).unwrap();
    assert!(existing.overlaps(&clash));
    assert_eq!(
        existing.intersect(&clash).unwrap().effective_duration(),
        Duration::days(1)
    );
}

#[test]
fn subscription_renewal_flow() {
    let sub = Period::starting_at(dt(2026, 1, 1), Duration::days(30)).unwrap();
    let renewed = sub.renew().unwrap();
    assert_eq!(renewed.start(), dt(2026, 1, 31));
    assert_eq!(renewed.duration(), Duration::days(30));
    assert!(!sub.overlaps(&renewed));
    assert!(sub.touches(&renewed));
}

#[test]
fn free_slots_from_a_busy_calendar() {
    // Working hours minus meetings leaves the free slots.
    let workday = Period::new(
        Utc.with_ymd_and_hms(2026, 1, 5, 9, 0, 0).unwrap(),
        Utc.with_ymd_and_hms(2026, 1, 5, 17, 0, 0).unwrap(),
    )
    .unwrap();
    let meetings = vec![
        Period::new(
            Utc.with_ymd_and_hms(2026, 1, 5, 10, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 1, 5, 11, 0, 0).unwrap(),
        )
        .unwrap(),
        Period::new(
            Utc.with_ymd_and_hms(2026, 1, 5, 13, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 1, 5, 14, 30, 0).unwrap(),
        )
        .unwrap(),
    ];
    let free = workday.subtract(&meetings);
    assert_eq!(free.len(), 3);
    assert_eq!(free[0].effective_duration(), Duration::hours(1));
    assert_eq!(free[1].effective_duration(), Duration::hours(2));
    assert_eq!(
        free[2].effective_duration(),
        Duration::hours(2) + Duration::minutes(30)
    );
}

#[test]
fn collection_of_bookings_reports_gaps_and_bounds() {
    let bookings = PeriodCollection::from_periods(vec![
        Period::from_date_strs("2026-03-10", "2026-03-12").unwrap(),
        Period::from_date_strs("2026-03-01", "2026-03-05").unwrap(),
        Period::from_date_strs("2026-03-20", "2026-03-22").unwrap(),
    ]);
    let gaps = bookings.gaps();
    assert_eq!(gaps.len(), 2);
    let bounds = bookings.boundaries().unwrap();
    assert_eq!(bounds.included_start(), dt(2026, 3, 1));
    assert_eq!(bounds.included_end(), dt(2026, 3, 22));
    assert!(bookings.contains(dt(2026, 3, 11)));
    assert!(!bookings.contains(dt(2026, 3, 6)));
}

#[test]
fn month_iteration_for_a_report() {
    let quarter = Period::make(
        dt(2026, 1, 1),
        dt(2026, 4, 1),
        Precision::Month,
        Boundaries::ExcludeEnd,
    )
    .unwrap();
    let months: Vec<_> = quarter.iter().collect();
    assert_eq!(months.len(), 3);
    assert_eq!(months[0], dt(2026, 1, 1));
    assert_eq!(months[2], dt(2026, 3, 1));
    assert_eq!(quarter.length(), 3);
}

#[test]
fn parse_display_round_trip_through_storage() {
    // A period stored as text in a database column comes back identical.
    let original = Period::make(
        Utc.with_ymd_and_hms(2026, 5, 4, 3, 2, 1).unwrap(),
        Utc.with_ymd_and_hms(2026, 5, 5, 3, 2, 1).unwrap(),
        Precision::Second,
        Boundaries::ExcludeEnd,
    )
    .unwrap();
    let stored = original.to_string();
    let loaded: Period = stored.parse().unwrap();
    assert_eq!(loaded, original);
    assert!(loaded.equals(&original));
}

#[test]
fn visualizer_shows_a_schedule() {
    let out = rupirate_period::visualize(
        &[
            (
                "A",
                &Period::from_date_strs("2026-01-01", "2026-01-31").unwrap(),
            ),
            (
                "B",
                &Period::from_date_strs("2026-02-10", "2026-02-20").unwrap(),
            ),
        ],
        27,
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("A ["));
    assert!(lines[1].starts_with("B ["));
    assert!(lines[0].contains("========"));
}

#[test]
fn precision_mismatch_is_defined_not_an_error() {
    // Different precisions compare through their effective intervals;
    // no error type exists for a mismatch.
    let days = Period::from_date_strs("2026-01-01", "2026-01-31").unwrap();
    let hours = Period::make(
        Utc.with_ymd_and_hms(2026, 1, 15, 12, 0, 0).unwrap(),
        Utc.with_ymd_and_hms(2026, 1, 16, 12, 0, 0).unwrap(),
        Precision::Hour,
        Boundaries::ExcludeEnd,
    )
    .unwrap();
    assert!(days.contains_period(&hours));
    assert!(days.overlaps(&hours));
    assert!(!days.equals(&hours));
}

#[test]
fn documentation_running_example() {
    // Fern Cottage bookings from DOCUMENTATION.md, locked in so the
    // guide's numbers cannot drift from the code.
    let booking_a = Period::new(dt(2026, 1, 10), dt(2026, 1, 15)).unwrap();
    let booking_b = Period::new(dt(2026, 1, 15), dt(2026, 1, 20)).unwrap();
    let booking_c = Period::new(dt(2026, 1, 25), dt(2026, 1, 28)).unwrap();
    let january = Period::from_date_strs("2026-01-01", "2026-01-31").unwrap();
    let free = january.subtract(&[booking_a, booking_b, booking_c]);
    assert_eq!(free.len(), 3);
    assert_eq!(free[0].included_end(), dt(2026, 1, 9));
    let bookings = PeriodCollection::from_periods(vec![booking_a, booking_b, booking_c]);
    let gaps = bookings.gaps();
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].start(), dt(2026, 1, 20));
    assert_eq!(gaps[0].end(), dt(2026, 1, 25));
    let total_days = bookings.reduce(0, |acc, p| acc + p.effective_duration().num_days());
    assert_eq!(total_days, 13);
}

#[test]
fn error_display_is_human_readable() {
    let err = Period::new(dt(2026, 2, 1), dt(2026, 1, 1)).unwrap_err();
    let text = err.to_string();
    assert!(text.contains("before start"));
    let parse_err = Period::parse("garbage").unwrap_err();
    assert!(parse_err.to_string().contains("invalid period format"));
}
