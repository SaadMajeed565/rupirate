//! Hostile pass: parsing, overflow, allocation, and conversion
//! under adversarial input. No float may appear in an amount path;
//! that is checked by grep in the completion report, and every
//! behavior below is exact integer math.

use rupirate_money::{Currency, ExchangeRate, Money, MoneyError, RoundingMode};

fn usd() -> Currency {
    Currency::from_code("USD").unwrap()
}
fn jpy() -> Currency {
    Currency::from_code("JPY").unwrap()
}

#[test]
fn hostile_amount_text_is_refused() {
    for text in [
        "1e3",
        "1E3",
        "1,000.00",
        "1,99",
        "1 000.00",
        "+1.00",
        ".5",
        "5.",
        "",
        " ",
        "-",
        "--1",
        "1.2.3",
        "NaN",
        "inf",
        "-inf",
        "0x10",
        "1_000",
        "$1.00",
        "1.00 USD",
        "١٢.٣٤",
        "１２.３４",
        "1.00\n2.00",
        "\u{200b}1.00",
    ] {
        assert!(
            Money::parse(text, usd()).is_err(),
            "accepted hostile input {text:?}"
        );
    }
}

#[test]
fn excess_precision_is_refused_not_rounded() {
    assert_eq!(
        Money::parse("1.001", usd()),
        Err(MoneyError::ExcessPrecision)
    );
    assert_eq!(
        Money::parse("500.0", jpy()),
        Err(MoneyError::ExcessPrecision)
    );
    // Explicit rounding is available and exact.
    assert_eq!(
        Money::parse_rounded("1.005", usd(), RoundingMode::HalfUp)
            .unwrap()
            .minor(),
        101
    );
    assert_eq!(
        Money::parse_rounded("1.005", usd(), RoundingMode::HalfEven)
            .unwrap()
            .minor(),
        100
    );
    assert_eq!(
        Money::parse_rounded("-1.005", usd(), RoundingMode::HalfUp)
            .unwrap()
            .minor(),
        -101
    );
    assert_eq!(
        Money::parse_rounded("2.5", jpy(), RoundingMode::HalfEven)
            .unwrap()
            .minor(),
        2
    );
}

#[test]
fn huge_amounts_overflow_cleanly() {
    assert_eq!(
        Money::parse("99999999999999999999999999999999999999999", usd()),
        Err(MoneyError::Overflow)
    );
    assert_eq!(
        Money::parse("92233720368547758.08", usd()),
        Err(MoneyError::Overflow)
    );
    assert_eq!(
        Money::parse("92233720368547758.07", usd()).unwrap().minor(),
        i64::MAX
    );
    assert_eq!(
        Money::parse("-92233720368547758.08", usd())
            .unwrap()
            .minor(),
        i64::MIN
    );
    // Long input is refused by the length cap, not by a panic.
    let long = "1".repeat(10_000);
    assert!(Money::parse(&long, usd()).is_err());
    let long_fraction = format!("0.{}", "1".repeat(10_000));
    assert!(Money::parse(&long_fraction, usd()).is_err());
}

#[test]
fn allocation_remainder_is_deterministic_and_complete() {
    // Every split of small amounts into small parts sums back and
    // shares differ by at most one minor unit.
    for minor in -50_i64..=50 {
        for parts in 1_u32..=7 {
            let shares = Money::from_minor(minor, usd()).split(parts).unwrap();
            assert_eq!(shares.iter().map(Money::minor).sum::<i64>(), minor);
            let max = shares.iter().map(Money::minor).max().unwrap();
            let min = shares.iter().map(Money::minor).min().unwrap();
            assert!(max - min <= 1, "{minor} into {parts}: {shares:?}");
        }
    }
    // Weighted allocations sum back for awkward ratios.
    for minor in [1_i64, 7, 100, 101, 999_999, -101] {
        let shares = Money::from_minor(minor, usd())
            .allocate(&[1, 2, 3, 0, 97])
            .unwrap();
        assert_eq!(shares.iter().map(Money::minor).sum::<i64>(), minor);
        assert_eq!(shares[3].minor(), 0);
    }
    // A huge ratio does not overflow the share math.
    let shares = Money::from_minor(i64::MAX, usd())
        .allocate(&[u64::MAX, 1])
        .unwrap();
    assert_eq!(shares.iter().map(Money::minor).sum::<i64>(), i64::MAX);
}

#[test]
fn conversion_overflow_is_refused() {
    let rate = ExchangeRate::from_decimal_str(usd(), jpy(), "150").unwrap();
    let huge = Money::from_minor(i64::MAX, usd());
    assert_eq!(
        rate.convert(&huge, RoundingMode::HalfUp),
        Err(MoneyError::Overflow)
    );
    // Converting in the wrong direction names the mismatch.
    let yen = Money::from_minor(500, jpy());
    assert!(matches!(
        rate.convert(&yen, RoundingMode::HalfUp),
        Err(MoneyError::CurrencyMismatch { .. })
    ));
}

#[test]
fn rounding_modes_at_exact_halves() {
    // 2.5 and 3.5 minor units through divide, both signs.
    let cases = [
        (5_i64, RoundingMode::HalfUp, 3_i64),
        (5, RoundingMode::HalfDown, 2),
        (5, RoundingMode::HalfEven, 2),
        (7, RoundingMode::HalfEven, 4),
        (-5, RoundingMode::HalfUp, -3),
        (-5, RoundingMode::HalfDown, -2),
        (-5, RoundingMode::HalfEven, -2),
        (-7, RoundingMode::HalfEven, -4),
    ];
    for (minor, mode, expected) in cases {
        assert_eq!(
            Money::from_minor(minor, usd())
                .divide_int(2, mode)
                .unwrap()
                .minor(),
            expected,
            "{minor} {mode:?}"
        );
    }
}
