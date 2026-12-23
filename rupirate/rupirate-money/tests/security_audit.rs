use rupirate_money::{Currency, Money};
#[test]
fn split_huge_parts_refused_not_allocated() {
    let m = Money::from_minor(100, Currency::from_code("USD").unwrap());
    assert!(m.split(10_000_000).is_err());
}

#[test]
fn parse_rounded_long_fraction_does_not_overflow() {
    use rupirate_money::RoundingMode;
    let usd = || Currency::from_code("USD").unwrap();
    // 61-digit fractions: 10^59 overflowed i128 (panic in debug).
    let zeros = format!("0.{}", "0".repeat(61));
    assert_eq!(
        Money::parse_rounded(&zeros, usd(), RoundingMode::HalfUp)
            .unwrap()
            .minor(),
        0
    );
    let one = format!("1.{}", "0".repeat(60));
    assert_eq!(
        Money::parse_rounded(&one, usd(), RoundingMode::HalfUp)
            .unwrap()
            .minor(),
        100
    );
    // Exactly half a cent at digit 3, sticky zeros after: half-even stays.
    let half = format!("0.005{}", "0".repeat(55));
    assert_eq!(
        Money::parse_rounded(&half, usd(), RoundingMode::HalfEven)
            .unwrap()
            .minor(),
        0
    );
    assert_eq!(
        Money::parse_rounded(&half, usd(), RoundingMode::HalfUp)
            .unwrap()
            .minor(),
        1
    );
    // Sticky nonzero past the half digit rounds up even half-down.
    let sticky = format!("0.005{}1", "0".repeat(54));
    assert_eq!(
        Money::parse_rounded(&sticky, usd(), RoundingMode::HalfDown)
            .unwrap()
            .minor(),
        1
    );
    let neg = format!("-0.004{}", "0".repeat(55));
    assert_eq!(
        Money::parse_rounded(&neg, usd(), RoundingMode::Floor)
            .unwrap()
            .minor(),
        -1
    );
    assert_eq!(
        Money::parse_rounded(&neg, usd(), RoundingMode::Ceiling)
            .unwrap()
            .minor(),
        0
    );
}
#[test]
fn currency_equality_ignores_symbol() {
    use std::collections::HashSet;
    let a = Currency::from_code("USD").unwrap();
    let b = Currency::custom("USD", 2, "US$").unwrap();
    assert_eq!(a, b);
    let set: HashSet<_> = [a, b].into_iter().collect();
    assert_eq!(set.len(), 1);
    assert_ne!(
        Currency::custom("USD", 3, "$").unwrap(),
        Currency::from_code("USD").unwrap()
    );
}
