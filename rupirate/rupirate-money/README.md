# rupirate-money

Currency-safe money for Laravel Rust: integer minor units, checked arithmetic, allocation, exact exchange rates, and formatting.

Laravel Rust ships an exact `Decimal` primitive and nothing above it: no currency type, no ISO subunit table, no formatting, no allocation. This package is that layer. It is inspired by `akaunting/laravel-money` and `brick/money` for Laravel PHP, rebuilt natively in Rust without float-based amounts. It is not affiliated with Akaunting, Brick, or Laravel.

## Features

- A `Money` type in integer minor units: `1999` USD is $19.99, `500` JPY is ¥500, `1234` KWD is 1.234 dinars, with the exponent read from a built-in ISO 4217 table.
- Overflow-checked arithmetic that refuses currency mismatches, plus ratio math (tax, percentages) with an explicit `RoundingMode` at every call site. No float ever enters an amount path.
- `split` and weighted `allocate` whose shares always sum back to the whole, remainder units assigned deterministically.
- Exact rational `ExchangeRates` you supply: decimal-text rates, subunit-aware conversion, exact inverses, and a missing rate is an error, never a guessed 1.0.
- Strict parsing that refuses exponents, grouping separators, locale commas, and excess precision instead of guessing.
- A `MoneyRule` validation rule with bounds, a `MoneyCast` storage pair for integer and code columns, serde as `{"amount_minor": 1999, "currency": "USD"}`, and an exact bridge to the framework `Decimal`.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["money"] }
```

```bash
# Or with cargo:
cargo add rupirate --features money
```

Examples use the facade paths (`rupirate::money::`). If you installed the crate directly, use `rupirate_money::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-money = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-money = { path = "../rupirate-money" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::money::MoneyServiceProvider);
})
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

Parse an amount, add tax, split the bill:

```rust
use rupirate::money::{Currency, Money, MoneyFormatter, RoundingMode};

let usd = Currency::from_code("USD")?;
let price = Money::parse("19.99", usd.clone())?;
let tax = price.multiply_ratio(825, 10_000, RoundingMode::HalfUp)?;
let total = price.add(&tax)?;
let shares = total.split(3)?;

assert_eq!(MoneyFormatter::new().format(&total), "$21.64");
assert_eq!(shares.iter().map(Money::minor).sum::<i64>(), total.minor());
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
- The built-in table covers the common ISO 4217 currencies. Define the rest, or non-ISO units, with `Currency::custom`.

## License

MIT
