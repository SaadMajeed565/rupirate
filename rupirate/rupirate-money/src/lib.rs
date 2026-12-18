//! Money — currency-safe amounts for Laravel Rust.
//!
//! The framework ships an exact `Decimal` primitive and nothing
//! above it: no currency type, no ISO subunit table, no
//! formatting, no allocation. This package is that layer, in the
//! shape of `akaunting/laravel-money` and `brick/money` rebuilt
//! natively, without upstream's float-based amounts.
//!
//! One concept per type: [`Money`] is the amount, integer minor
//! units in one [`Currency`]; [`Currencies`] is the ISO table;
//! [`ExchangeRates`] converts between currencies at exact
//! rational rates you supply; [`MoneyFormatter`] is display;
//! [`MoneyRule`] is the validation rule; [`MoneyCast`] is the
//! storage pair. Arithmetic is overflow-checked, currency
//! mismatches are refused, and every rounding names its
//! [`RoundingMode`]. No float ever enters an amount path.

pub mod cast;
pub mod config;
pub mod currency;
pub mod error;
pub mod exchange;
pub mod formatter;
pub mod money;
pub mod provider;
pub mod rounding;
pub mod rule;

pub use cast::MoneyCast;
pub use config::MoneyConfig;
pub use currency::{Currencies, Currency, MAX_EXPONENT};
pub use error::MoneyError;
pub use exchange::{ExchangeRate, ExchangeRates};
pub use formatter::{MoneyFormatter, NegativeStyle};
pub use money::Money;
pub use provider::MoneyServiceProvider;
pub use rounding::RoundingMode;
pub use rule::MoneyRule;
