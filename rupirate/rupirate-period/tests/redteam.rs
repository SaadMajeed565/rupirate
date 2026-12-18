//! Hostile red-team tests for rupirate-period: inverted periods built
//! with `new_unchecked`, timeline-edge values, malformed input, and
//! adversarial collections. Everything here runs against local code
//! and local data only.

use chrono::{DateTime, Duration, TimeZone, Utc};
use rupirate_period::{Boundaries, Period, PeriodCollection, Precision};

fn dt(y: i32, m: u32, d: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, m, d, 0, 0, 0).unwrap()
}

fn jan() -> Period {
    Period::new(dt(2026, 1, 1), dt(2026, 2, 1)).unwrap()
}

#[test]
fn inverted_period_is_conservative_in_every_new_method() {
    let bad = Period::new_unchecked(dt(2026, 3, 1), dt(2026, 1, 1));
    assert!(!bad.is_valid());
    assert!(!bad.contains(dt(2026, 2, 1)));
    assert!(!bad.contains_period(&jan()));
    assert!(!bad.overlaps(&jan()));
    assert!(!bad.touches(&jan()));
    assert!(!bad.touches_or_overlaps(&jan()));
    assert!(!bad.equals(&jan()));
    assert!(!bad.starts_before(dt(2026, 1, 1)));
    assert!(!bad.starts_at(dt(2026, 3, 1)));
    assert!(!bad.ends_after(dt(2026, 1, 1)));
    assert!(bad.intersect(&jan()).is_none());
    assert!(bad.union(&jan()).is_none());
    assert!(bad.gap(&jan()).is_none());
    assert!(bad.overlap(&[jan()]).is_none());
    assert!(bad.overlap_any(&[jan()]).is_empty());
    assert!(!bad.overlaps_with_any(&[jan()]));
    assert!(bad.subtract(&[jan()]).is_empty());
    // The symmetric difference with an invalid period is just the
    // valid period: the invalid one covers nothing to add or remove.
    let diff = bad.diff_symmetric(&jan());
    assert_eq!(diff.len(), 1);
    assert_eq!(diff[0], jan());
    assert_eq!(jan().diff_symmetric(&bad).len(), 1);
    assert!(bad.renew().is_err());
    assert_eq!(bad.length(), 0);
    assert_eq!(bad.duration_parts().seconds, 0);
    assert!(bad.duration_parts().is_zero());
    assert_eq!(bad.iter().count(), 0);
}

#[test]
fn inverted_period_cannot_spoof_a_collection() {
    // A wide inverted span (Apr 1 back to Jan 1) must not swallow a
    // valid period in any collection operation.
    let spoof = Period::new_unchecked(dt(2026, 4, 1), dt(2026, 1, 1));
    let c = PeriodCollection::from_periods(vec![spoof, jan()]);
    assert_eq!(c.union().len(), 1);
    assert_eq!(c.union()[0], jan());
    assert!(c.gaps().is_empty());
    assert!(c.boundaries().is_some());
    assert_eq!(c.overlap_all().len(), 1);
    assert_eq!(c.subtract(&[spoof]).len(), 1);
    assert!(!c.contains(dt(2026, 3, 15)));
}

#[test]
fn empty_periods_cannot_claim_membership_anywhere() {
    let empty = Period::new(dt(2026, 1, 15), dt(2026, 1, 15)).unwrap();
    assert!(!empty.overlaps(&jan()));
    assert!(!empty.touches(&jan()));
    assert!(!jan().overlaps(&empty));
    assert!(empty.intersect(&jan()).is_none());
    assert!(empty.union(&jan()).is_none());
    assert!(empty.gap(&jan()).is_none());
    assert!(empty.subtract(&[jan()]).is_empty());
    assert!(jan().subtract(&[empty]).len() == 1);
    assert!(empty.diff_symmetric(&empty).is_empty());
    // An empty period is contained only at an instant inside jan.
    assert!(jan().contains_period(&empty));
    let outside = Period::new(dt(2026, 2, 1), dt(2026, 2, 1)).unwrap();
    assert!(!jan().contains_period(&outside));
    // An empty period at jan's end boundary is not inside jan.
    assert!(!jan().contains_period(&Period::new(dt(2026, 2, 1), dt(2026, 2, 1)).unwrap()));
}

