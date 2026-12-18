//! Errors returned by the money package.

use std::fmt;

/// Why a money operation was refused.
///
/// Every variant is a refusal, never a silent correction: a currency
/// mismatch, an overflow, or an amount with more precision than the
/// currency holds is reported to the caller instead of being rounded
/// or wrapped behind its back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoneyError {
    /// The currency code is not in the built-in ISO 4217 table and
    /// was not defined with `Currency::custom`.
    UnknownCurrency(String),
    /// A custom currency definition was invalid (bad code, exponent
    /// above 6, or an empty or overlong symbol).
    InvalidCurrency(&'static str),
    /// Two amounts in different currencies were combined. Convert
    /// one of them through `ExchangeRates` first.
    CurrencyMismatch { left: String, right: String },
    /// The result does not fit in signed 64-bit minor units.
    Overflow,
    /// The text is not a strict decimal amount. Exponents, grouping
    /// separators, locale decimal commas, and stray characters are
    /// all refused here; see `Money::parse`.
    InvalidAmount,
    /// The amount carries more fractional digits than the currency
    /// holds (for example `1.001` in USD). Use
    /// `Money::parse_rounded` with an explicit rounding mode if
    /// rounding is what you mean.
    ExcessPrecision,
    /// An allocation was asked for with no ratios, a zero total
    /// ratio, or a split into zero parts.
    InvalidAllocation,
    /// An exchange rate was zero, negative, malformed, or missing
    /// for the requested currency pair.
    InvalidRate,
    /// No exchange rate is registered for the requested pair.
    MissingRate { from: String, to: String },
    /// Division by zero.
    DivisionByZero,
}

impl fmt::Display for MoneyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCurrency(code) => write!(f, "unknown currency code `{code}`"),
            Self::InvalidCurrency(why) => write!(f, "invalid currency definition: {why}"),
            Self::CurrencyMismatch { left, right } => {
                write!(
                    f,
                    "currency mismatch: {left} and {right} cannot be combined"
                )
            }
            Self::Overflow => write!(f, "money amount overflowed 64-bit minor units"),
            Self::InvalidAmount => write!(f, "invalid money amount"),
            Self::ExcessPrecision => {
                write!(
                    f,
                    "amount has more fractional digits than the currency holds"
                )
            }
            Self::InvalidAllocation => write!(f, "invalid allocation ratios"),
            Self::InvalidRate => write!(f, "invalid exchange rate"),
            Self::MissingRate { from, to } => {
                write!(f, "no exchange rate registered for {from} to {to}")
            }
            Self::DivisionByZero => write!(f, "division by zero"),
        }
    }
}

impl std::error::Error for MoneyError {}
