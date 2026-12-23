use rupirate_period::{Period, Precision};
#[test]
fn extreme_periods_do_not_panic() {
    let p = Period::new(
        chrono::DateTime::<chrono::Utc>::MIN_UTC,
        chrono::DateTime::<chrono::Utc>::MAX_UTC,
    )
    .unwrap();
    let _ = p.duration_parts();
    let _ = p.length();
    assert!(p.iter().take(3).count() == 3);
    let q = p.with_precision(Precision::Second);
    assert_eq!(q.iter().take(2).count(), 2);
    let _ = q.duration_parts();
}
