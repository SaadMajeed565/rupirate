# rupirate-money

[![crates.io](https://img.shields.io/crates/v/rupirate-money.svg)](https://crates.io/crates/rupirate-money)
[![downloads](https://img.shields.io/crates/d/rupirate-money.svg)](https://crates.io/crates/rupirate-money)
[![license](https://img.shields.io/crates/l/rupirate-money.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-money/LICENSE)
[![docs.rs](https://docs.rs/rupirate-money/badge.svg)](https://docs.rs/rupirate-money)

Currency-safe money for Laravel Rust: integer minor units, checked arithmetic, allocation, exact exchange rates, and formatting. Amounts are exact integers in one currency, never floats, so a price, its tax, and its split shares always add back up to the cent.

## Features

- A `Money` type in integer minor units: `1999` USD is $19.99, `500` JPY is ¥500, `1234` KWD is 1.234 dinars, with the exponent read from a built-in table of 64 ISO 4217 currencies.
- Overflow-checked arithmetic that refuses currency mismatches, plus ratio math (tax, percentages) with an explicit `RoundingMode` at every call site. No float ever enters an amount path.
- `split` and weighted `allocate` whose shares always sum back to the whole, remainder units assigned deterministically.
- Exact rational `ExchangeRates` you supply: decimal-text rates, subunit-aware conversion, exact inverses, and a missing rate is an error, never a guessed 1.0.
- Strict parsing that refuses exponents, grouping separators, locale commas, and excess precision instead of guessing.
- A `MoneyRule` validation rule with bounds, a `MoneyCast` storage pair for integer and code columns, serde as `{"amount_minor": 1999, "currency": "USD"}`, and an exact bridge to the framework `Decimal`.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["money"] }
```

```bash
# Or with cargo:
cargo add rupirate --features money
```

Examples use the facade paths (`rupirate::money::`). If you installed the crate directly, use `rupirate_money::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-money = "0.1.1"
```

Register the provider:

```rust
use laravel::Application;
use rupirate::money::MoneyServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(MoneyServiceProvider);
});
```

The provider registers the configuration so `MoneyRule::default_currency()` can read `MONEY_DEFAULT_CURRENCY`. Amounts, arithmetic, and formatting work without it. No migration is needed.

## Quick Start

Parse an amount, add 8.25% tax, split the bill three ways:

```rust
use rupirate::money::{Currency, Money, MoneyError, MoneyFormatter, RoundingMode};

fn checkout() -> Result<Vec<Money>, MoneyError> {
    let usd = Currency::from_code("USD")?;
    let price = Money::parse("19.99", usd)?;
    let tax = price.multiply_ratio(825, 10_000, RoundingMode::HalfUp)?;
    let total = price.add(&tax)?;
    let shares = total.split(3)?;

    assert_eq!(MoneyFormatter::new().format(&total), "$21.64");
    assert_eq!(shares.iter().map(Money::minor).sum::<i64>(), total.minor());
    Ok(shares)
}
```

Require a positive USD amount on a checkout form:

```rust
use laravel::validation::Validate;
use rupirate::money::{Currency, MoneyRule};

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct Checkout {
    #[validate(required, MoneyRule::new(Currency::from_code("USD").unwrap()))]
    amount: String,
}
```

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `MONEY_DEFAULT_CURRENCY` | _(empty)_ | ISO 4217 code `MoneyRule::default_currency()` uses; empty makes such a rule reject everything |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-money/DOCUMENTATION.md) for the full guide: currencies, arithmetic, allocation, exchange rates, formatting, the validation rule, and storage.

## Limitations

- Amounts are signed 64-bit minor units. That covers about 92 quadrillion dollars, and anything past it is a checked overflow error, never a wrap.
- Exchange rates are yours to supply. The package never fetches a rate, so conversions are reproducible but only as fresh as your rates.
- The built-in table holds 64 ISO 4217 currencies, listed in the guide. It is not the full ISO 4217 list. Define any other currency, or a non-ISO unit, with `Currency::custom`.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-money/LICENSE).
