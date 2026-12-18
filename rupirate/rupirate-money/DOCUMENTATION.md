# rupirate-money

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Currencies](#currencies)
- [Parsing Amounts](#parsing-amounts)
- [Arithmetic](#arithmetic)
- [Rounding](#rounding)
- [Splitting and Allocating](#splitting-and-allocating)
- [Exchange Rates](#exchange-rates)
- [Formatting](#formatting)
- [Validation](#validation)
- [Storage](#storage)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Laravel Rust ships an exact `Decimal` primitive and nothing above it: no currency type, no ISO subunit table, no formatting, no allocation. This package is that layer. It is inspired by `akaunting/laravel-money` and `brick/money` for Laravel PHP, rebuilt natively in Rust without float-based amounts. It is not affiliated with Akaunting, Brick, or Laravel.

The package is one type per concept:

- `Money` is the amount: signed 64-bit integer minor units in one currency.
- `Currency` and `Currencies` are the ISO 4217 code, subunit exponent, and symbol, plus the built-in table.
- `ExchangeRate` and `ExchangeRates` convert between currencies at exact rational rates you supply.
- `MoneyFormatter` is display: symbol or code, grouping, separators, negative style.
- `MoneyRule` is the framework validation rule, with bounds.
- `MoneyCast` is the storage pair: minor units and currency code.

No float ever enters an amount path. Parsing is strict decimal text, arithmetic is checked integer math, and every operation that can produce a fraction of a minor unit takes an explicit `RoundingMode`.

The running example is a checkout: a USD price, 8.25% tax, a total split three ways.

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

The provider registers the configuration so `MoneyRule::default_currency()` can read `MONEY_DEFAULT_CURRENCY`. Amounts, arithmetic, and formatting work without it.

## Getting Started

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

Minor units are the storage and arithmetic form: `price.minor()` is `1999`. That is the same convention rupirate-cashier uses for Stripe amounts, so a cashier total becomes a `Money` with `Money::from_minor(total, currency)` and no conversion.

## Currencies

`src/currency.rs` holds the currency table. The subunit exponent is the point: USD holds 2 fractional digits, JPY holds 0, KWD holds 3, and every parse, format, and conversion reads it from here instead of assuming cents.

```rust
use rupirate::money::{Currencies, Currency};

let yen = Currency::from_code("JPY")?;
assert_eq!(yen.exponent(), 0);
assert_eq!(yen.subunit_factor(), 1);

let dinar = Currency::from_code("kwd")?;
assert_eq!(dinar.exponent(), 3);

assert!(Currencies::knows("PKR"));
let all = Currencies::all();
```

Codes are case-insensitive. An unknown code is an error, never a guessed exponent. For a code the table does not carry, or a non-ISO unit such as loyalty points, define it:

```rust
let points = Currency::custom("PTS", 0, "pts")?;
```

Two currencies are equal only when code and exponent both match, so a custom `USD` with the wrong exponent can never silently combine with real dollars.

## Parsing Amounts

`src/money.rs` parses strict decimal text: an optional minus sign, digits, and optionally one decimal point with at most the currency's exponent of fractional digits.

```rust
let price = Money::parse("19.99", usd.clone())?;
let yen = Money::parse("500", Currency::from_code("JPY")?)?;
```

This is the hostile-input boundary, so it refuses what a lenient parser would guess at: exponents (`1e3`), grouping separators (`1,000.00`), locale decimal commas (`1,99`), a leading `+`, `.5`, `5.`, embedded spaces, and non-ASCII digits. Negative zero parses to plain zero.

Excess precision is refused, not rounded. `Money::parse("1.001", usd)` is an error. When rounding is what you mean, name the mode:

```rust
let rounded = Money::parse_rounded("1.005", usd, RoundingMode::HalfUp)?;
assert_eq!(rounded.minor(), 101);
```

## Arithmetic

```rust
let total = price.add(&tax)?;
let change = total.subtract(&Money::parse("20.00", usd.clone())?)?;
let triple = price.multiply_int(3)?;
let refund = total.negate()?;
```

Addition, subtraction, and comparison require the same currency. Combining USD with EUR is a `CurrencyMismatch` error; convert one side through exchange rates first. Every operation is overflow-checked against signed 64-bit minor units, including negating the single unrepresentable value.

Percentages and tax rates are exact ratios, never floats:

```rust
let tax = price.multiply_ratio(825, 10_000, RoundingMode::HalfUp)?;
let third = total.divide_int(3, RoundingMode::HalfUp)?;
```

Plain division loses the remainder. For splitting a bill so the parts sum back to the whole, use `split` or `allocate`.

`Money::sum(amounts, currency)` totals an iterator and refuses a mixed-currency amount inside it.

## Rounding

Every operation that can produce a fraction of a minor unit takes a `RoundingMode`. There is no package-wide default hidden inside arithmetic, so a tax calculation and a discount can round differently on purpose.

| Mode | Meaning |
|---|---|
| `HalfUp` | Half away from zero: 2.5 to 3, -2.5 to -3 |
| `HalfEven` | Half to the even neighbour: 2.5 to 2, 3.5 to 4 |
| `HalfDown` | Half toward zero: 2.5 to 2, -2.5 to -2 |
| `Up` | Always away from zero when a fraction exists |
| `Down` | Always toward zero |
| `Ceiling` | Toward positive infinity |
| `Floor` | Toward negative infinity |

## Splitting and Allocating

`src/money.rs` splits so the shares sum back to exactly the whole:

```rust
let shares = Money::from_minor(100, usd.clone()).split(3)?;
// 34, 33, 33 minor units
```

The indivisible remainder units go one each to the first shares, so shares differ by at most one minor unit. Weighted allocation floors each share by magnitude and gives the leftover units to the largest fractional remainders, earliest first on ties:

```rust
let shares = total.allocate(&[70, 30])?;
```

A zero ratio receives exactly zero and never a remainder unit. Negative amounts split by magnitude and keep their sign on every share. Splitting into zero parts, or allocating with no ratios or all-zero ratios, is an error.

## Exchange Rates

`src/exchange.rs` converts at exact rational rates you supply. The package never fetches a rate from the network, so a conversion is reproducible and testable.

```rust
use rupirate::money::{ExchangeRate, ExchangeRates};

let eur = Currency::from_code("EUR")?;
let mut rates = ExchangeRates::new();
rates.add(ExchangeRate::from_decimal_str(usd.clone(), eur.clone(), "0.92")?);

let euros = rates.convert(&total, eur, RoundingMode::HalfUp)?;
```

Rate text is strict decimal: digits with at most one point, no sign, no exponent, at most 18 significant digits. A zero or negative rate is refused. `ExchangeRate::new(from, to, numerator, denominator)` builds a rate from an exact ratio directly.

The subunit exponents of both currencies are part of the math, so converting into JPY or KWD needs no caller adjustment. When only the inverse direction is registered it is used exactly, because the inverse of a rational is exact. A pair with no registered rate is a `MissingRate` error, never a guessed 1.0. Converting into the amount's own currency returns it unchanged and needs no rate.

> [!WARNING]
> A rate is only as fresh as the value you registered. Refresh rates from your provider on your own schedule, and record the rate used alongside any converted amount you store.

## Formatting

`src/formatter.rs` is display only. Its output is never parsed back by this package.

```rust
assert_eq!(MoneyFormatter::new().format(&total), "$21.64");
assert_eq!(MoneyFormatter::new().with_code().format(&total), "21.64 USD");
assert_eq!(MoneyFormatter::new().without_grouping().format(&total), "$21.64");
```

The defaults are the common English form: symbol prefix, comma grouping, dot decimal separator, leading minus. Locales that group with dots and separate decimals with commas set the separators; the package does not guess a locale:

```rust
let continental = MoneyFormatter::new().separators('.', ',');
```

`accounting()` shows negatives in parentheses. Fractional digits always match the currency exponent: JPY shows no decimal part, KWD shows three digits.

For machine forms, use `to_plain_string()` (`19.99`, `500`, `1.234`) or the minor units. `Display` gives the plain amount plus code, such as `19.99 USD`.

## Validation

`src/rule.rs` is the framework validation rule:

```rust
use laravel::validation::Validate;
use rupirate::money::{Currency, Money, MoneyRule};

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct Checkout {
    #[validate(required, MoneyRule::new(Currency::from_code("USD").unwrap())
        .min(Money::parse("0.01", Currency::from_code("USD").unwrap()).unwrap())
        .max(Money::parse("10000.00", Currency::from_code("USD").unwrap()).unwrap()))]
    amount: String,
}
```

The submitted value must be text. A JSON number is rejected: it has already passed through a float on somebody's side, and accepting it would store a different amount from the one the user typed. The text goes through `Money::parse`, so exponents, grouping separators, and excess precision fail validation.

Negative amounts and zero are refused until allowed with `allow_negative()` and `allow_zero()`, for refunds and adjustments. `MoneyRule::default_currency()` reads `MONEY_DEFAULT_CURRENCY`; with no default configured it rejects everything rather than guessing.

## Storage

`src/cast.rs` is the storage pair: minor units in an integer column, the ISO code in a text column. That matches the framework's embedded-value support, which stores a value object across columns such as `total_amount` and `total_currency`.

```rust
use rupirate::money::MoneyCast;

let (minor, code) = MoneyCast::to_storage(&total);
let back = MoneyCast::from_storage(minor, &code)?;
```

An unknown stored code is rejected rather than silently trusted. Custom currencies read back through `MoneyCast::from_storage_with`, which checks the stored code against the currency you name.

> [!WARNING]
> Store minor units in an integer column. A float column, or a decimal string a later edit can re-round, is how exact amounts quietly change.

For JSON boundaries, `Money` serializes as an object and deserializes by validating both parts:

```json
{"amount_minor": 1999, "currency": "USD"}
```

A bare number is refused: it carries no currency, and guessing one is how amounts change meaning between services.

The bridge to framework code that already speaks `Decimal` is exact text, never a float: `to_decimal()` renders `19.99`, and `Money::from_decimal` refuses excess precision instead of accepting a silent rounding.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `MONEY_DEFAULT_CURRENCY` | _(empty)_ | ISO 4217 code `MoneyRule::default_currency()` uses; empty makes such a rule reject everything |

An unknown code fails the boot with a clear message instead of quietly rejecting every amount.

## Limitations

- Amounts are signed 64-bit minor units. That covers about 92 quadrillion dollars, and anything past it is a checked overflow error, never a wrap.
- Exchange rates are yours to supply. The package never fetches a rate, so conversions are reproducible but only as fresh as your rates.
- The built-in table covers the common ISO 4217 currencies. Define the rest, or non-ISO units, with `Currency::custom`. Custom currencies do not deserialize from JSON, since a bare code cannot carry a custom exponent; read them through `MoneyCast::from_storage_with`.
- Formatting is display only, with separators you choose. There is no locale database and no formatted-output parser.

## License

MIT