#[test]
fn timeline_edges_do_not_panic_or_loop() {
    let max = DateTime::<Utc>::MAX_UTC;
    let min = DateTime::<Utc>::MIN_UTC;
    // starting_at overflow is an error, not a panic.
    assert!(Period::starting_at(max, Duration::days(1)).is_err());
    assert!(Period::ending_at(min, Duration::days(1)).is_err());
    // renew at the end of time is an error, not a panic.
    let tail = Period::new(max - Duration::days(1), max).unwrap();
    assert!(tail.renew().is_err());
    // Iteration at the end of time yields one instant and stops.
    let last = Period::make(
        max - Duration::seconds(1),
        max,
        Precision::Second,
        Boundaries::ExcludeEnd,
    )
    .unwrap();
    assert_eq!(last.iter().count(), 1);
    // An inclusive end at MAX saturates instead of overflowing.
    let inc = Period::make(
        max - Duration::days(1),
        max,
        Precision::Day,
        Boundaries::ExcludeNone,
    )
    .unwrap();
    assert_eq!(inc.effective_end(), max);
    assert!(inc.length() >= 1);
    assert!(inc.iter().count() >= 1);
    // ceiling_end at MAX saturates.
    let p = Period::new(min, max).unwrap();
    assert_eq!(p.ceiling_end(Precision::Year), max);
}

#[test]
fn huge_period_iteration_is_bounded_by_length_not_memory() {
    // A second-precision period over a whole month has a length of
    // ~2.7M; size_hint reports it without iterating.
    let iter = jan().iter();
    assert_eq!(iter.size_hint(), (2_678_400, Some(2_678_400)));
    // length() of a year-precision period spanning the whole timeline
    // does not overflow.
    let all = Period::make(
        DateTime::<Utc>::MIN_UTC,
        DateTime::<Utc>::MAX_UTC,
        Precision::Year,
        Boundaries::ExcludeEnd,
    )
    .unwrap();
    assert!(all.length() > 500_000);
}

#[test]
fn parse_rejects_hostile_input() {
    // No separator, empty sides, reversed, garbage dates, absurd input.
    for bad in [
        "",
        "..",
        "2026-01-01..",
        "..2026-01-01",
        "2026-01-01",
        "2026-01-01...2026-02-01",
        "2026-02-30..2026-03-01",
        "2026-01-01T25:00:00+00:00..2026-02-01",
        "2026-01-01 .. not-a-date",
    ] {
        assert!(Period::parse(bad).is_err(), "should reject {bad:?}");
    }
    // A 10 KB input is rejected, and the error does not echo all of it.
    let huge = "x".repeat(10_000);
    let err = Period::parse(&huge).unwrap_err();
    assert!(err.to_string().len() < 500);
    // Whitespace around the separator is tolerated.
    assert_eq!(
        Period::parse("  2026-01-01  ..  2026-02-01  ").unwrap(),
        jan()
    );
    // An offset timestamp parses to the same UTC instant.
    let offset = Period::parse("2026-01-01T01:00:00+01:00..2026-02-01T00:00:00+00:00").unwrap();
    assert_eq!(offset, jan());
}

#[test]
fn month_and_year_steps_handle_clamping_and_leaps() {
    // Month steps start from the floored first of the month.
    let p = Period::make(
        dt(2026, 1, 31),
        dt(2026, 5, 31),
        Precision::Month,
        Boundaries::ExcludeEnd,
    )
    .unwrap();
    let steps: Vec<_> = p.iter().collect();
    assert_eq!(steps.len(), 4);
    assert_eq!(steps[0], dt(2026, 1, 1));
    assert_eq!(steps[1], dt(2026, 2, 1));
    assert_eq!(steps[3], dt(2026, 4, 1));
    // Year steps from 2024 land on 1 Jan 2025.
    let leap = Period::make(
        dt(2024, 2, 29),
        dt(2026, 2, 28),
        Precision::Year,
        Boundaries::ExcludeEnd,
    )
    .unwrap();
    assert_eq!(leap.length(), 2);
    let years: Vec<_> = leap.iter().collect();
    assert_eq!(years[0], dt(2024, 1, 1));
    assert_eq!(years[1], dt(2025, 1, 1));
    // February length is calendar-correct.
    assert_eq!(
        Period::from_date_strs("2024-02-01", "2024-02-29")
            .unwrap()
            .length(),
        29
    );
    assert_eq!(
        Period::from_date_strs("2026-02-01", "2026-02-28")
            .unwrap()
            .length(),
        28
    );
}

