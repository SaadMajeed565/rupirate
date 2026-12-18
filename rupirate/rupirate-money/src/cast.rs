//! Storing money: the model cast, adapted to Rust.
//!
//! Laravel Rust models hold typed columns, and the framework's
//! embedded-value support stores a value object across columns
//! such as `total_amount` and `total_currency`. The cast here is
//! that pair: minor units in an integer column, the ISO code in a
//! text column. Storing minor units (never a float column, never
//! a decimal string a later edit can re-round) is what keeps the
//! stored amount exact.
//!
//! For JSON boundaries, [`Money`] serializes as an object,
//! `{"amount_minor": 1999, "currency": "USD"}`, and deserializes
//! by validating both parts. A bare number is refused on purpose:
//! it carries no currency, and guessing one is how amounts change
//! meaning between services.

use crate::currency::Currency;
use crate::error::MoneyError;
use crate::money::Money;

/// The storage side of the cast: a `(minor units, currency code)`
/// pair in and out. Kept as its own concept so the rule "what we
/// store" has one home.
pub struct MoneyCast;

impl MoneyCast {
    /// The pair to store: minor units for the integer column, the
    /// ISO code for the text column.
    #[must_use]
    pub fn to_storage(amount: &Money) -> (i64, String) {
        (amount.minor(), amount.currency().code().to_string())
    }

    /// Read a stored pair back. An unknown currency code means the
    /// column was written outside this package (or the currency
    /// needs [`Currency::custom`] and
    /// [`MoneyCast::from_storage_with`]); it is rejected rather
    /// than silently trusted.
    ///
    /// # Errors
    ///
    /// [`MoneyError::UnknownCurrency`].
    pub fn from_storage(minor: i64, code: &str) -> Result<Money, MoneyError> {
        Ok(Money::from_minor(minor, Currency::from_code(code)?))
    }

    /// Read a stored pair back in a known currency, for custom
    /// currencies the built-in table does not carry. The stored
    /// code must match the currency's code.
    ///
    /// # Errors
    ///
    /// [`MoneyError::CurrencyMismatch`] when the stored code names
    /// a different currency.
    pub fn from_storage_with(
        minor: i64,
        code: &str,
        currency: Currency,
    ) -> Result<Money, MoneyError> {
        if !code.trim().eq_ignore_ascii_case(currency.code()) {
            return Err(MoneyError::CurrencyMismatch {
                left: code.trim().to_ascii_uppercase(),
                right: currency.code().to_string(),
            });
        }
        Ok(Money::from_minor(minor, currency))
    }
}

impl serde::Serialize for Money {
    /// Serializes as `{"amount_minor": 1999, "currency": "USD"}`.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("Money", 2)?;
        state.serialize_field("amount_minor", &self.minor())?;
        state.serialize_field("currency", self.currency().code())?;
        state.end()
    }
}

impl<'de> serde::Deserialize<'de> for Money {
    /// Deserializes the object form, validating the currency code
    /// against the built-in table. Custom currencies deserialize
    /// through [`MoneyCast::from_storage_with`] instead, since a
    /// bare code cannot carry a custom exponent.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct Wire {
            amount_minor: i64,
            currency: String,
        }
        let wire = Wire::deserialize(deserializer)?;
        MoneyCast::from_storage(wire.amount_minor, &wire.currency).map_err(serde::de::Error::custom)
    }
}
