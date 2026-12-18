use rupirate_money::{
    Currencies, Currency, ExchangeRate, ExchangeRates, Money, MoneyCast, MoneyError,
    MoneyFormatter, MoneyRule, RoundingMode,
};

fn usd() -> Currency {
    Currency::from_code("USD").unwrap()
}
fn eur() -> Currency {
    Currency::from_code("eur").unwrap()
}
fn jpy() -> Currency {
    Currency::from_code("JPY").unwrap()
}
fn kwd() -> Currency {
    Currency::from_code("KWD").unwrap()
}

#[test]
fn parses_and_formats_by_subunit() {
    let price = Money::parse("19.99", usd()).unwrap();
    assert_eq!(price.minor(), 1999);
    assert_eq!(price.to_plain_string(), "19.99");
    assert_eq!(price.to_string(), "19.99 USD");
    assert_eq!(MoneyFormatter::new().format(&price), "$19.99");

    let yen = Money::parse("500", jpy()).unwrap();
    assert_eq!(yen.minor(), 500);
    assert_eq!(yen.to_plain_string(), "500");
    assert_eq!(MoneyFormatter::new().format(&yen), "¥500");

    let dinar = Money::parse("1.234", kwd()).unwrap();
    assert_eq!(dinar.minor(), 1234);
    assert_eq!(dinar.to_plain_string(), "1.234");

    assert_eq!(
        Money::parse("0.05", usd()).unwrap().to_plain_string(),
        "0.05"
    );
    assert_eq!(Money::parse("-0.00", usd()).unwrap().minor(), 0);
    assert!(!Money::parse("-0.00", usd()).unwrap().is_negative());
    assert_eq!(Money::parse(" 12.3 ", usd()).unwrap().minor(), 1230);
}

#[test]
fn formatter_options() {
    let amount = Money::from_minor(123_456_789, usd());
    assert_eq!(MoneyFormatter::new().format(&amount), "$1,234,567.89");
    assert_eq!(
        MoneyFormatter::new().with_code().format(&amount),
        "1,234,567.89 USD"
    );
    assert_eq!(
        MoneyFormatter::new().without_grouping().format(&amount),
        "$1234567.89"
    );
    assert_eq!(
        MoneyFormatter::new().separators('.', ',').format(&amount),
        "$1.234.567,89"
    );
    let negative = Money::from_minor(-1999, usd());
    assert_eq!(MoneyFormatter::new().format(&negative), "-$19.99");
    assert_eq!(
        MoneyFormatter::new().accounting().format(&negative),
        "($19.99)"
    );
}

#[test]
fn arithmetic_is_checked_and_currency_safe() {
    let a = Money::parse("19.99", usd()).unwrap();
    let b = Money::parse("0.01", usd()).unwrap();
    assert_eq!(a.add(&b).unwrap().minor(), 2000);
    assert_eq!(a.subtract(&b).unwrap().minor(), 1998);
    assert_eq!(a.multiply_int(3).unwrap().minor(), 5997);
    assert_eq!(a.negate().unwrap().minor(), -1999);
    assert_eq!(a.negate().unwrap().abs().unwrap().minor(), 1999);

    let euros = Money::parse("19.99", eur()).unwrap();
    assert!(matches!(
        a.add(&euros),
        Err(MoneyError::CurrencyMismatch { .. })
    ));
    assert!(a.compare(&euros).is_err());
    assert_eq!(a.compare(&b).unwrap(), std::cmp::Ordering::Greater);

    let huge = Money::from_minor(i64::MAX, usd());
    assert_eq!(huge.add(&b), Err(MoneyError::Overflow));
    assert_eq!(huge.multiply_int(2), Err(MoneyError::Overflow));
    let min = Money::from_minor(i64::MIN, usd());
    assert_eq!(min.negate(), Err(MoneyError::Overflow));
    assert_eq!(min.abs(), Err(MoneyError::Overflow));
    assert_eq!(min.to_plain_string(), "-92233720368547758.08");
}

#[test]
fn ratio_math_rounds_explicitly() {
    let hundred = Money::parse("100.00", usd()).unwrap();
    // 8.25% tax, exact ratio, no float.
    assert_eq!(
        hundred
            .multiply_ratio(825, 10_000, RoundingMode::HalfUp)
            .unwrap()
            .minor(),
        825
    );
    let nickel = Money::from_minor(5, usd());
    assert_eq!(
        nickel.divide_int(2, RoundingMode::HalfUp).unwrap().minor(),
        3
    );
    assert_eq!(
        nickel
            .divide_int(2, RoundingMode::HalfEven)
            .unwrap()
            .minor(),
        2
    );
    assert_eq!(nickel.divide_int(2, RoundingMode::Down).unwrap().minor(), 2);
    assert_eq!(nickel.divide_int(2, RoundingMode::Up).unwrap().minor(), 3);
    let negative = Money::from_minor(-5, usd());
    assert_eq!(
        negative
            .divide_int(2, RoundingMode::HalfUp)
            .unwrap()
            .minor(),
        -3
    );
    assert_eq!(
        negative
            .divide_int(2, RoundingMode::Ceiling)
            .unwrap()
            .minor(),
        -2
    );
    assert_eq!(
        negative.divide_int(2, RoundingMode::Floor).unwrap().minor(),
        -3
    );
    assert_eq!(
        hundred.divide_int(0, RoundingMode::HalfUp),
        Err(MoneyError::DivisionByZero)
    );
}