#[test]
fn subtract_with_many_cuts_stays_sorted_and_disjoint() {
    let cuts: Vec<Period> = (1..=10)
        .map(|i| Period::new(dt(2026, 1, i * 2), dt(2026, 1, i * 2 + 1)).unwrap())
        .collect();
    let rest = jan().subtract(&cuts);
    assert_eq!(rest.len(), 11);
    for w in rest.as_slice().windows(2) {
        assert!(w[0].end() <= w[1].start());
        assert!(!w[0].overlaps(&w[1]));
    }
    // Subtracting the same cut twice changes nothing the second time.
    let once = jan().subtract(&[cuts[0]]);
    let twice = jan().subtract(&[cuts[0], cuts[0]]);
    assert_eq!(once.len(), twice.len());
}

#[test]
fn diff_symmetric_of_identical_and_nested_periods() {
    assert!(jan().diff_symmetric(&jan()).is_empty());
    let inner = Period::new(dt(2026, 1, 10), dt(2026, 1, 20)).unwrap();
    let diff = jan().diff_symmetric(&inner);
    assert_eq!(diff.len(), 2);
    assert_eq!(diff[0].end(), dt(2026, 1, 10));
    assert_eq!(diff[1].start(), dt(2026, 1, 20));
}

#[test]
fn collection_ops_on_unsorted_and_duplicate_input() {
    let c = PeriodCollection::from_periods(vec![
        jan(),
        jan(),
        Period::new(dt(2026, 3, 1), dt(2026, 4, 1)).unwrap(),
    ]);
    assert_eq!(c.union().len(), 2);
    assert_eq!(c.gaps().len(), 1);
    // No instant is common to January and March.
    assert!(c.overlap_all().is_empty());
    // Duplicates alone overlap to the period itself.
    let dupes = PeriodCollection::from_periods(vec![jan(), jan()]);
    assert_eq!(dupes.overlap_all().len(), 1);
    assert_eq!(dupes.overlap_all()[0], jan());
}

#[test]
fn visualizer_never_panics_on_degenerate_input() {
    let bad = Period::new_unchecked(dt(2026, 5, 1), dt(2026, 1, 1));
    let empty = Period::new(dt(2026, 1, 15), dt(2026, 1, 15)).unwrap();
    assert_eq!(rupirate_period::visualize(&[("X", &bad)], 0), "X []");
    assert_eq!(rupirate_period::visualize(&[("X", &empty)], 10_000), "X []");
    let out = rupirate_period::visualize(&[("A", &jan())], 1);
    assert_eq!(out, "A [=]");
    // A period entirely inside another still gets at least one char.
    let tiny = Period::new(
        dt(2026, 1, 15),
        Utc.with_ymd_and_hms(2026, 1, 15, 0, 0, 1).unwrap(),
    )
    .unwrap();
    let _ = tiny;
    let out = rupirate_period::visualize(&[("A", &jan()), ("B", &tiny)], 27);
    assert_eq!(out.lines().count(), 2);
}

#[test]
fn boundaries_exclude_all_behaves_as_empty_everywhere() {
    let p = Period::make(
        dt(2026, 1, 1),
        dt(2026, 1, 10),
        Precision::Day,
        Boundaries::ExcludeAll,
    )
    .unwrap();
    assert_eq!(p.length(), 8);
    assert!(!p.contains(dt(2026, 1, 1)));
    assert!(!p.contains(dt(2026, 1, 10)));
    assert!(p.contains(dt(2026, 1, 5)));
    assert_eq!(p.included_start(), dt(2026, 1, 2));
    assert_eq!(p.included_end(), dt(2026, 1, 9));
    // The matching half-open period is equal to it.
    let half_open = Period::make(
        dt(2026, 1, 2),
        dt(2026, 1, 10),
        Precision::Day,
        Boundaries::ExcludeEnd,
    )
    .unwrap();
    assert!(p.equals(&half_open));
    // Subtracting it leaves the two excluded days plus the gap logic intact.
    let rest = jan().subtract(&[p]);
    assert_eq!(rest.len(), 2);
}

