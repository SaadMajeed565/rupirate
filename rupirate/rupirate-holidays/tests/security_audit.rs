use rupirate_holidays::Holidays;
#[test]
fn upcoming_huge_count_refused_fast() {
    let h = Holidays::for_country("US", 2026).unwrap();
    let t = std::time::Instant::now();
    assert!(h.get_upcoming(usize::MAX).is_err());
    assert!(
        t.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        t.elapsed()
    );
}