#[test]
fn allocation_sums_back_exactly() {
    let total = Money::from_minor(100, usd());
    let shares = total.split(3).unwrap();
    assert_eq!(
        shares.iter().map(Money::minor).collect::<Vec<_>>(),
        vec![34, 33, 33]
    );
    let shares = total.allocate(&[70, 30]).unwrap();
    assert_eq!(
        shares.iter().map(Money::minor).collect::<Vec<_>>(),
        vec![70, 30]
    );
    // Largest remainder wins the leftover unit.
    let shares = Money::from_minor(101, usd()).allocate(&[1, 1, 1]).unwrap();
    assert_eq!(shares.iter().map(Money::minor).sum::<i64>(), 101);
    assert_eq!(shares[0].minor(), 34);
    // Zero ratio gets exactly zero, never a remainder unit.
    let shares = Money::from_minor(101, usd()).allocate(&[1, 0, 1]).unwrap();
    assert_eq!(
        shares.iter().map(Money::minor).collect::<Vec<_>>(),
        vec![51, 0, 50]
    );
    // Negative amounts keep the sign on every share and sum back.
    let shares = Money::from_minor(-100, usd()).split(3).unwrap();
    assert_eq!(shares.iter().map(Money::minor).sum::<i64>(), -100);
    assert!(shares.iter().all(|s| s.is_negative()));
    assert_eq!(total.split(0), Err(MoneyError::InvalidAllocation));
    assert_eq!(total.allocate(&[]), Err(MoneyError::InvalidAllocation));
    assert_eq!(total.allocate(&[0, 0]), Err(MoneyError::InvalidAllocation));
}

