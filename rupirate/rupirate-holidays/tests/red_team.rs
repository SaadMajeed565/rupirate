//! Hostile-caller tests for rupirate-holidays: out-of-range years,
//! malformed codes and dates, case tricks, huge ranges, and
//! boundary arithmetic. Local code and local test data only.

use chrono::{Datelike, NaiveDate};
use rupirate_holidays::{Holidays, HolidaysError};

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

#[test]
fn hostile_years_never_panic() {
    for year in [i32::MIN, -1, 0, 10000, i32::MAX] {
        assert!(Holidays::for_country("US", year).is_err());
        assert!(Holidays::list("US", year).is_empty());
        assert!(Holidays::list("DE", year).is_empty());
        assert!(Holidays::list("JP", year).is_empty());
        assert!(Holidays::list("GR", year).is_empty());
        assert!(Holidays::list("NZ", year).is_empty());
    }
    // Boundary years work.
    assert!(!Holidays::list("US", 1).is_empty());
    assert!(!Holidays::list("US", 9999).is_empty());
    // Easter at the boundaries is computable.
    assert!(rupirate_holidays::easter_sunday(1).is_some());
    assert!(rupirate_holidays::easter_sunday(9999).is_some());
    assert!(rupirate_holidays::orthodox_easter(1).is_some());
    assert!(rupirate_holidays::orthodox_easter(9999).is_some());
}

#[test]
fn hostile_country_codes() {
    for code in ["", " ", "ZZ", "U S", "USA", "us1", "12", "GBR", "EU"] {
        assert_eq!(
            Holidays::for_country(code, 2026).unwrap_err(),
            HolidaysError::UnsupportedCountry(code.trim().to_string()),
            "{code:?} must be rejected"
        );
        assert!(!Holidays::has(code));
    }
    // Whitespace and case are forgiven; aliases resolve.
    assert!(Holidays::for_country(" us ", 2026).is_ok());
    assert!(Holidays::for_country("el", 2026).is_ok());
    assert!(Holidays::for_country("uk", 2026).is_ok());
    assert_eq!(Holidays::for_country("el", 2026).unwrap().country(), "GR");
    assert_eq!(Holidays::for_country("uk", 2026).unwrap().country(), "GB");
}

#[test]
fn hostile_region_codes() {
    // Case matters.
    assert!(Holidays::for_country("DE", 2026)
        .unwrap()
        .region("de-bw")
        .is_err());
    assert!(Holidays::for_country("DE", 2026)
        .unwrap()
        .region("DE-bw")
        .is_err());
    assert!(Holidays::for_country("AU", 2026)
        .unwrap()
        .region("NSW")
        .is_err());
    assert!(Holidays::for_country("FR", 2026)
        .unwrap()
        .region("fr-67")
        .is_err());
    for bad in ["", " ", "DE-BW ", " DE-BW", "DE-BW\n"] {
        assert!(
            Holidays::for_country("DE", 2026)
                .unwrap()
                .region(bad)
                .is_err(),
            "{bad:?} must be rejected"
        );
    }
}

#[test]
fn hostile_date_strings() {
    let cal = Holidays::for_country("US", 2026).unwrap();
    for bad in [
        "",
        "abcd",
        "2024/01",
        "2024-1",
        "2024-01-1",
        "24-01-01",
        "2024-13",
        "2024-00",
        "2024-02-30",
        "2023-02-29",
        "0000-01-01",
        "10000-01-01",
        "2024-01-01-01",
        "2024--01",
        "-2024-01-01",
    ] {
        assert!(
            cal.get_in_range_str(bad, "2026-01-01").is_err(),
            "{bad:?} must be rejected"
        );
        assert!(
            cal.get_in_range_str("2026-01-01", bad).is_err(),
            "{bad:?} must be rejected as the end"
        );
    }
    // Leap day parses.
    assert_eq!(
        cal.get_in_range_str("2024-02-29", "2024-02-29")
            .unwrap()
            .len(),
        0
    );
    // Reversed partial endpoints expand first, then swap: "2026-06"
    // as a start is 1 June, "2026-01" as an end is 31 January, so the
    // swapped range is 31 January to 1 June.
    let a = cal.get_in_range_str("2026-06", "2026-01").unwrap();
    let b = cal.get_in_range(d("2026-01-31"), d("2026-06-01")).unwrap();
    assert_eq!(a, b);
}