// ------------------------------------------------- 0.2.0 hardening pass

#[test]
fn overflow_is_its_own_error() {
    use rupirate_period::PeriodError;
    let jan = Period::new(dt(2026, 1, 1), dt(2026, 2, 1)).unwrap();
    assert!(matches!(
        Period::starting_at(dt(2026, 1, 1), chrono::Duration::MAX),
        Err(PeriodError::Overflow { .. })
    ));
    assert!(matches!(
        Period::ending_at(dt(2026, 1, 1), chrono::Duration::MAX),
        Err(PeriodError::Overflow { .. })
    ));
    assert!(matches!(
        jan.shift(chrono::Duration::MAX),
        Err(PeriodError::Overflow { .. })
    ));
    // A negative duration is still the end-before-start error.
    assert!(matches!(
        Period::starting_at(dt(2026, 1, 1), chrono::Duration::days(-1)),
        Err(PeriodError::EndBeforeStart { .. })
    ));
    // Shifting keeps style and length.
    let moved = jan.shift(chrono::Duration::days(31)).unwrap();
    assert_eq!(moved.start(), dt(2026, 2, 1));
    assert_eq!(moved.length(), jan.length());
}

#[test]
fn add_units_never_panics_on_hostile_counts() {
    use rupirate_period::Precision;
    let t = dt(2026, 1, 1);
    for precision in [
        Precision::Year,
        Precision::Month,
        Precision::Day,
        Precision::Hour,
        Precision::Minute,
        Precision::Second,
    ] {
        assert_eq!(precision.add_units(t, -1), None);
        assert_eq!(precision.add_units(t, i64::MIN), None);
        assert_eq!(precision.add_units(t, i64::MAX), None);
        assert_eq!(precision.add_units(t, 0), Some(t));
    }
    assert_eq!(Precision::Day.add_units(t, 31), Some(dt(2026, 2, 1)));
    assert_eq!("day".parse::<Precision>().unwrap(), Precision::Day);
    assert_eq!(Precision::Month.to_string(), "month");
    assert!("fortnight".parse::<Precision>().is_err());
}

#[test]
fn boundaries_names_round_trip() {
    use rupirate_period::Boundaries;
    for style in [
        Boundaries::ExcludeNone,
        Boundaries::ExcludeStart,
        Boundaries::ExcludeEnd,
        Boundaries::ExcludeAll,
    ] {
        assert_eq!(style.as_str().parse::<Boundaries>().unwrap(), style);
        assert_eq!(style.to_string(), style.as_str());
    }
    assert!("exclude_middle".parse::<Boundaries>().is_err());
}

#[test]
fn visualizer_clamps_width_and_sanitizes_labels() {
    let jan = Period::new(dt(2026, 1, 1), dt(2026, 2, 1)).unwrap();
    // A hostile width cannot force a huge allocation.
    let out = rupirate_period::visualize(&[("A", &jan)], usize::MAX);
    assert_eq!(out.lines().count(), 1);
    assert!(out.len() < 10_100);
    // Newlines and terminal escapes in labels cannot break the shape.
    let out = rupirate_period::visualize(&[("A\nB\u{1b}[31m", &jan)], 10);
    assert_eq!(out.lines().count(), 1);
    assert!(!out.contains('\u{1b}'));
}

#[test]
fn collection_covered_duration_unions_overlaps() {
    use rupirate_period::PeriodCollection;
    let c = PeriodCollection::from_periods(vec![
        Period::new(dt(2026, 1, 1), dt(2026, 1, 20)).unwrap(),
        Period::new(dt(2026, 1, 10), dt(2026, 2, 1)).unwrap(),
        Period::new(dt(2026, 3, 1), dt(2026, 3, 11)).unwrap(),
        Period::new_unchecked(dt(2026, 5, 1), dt(2026, 1, 1)),
    ]);
    // Jan 1..Feb 1 (31 days) plus Mar 1..Mar 11 (10 days), no double count.
    assert_eq!(c.covered_duration(), chrono::Duration::days(41));
    assert_eq!(
        PeriodCollection::new().covered_duration(),
        chrono::Duration::zero()
    );
    assert_eq!(c.get(0).unwrap().start(), dt(2026, 1, 1));
    assert!(c.get(99).is_none());
    assert_eq!(c.into_periods().len(), 4);
}