#[test]
fn exchange_conversion_is_exact() {
    let mut rates = ExchangeRates::new();
    rates.add(ExchangeRate::from_decimal_str(usd(), eur(), "0.92").unwrap());
    let dollars = Money::parse("100.00", usd()).unwrap();
    let euros = rates
        .convert(&dollars, eur(), RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(euros.minor(), 9200);
    // The exact inverse is used when only one direction is registered.
    let back = rates.convert(&euros, usd(), RoundingMode::HalfUp).unwrap();
    assert_eq!(back.minor(), 10_000);
    // Same currency needs no rate.
    assert_eq!(
        rates
            .convert(&dollars, usd(), RoundingMode::HalfUp)
            .unwrap(),
        dollars
    );
    // Missing pair is an error, never a guessed 1.0.
    assert!(matches!(
        rates.convert(&dollars, jpy(), RoundingMode::HalfUp),
        Err(MoneyError::MissingRate { .. })
    ));
    // Subunit exponents are part of the math: USD to JPY.
    let rate = ExchangeRate::from_decimal_str(usd(), jpy(), "150").unwrap();
    assert_eq!(
        rate.convert(&dollars, RoundingMode::HalfUp)
            .unwrap()
            .minor(),
        15_000
    );
    // And into a three-decimal currency.
    let rate = ExchangeRate::from_decimal_str(usd(), kwd(), "0.31").unwrap();
    assert_eq!(
        rate.convert(&dollars, RoundingMode::HalfUp)
            .unwrap()
            .minor(),
        31_000
    );
    assert!(ExchangeRate::from_decimal_str(usd(), eur(), "0").is_err());
    assert!(ExchangeRate::from_decimal_str(usd(), eur(), "-0.92").is_err());
    assert!(ExchangeRate::from_decimal_str(usd(), eur(), "9.2e-1").is_err());
    assert!(ExchangeRate::new(usd(), eur(), 0, 1).is_err());
}

#[test]
fn decimal_bridge_is_exact() {
    let amount = Money::parse("19.99", usd()).unwrap();
    assert_eq!(amount.to_decimal().to_string(), "19.99");
    let decimal: laravel::numeric::Decimal = "19.99".parse().unwrap();
    assert_eq!(Money::from_decimal(&decimal, usd()).unwrap(), amount);
    let too_precise: laravel::numeric::Decimal = "19.999".parse().unwrap();
    assert_eq!(
        Money::from_decimal(&too_precise, usd()),
        Err(MoneyError::ExcessPrecision)
    );
    let yen: laravel::numeric::Decimal = "500".parse().unwrap();
    assert_eq!(Money::from_decimal(&yen, jpy()).unwrap().minor(), 500);
}

#[test]
fn storage_cast_and_serde() {
    let amount = Money::parse("19.99", usd()).unwrap();
    let (minor, code) = MoneyCast::to_storage(&amount);
    assert_eq!((minor, code.as_str()), (1999, "USD"));
    assert_eq!(MoneyCast::from_storage(minor, &code).unwrap(), amount);
    assert!(MoneyCast::from_storage(1999, "XXX").is_err());

    let json = serde_json::to_string(&amount).unwrap();
    assert_eq!(json, r#"{"amount_minor":1999,"currency":"USD"}"#);
    let back: Money = serde_json::from_str(&json).unwrap();
    assert_eq!(back, amount);
    // A bare number carries no currency and is refused.
    assert!(serde_json::from_str::<Money>("1999").is_err());
    assert!(serde_json::from_str::<Money>(r#"{"amount_minor":1,"currency":"XXX"}"#).is_err());
    assert!(serde_json::from_str::<Money>(r#"{"amount_minor":1.5,"currency":"USD"}"#).is_err());
}

#[test]
fn rule_checks_bounds_and_sign() {
    let rule = MoneyRule::new(usd())
        .min(Money::parse("0.01", usd()).unwrap())
        .max(Money::parse("100.00", usd()).unwrap());
    assert!(rule.check("19.99", None).is_ok());
    assert!(rule.check("0.00", None).is_err());
    assert!(rule.check("-5.00", None).is_err());
    assert!(rule.check("100.01", None).is_err());
    assert!(rule.check("1e2", None).is_err());
    let refund = MoneyRule::new(usd()).allow_negative().allow_zero();
    assert!(refund.check("-5.00", None).is_ok());
    assert!(refund.check("0", None).is_ok());
    let defaulted = MoneyRule::default_currency();
    assert!(defaulted.check("1.00", Some(usd())).is_ok());
    assert!(defaulted.check("1.00", None).is_err());
}

#[test]
fn currency_table_and_custom() {
    assert!(Currencies::all().len() >= 60);
    assert!(Currencies::knows("pkr"));
    assert_eq!(jpy().exponent(), 0);
    assert_eq!(kwd().exponent(), 3);
    assert_eq!(usd().subunit_factor(), 100);
    assert!(Currency::from_code("XXX").is_err());

    let points = Currency::custom("PTS", 0, "pts").unwrap();
    assert_eq!(Money::parse("42", points).unwrap().minor(), 42);
    assert!(Currency::custom("P", 0, "p").is_err());
    assert!(Currency::custom("PTS", 7, "p").is_err());
    assert!(Currency::custom("PTS", 0, "").is_err());
    // A custom USD with the wrong exponent never combines with real USD.
    let fake = Currency::custom("USD", 3, "$").unwrap();
    let real = Money::from_minor(100, usd());
    let fake_amount = Money::from_minor(100, fake);
    assert!(real.add(&fake_amount).is_err());
}

#[test]
fn sum_requires_one_currency() {
    let amounts = vec![
        Money::parse("1.00", usd()).unwrap(),
        Money::parse("2.50", usd()).unwrap(),
    ];
    assert_eq!(Money::sum(amounts, usd()).unwrap().minor(), 350);
    assert_eq!(Money::sum([], usd()).unwrap().minor(), 0);
    let mixed = vec![Money::parse("1.00", eur()).unwrap()];
    assert!(Money::sum(mixed, usd()).is_err());
}

/// The running example: a checkout amount in USD.
#[derive(serde::Deserialize, laravel::validation::Validate)]
#[validate(anyone)]
struct Checkout {
    #[validate(required, MoneyRule::new(Currency::from_code("USD").unwrap()))]
    amount: String,
}

async fn checkout(input: laravel::validation::ValidRequest<Checkout>) -> laravel::http::Response {
    let amount = Money::parse(&input.amount, usd()).unwrap();
    laravel::http::Response::new(amount.minor().to_string())
}

fn create_app() -> laravel::Application {
    use laravel::routing::Router;
    laravel::Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_env("MONEY_DEFAULT_CURRENCY", "USD")
        .with_providers(|providers| {
            providers.add(rupirate_money::MoneyServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|routes: &mut Router| {
                routes.post("/checkout", checkout);
            });
        })
        .create()
}

#[laravel::test(app = create_app)]
async fn rule_runs_in_the_validation_pipeline(app: laravel::Application) {
    use laravel::testing::MakesHttpRequests;
    let ok = app.post("/checkout").form([("amount", "19.99")]).await;
    ok.assert_ok();
    assert_eq!(ok.text(), "1999");

    // Excess precision, exponents, and negatives do not pass.
    for bad in ["19.999", "1e2", "-5.00", "0.00", "1,000.00"] {
        app.post("/checkout")
            .from("/checkout")
            .form([("amount", bad)])
            .await
            .assert_redirect_back_with_errors(&["amount"]);
    }
}