#[test]
fn huge_range_completes() {
    let cal = Holidays::for_country("US", 2026).unwrap();
    // Spans over 200 years are refused before collecting.
    assert!(cal.get_in_range(d("0001-01-01"), d("9999-12-31")).is_err());
    let all = cal.get_in_range(d("1900-01-01"), d("2100-12-31")).unwrap();
    assert!(all.len() > 1000, "got {}", all.len());
    let mut sorted = all.clone();
    sorted.sort_by_key(|h| h.date);
    assert_eq!(all, sorted);
    assert!(cal.get_upcoming_from(d("2026-01-01"), 10_001).is_err());
}

#[test]
fn upcoming_past_year_9999_errors() {
    let cal = Holidays::for_country("US", 2026).unwrap();
    assert!(cal.get_upcoming_from(d("9999-12-30"), 5).is_err());
    // But a count that fits inside 9999 works. 25 December 9999 is
    // a Saturday, so Christmas is observed on Friday 24th.
    let one = cal.get_upcoming_from(d("9999-12-20"), 1).unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].date, d("9999-12-24"));
}

#[test]
fn long_weekends_zero_minimum() {
    let us = Holidays::for_country("US", 2026).unwrap();
    // No two US 2026 holidays share a date, so nothing groups.
    assert!(us.get_long_weekends(0).unwrap().is_empty());
    // Zero minimum on a calendar with same-date holidays is still finite.
    let jp = Holidays::for_country("JP", 2026).unwrap();
    let _ = jp.get_long_weekends(0).unwrap();
}

#[test]
fn business_day_arithmetic_edges() {
    let us = Holidays::for_country("US", 2026).unwrap();
    // A big forward jump terminates well inside the supported range.
    let far = us.add_business_days(d("2026-01-01"), 10000).unwrap();
    assert!(far.year() < 9999);
    assert!(us.is_business_day(far).unwrap());
    // A big backward jump.
    let back = us.add_business_days(d("2026-01-01"), -10000).unwrap();
    assert!(back.year() > 1);
    assert!(us.is_business_day(back).unwrap());
    // The whole supported span counts in finite time.
    let total = us
        .business_days_between(d("0001-01-01"), d("9999-12-31"))
        .unwrap();
    assert!(total > 2_500_000, "got {total}");
    // Adding zero on a holiday returns the holiday itself.
    assert_eq!(
        us.add_business_days(d("2026-12-25"), 0).unwrap(),
        d("2026-12-25")
    );
    // next_business_day past year 9999 errors instead of overflowing.
    assert!(us.next_business_day(d("9999-12-31")).is_err());
}

#[test]
fn custom_holiday_edges() {
    // A custom holiday in another year does not leak into this one.
    let cal = Holidays::for_country("US", 2026)
        .unwrap()
        .with_custom_holiday("Next Year Day", d("2027-06-15"));
    assert_eq!(cal.get().unwrap().len(), 11);
    assert!(cal.is_holiday(d("2027-06-15")).unwrap());
    // Custom holidays appear in ranges and upcoming queries.
    let in_range = cal.get_in_range(d("2027-06-01"), d("2027-06-30")).unwrap();
    assert_eq!(in_range.len(), 2); // Juneteenth + the custom day
                                   // An empty name is stored verbatim, never translated.
    let cal = Holidays::for_country("DE", 2026)
        .unwrap()
        .with_custom_holiday("", d("2026-06-15"));
    assert_eq!(cal.get_name(d("2026-06-15")).unwrap().as_deref(), Some(""));
}

#[test]
fn locale_normalization() {
    // Uppercase locale codes are normalized before lookup.
    let de = Holidays::for_country("DE", 2026)
        .unwrap()
        .locale("DE")
        .get()
        .unwrap();
    assert!(de.iter().any(|h| h.name == "Neujahr"));
    let de = Holidays::for_country("DE", 2026)
        .unwrap()
        .locale(" de ")
        .get()
        .unwrap();
    assert!(de.iter().any(|h| h.name == "Neujahr"));
}

#[test]
fn no_duplicate_dates_in_gb_substitute_years() {
    // The old code produced two holidays on one date whenever
    // Christmas fell on a Sunday. Check every year 2000-2100.
    for year in 2000..=2100 {
        for region in [None, Some("GB-SCT"), Some("GB-NIR")] {
            let mut cal = Holidays::for_country("GB", year).unwrap();
            if let Some(r) = region {
                cal = cal.region(r).unwrap();
            }
            let list = cal.get().unwrap();
            let mut dates: Vec<_> = list.iter().map(|h| h.date).collect();
            dates.sort();
            let before = dates.len();
            dates.dedup();
            assert_eq!(
                dates.len(),
                before,
                "GB {year} {region:?} has duplicate holiday dates"
            );
        }
    }
}

