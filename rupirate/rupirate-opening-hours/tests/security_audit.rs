use rupirate_opening_hours::OpeningHours;
use serde_json::json;
#[test]
fn diff_with_exception_over_millennia_fast() {
    let h = OpeningHours::create(json!({"monday":["09:00-17:00"],"exceptions":{"2026-12-25":[]}}))
        .unwrap();
    let start = chrono::NaiveDate::from_ymd_opt(1, 1, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();
    let end = chrono::NaiveDate::from_ymd_opt(9999, 12, 31)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();
    let t = std::time::Instant::now();
    let _ = h.diff_in_open_seconds(start, end);
    assert!(
        t.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        t.elapsed()
    );
}
#[cfg(feature = "holidays")]
#[test]
fn holidays_filter_diff_is_not_per_day_regeneration() {
    let holidays = rupirate_holidays::Holidays::for_country("US", 2026).unwrap();
    let h = OpeningHours::builder()
        .monday("09:00-17:00")
        .unwrap()
        .close_on_holidays(holidays)
        .build();
    let start = chrono::NaiveDate::from_ymd_opt(2026, 1, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();
    let end = chrono::NaiveDate::from_ymd_opt(2036, 1, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();
    let t = std::time::Instant::now();
    let _ = h.diff_in_open_seconds(start, end);
    assert!(
        t.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        t.elapsed()
    );
}

#[test]
fn definition_caps_are_enforced() {
    // Oversized data metadata (cloned per exception-range date).
    let big_data = "x".repeat(100_000);
    assert!(OpeningHours::create(json!({
        "monday": {"hours": ["09:00-17:00"], "data": big_data}
    }))
    .is_err());
    // Too many exceptions.
    let mut exceptions = serde_json::Map::new();
    for year in 2000..2000 + 10_001 {
        exceptions.insert(format!("{year}-01-01"), json!([]));
    }
    assert!(OpeningHours::create(json!({"exceptions": exceptions})).is_err());
    // Structured-data spec count.
    let specs: Vec<_> = (0..1001)
        .map(|_| json!({"dayOfWeek": "Monday", "opens": "09:00", "closes": "17:00"}))
        .collect();
    assert!(OpeningHours::create_from_structured_data(json!(specs)).is_err());
    assert!(OpeningHours::create_from_structured_data_str(&" ".repeat(2_000_000)).is_err());
}

#[test]
fn diff_walk_is_capped_at_day_limit() {
    let h = OpeningHours::create(json!({
        "monday": ["09:00-17:00"],
        "exceptions": {"2026-12-25": []}
    }))
    .unwrap();
    let start = chrono::NaiveDate::from_ymd_opt(2026, 1, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();
    let far = chrono::NaiveDate::from_ymd_opt(12026, 1, 1)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap();
    let capped = start + chrono::Duration::days(3660);
    assert_eq!(
        h.diff_in_open_seconds(start, far),
        h.diff_in_open_seconds(start, capped)
    );
}