#[test]
fn every_country_every_year_has_no_duplicate_name_date() {
    for country in Holidays::countries() {
        for year in [1900, 2000, 2026, 2100] {
            let list = Holidays::for_country(country, year).unwrap().get().unwrap();
            assert!(!list.is_empty(), "{country} {year} is empty");
            let mut pairs: Vec<_> = list.iter().map(|h| (h.date, h.name.clone())).collect();
            pairs.sort();
            let before = pairs.len();
            pairs.dedup();
            assert_eq!(
                pairs.len(),
                before,
                "{country} {year} has a duplicate (date, name)"
            );
            let mut sorted = list.clone();
            sorted.sort_by_key(|h| h.date);
            assert_eq!(list, sorted, "{country} {year} is not sorted");
        }
    }
}

#[test]
fn every_region_every_year_is_sane() {
    for country in ["DE", "AU", "FR", "BR", "GB"] {
        let regions = Holidays::for_country(country, 2026).unwrap().regions();
        for region in regions {
            for year in [2000, 2026] {
                let list = Holidays::for_country(country, year)
                    .unwrap()
                    .region(region)
                    .unwrap()
                    .get()
                    .unwrap();
                assert!(!list.is_empty(), "{country}/{region} {year} is empty");
                let mut sorted = list.clone();
                sorted.sort_by_key(|h| h.date);
                assert_eq!(list, sorted);
            }
        }
    }
}

#[test]
fn cross_year_observed_day_belongs_to_the_year_it_falls_in() {
    // US New Year's Day 2022 fell on a Saturday and was observed on
    // Friday 31 December 2021: it is a 2021 holiday, not a 2022 one.
    let us2021 = Holidays::list("US", 2021);
    assert!(
        us2021.iter().any(|h| h.date == d("2021-12-31")),
        "2021 list must contain the observed day: {us2021:?}"
    );
    let us2022 = Holidays::list("US", 2022);
    assert!(us2022.iter().all(|h| h.date.year() == 2022));
    assert!(!us2022.iter().any(|h| h.name == "New Year's Day"));
    let cal = Holidays::for_country("US", 2022).unwrap();
    assert!(cal.is_holiday(d("2021-12-31")).unwrap());
    assert!(!cal.is_business_day(d("2021-12-31")).unwrap());
    // Every listed holiday falls inside its own year, all countries.
    for country in Holidays::countries() {
        for year in [1, 1900, 2021, 2022, 2026, 9999] {
            for h in Holidays::list(country, year) {
                assert_eq!(h.date.year(), year, "{country} {year}: {h:?}");
            }
        }
    }
}

#[test]
fn business_day_arithmetic_matches_brute_force() {
    let cal = Holidays::for_country("DE", 2026).unwrap().locale("en");
    for (from, days) in [
        ("2026-01-01", 1),
        ("2026-01-01", 30),
        ("2026-12-24", 10),
        ("2026-06-15", -45),
        ("2025-03-01", 260),
        ("2026-01-01", 1000),
        ("2026-01-01", -1000),
    ] {
        let start = d(from);
        let fast = cal.add_business_days(start, days).unwrap();
        // Brute force one day at a time.
        let step = if days > 0 { 1 } else { -1 };
        let mut remaining = days.abs();
        let mut cur = start;
        while remaining > 0 {
            cur += chrono::Duration::days(step);
            if cal.is_business_day(cur).unwrap() {
                remaining -= 1;
            }
        }
        assert_eq!(fast, cur, "add_business_days({from}, {days})");
        if days > 0 {
            // Half-open count from the day after start to the day
            // after the result equals the days added.
            let between = cal
                .business_days_between(
                    start + chrono::Duration::days(1),
                    fast + chrono::Duration::days(1),
                )
                .unwrap();
            assert_eq!(between, days as i64, "between for {from} +{days}");
        }
    }
    assert_eq!(
        cal.previous_business_day(d("2026-01-05")).unwrap(),
        d("2026-01-02")
    );
}

#[test]
fn locale_tags_and_typed_custom_holidays() {
    let de = Holidays::for_country("DE", 2026)
        .unwrap()
        .locale("de-DE")
        .get()
        .unwrap();
    assert!(de.iter().any(|h| h.name == "Neujahr"));
    let cal = Holidays::for_country("US", 2026)
        .unwrap()
        .with_custom_holiday_typed(
            "Company Day",
            d("2026-08-14"),
            rupirate_holidays::HolidayType::Bank,
        );
    let bank = cal
        .get_by_type(rupirate_holidays::HolidayType::Bank)
        .unwrap();
    assert_eq!(bank.len(), 1);
    assert_eq!(bank[0].name, "Company Day");
    assert_eq!(
        cal.get_names(d("2026-08-14")).unwrap(),
        vec!["Company Day".to_string()]
    );
}
