//! Exchange rates: exact rationals, converted with explicit
//! rounding. Rates are supplied by the application; this package
//! never fetches a rate from the network, so a conversion is
//! reproducible and testable.

use std::collections::HashMap;

use crate::currency::Currency;
use crate::error::MoneyError;
use crate::money::Money;
use crate::rounding::{round_ratio, RoundingMode};

/// One exchange rate: 1 major unit of `from` equals
/// `numerator / denominator` major units of `to`.
///
/// The rate is an exact rational, never a float. Build it from
/// decimal text with [`ExchangeRate::from_decimal_str`] (`"0.92"`)
/// or directly with [`ExchangeRate::new`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExchangeRate {
    from: Currency,
    to: Currency,
    numerator: i128,
    denominator: i128,
}

impl ExchangeRate {
    /// A rate from an exact ratio. Both parts must be positive.
    ///
    /// # Errors
    ///
    /// [`MoneyError::InvalidRate`] for a zero or negative part.
    pub fn new(
        from: Currency,
        to: Currency,
        numerator: i64,
        denominator: i64,
    ) -> Result<Self, MoneyError> {
        if numerator <= 0 || denominator <= 0 {
            return Err(MoneyError::InvalidRate);
        }
        Ok(Self::reduced(
            from,
            to,
            i128::from(numerator),
            i128::from(denominator),
        ))
    }

    /// A rate from strict decimal text such as `"1.08"` or
    /// `"278.50"`: digits with at most one decimal point, no sign,
    /// no exponent, no separators, at most 18 significant digits.
    ///
    /// # Errors
    ///
    /// [`MoneyError::InvalidRate`] for malformed or zero text.
    pub fn from_decimal_str(from: Currency, to: Currency, text: &str) -> Result<Self, MoneyError> {
        let text = text.trim();
        if text.is_empty() || text.len() > 32 {
            return Err(MoneyError::InvalidRate);
        }
        let (whole, fraction) = match text.split_once('.') {
            Some((whole, fraction)) => (whole, fraction),
            None => (text, ""),
        };
        if whole.is_empty()
            || !whole.bytes().all(|b| b.is_ascii_digit())
            || (text.contains('.') && fraction.is_empty())
            || !fraction.bytes().all(|b| b.is_ascii_digit())
            || whole.len() + fraction.len() > 18
        {
            return Err(MoneyError::InvalidRate);
        }
        let numerator: i128 = format!("{whole}{fraction}")
            .parse()
            .map_err(|_| MoneyError::InvalidRate)?;
        if numerator == 0 {
            return Err(MoneyError::InvalidRate);
        }
        let denominator = 10_i128.pow(fraction.len() as u32);
        Ok(Self::reduced(from, to, numerator, denominator))
    }

    fn reduced(from: Currency, to: Currency, numerator: i128, denominator: i128) -> Self {
        let divisor = gcd(numerator.unsigned_abs(), denominator.unsigned_abs()) as i128;
        Self {
            from,
            to,
            numerator: numerator / divisor,
            denominator: denominator / divisor,
        }
    }

    /// The currency converted from.
    #[must_use]
    pub fn from(&self) -> &Currency {
        &self.from
    }

    /// The currency converted to.
    #[must_use]
    pub fn to(&self) -> &Currency {
        &self.to
    }

    /// The inverse rate (`to` back to `from`), exact.
    #[must_use]
    pub fn inverse(&self) -> Self {
        Self {
            from: self.to.clone(),
            to: self.from.clone(),
            numerator: self.denominator,
            denominator: self.numerator,
        }
    }

    /// Convert `amount`, which must be in the `from` currency,
    /// rounding the fractional minor unit under `mode`. The
    /// subunit exponents of both currencies are part of the math:
    /// converting into JPY (exponent 0) or KWD (exponent 3) needs
    /// no caller adjustment.
    ///
    /// # Errors
    ///
    /// [`MoneyError::CurrencyMismatch`] or [`MoneyError::Overflow`].
    pub fn convert(&self, amount: &Money, mode: RoundingMode) -> Result<Money, MoneyError> {
        if amount.currency() != &self.from {
            return Err(MoneyError::CurrencyMismatch {
                left: amount.currency().code().to_string(),
                right: self.from.code().to_string(),
            });
        }
        // minor_to = minor_from * rate * 10^exp_to / 10^exp_from.
        // Reduce the rate against the power-of-ten scales first so
        // large amounts keep i128 headroom.
        let mut numerator = self.numerator;
        let mut denominator = self.denominator;
        let exp_from = 10_i128.pow(self.from.exponent());
        let exp_to = 10_i128.pow(self.to.exponent());
        let g = gcd(numerator.unsigned_abs(), exp_from.unsigned_abs()) as i128;
        numerator /= g;
        let scale_down = exp_from / g;
        let g = gcd(exp_to.unsigned_abs(), denominator.unsigned_abs()) as i128;
        denominator /= g;
        let scale_up = exp_to / g;
        let product = i128::from(amount.minor())
            .checked_mul(numerator)
            .and_then(|value| value.checked_mul(scale_up))
            .ok_or(MoneyError::Overflow)?;
        let divisor = denominator
            .checked_mul(scale_down)
            .ok_or(MoneyError::Overflow)?;
        let minor = round_ratio(product, divisor, mode).ok_or(MoneyError::Overflow)?;
        Ok(Money::from_minor(minor, self.to.clone()))
    }
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let next = a % b;
        a = b;
        b = next;
    }
    a.max(1)
}

/// A registry of exchange rates, keyed by currency pair.
///
/// Register the rates your application uses; converting a pair
/// with no registered rate is an error, never a guessed 1.0. When
/// only the inverse rate is registered it is used exactly, which
/// is still not a guess: the inverse of a rational is exact.
#[derive(Debug, Clone, Default)]
pub struct ExchangeRates {
    rates: HashMap<(String, String), ExchangeRate>,
}

impl ExchangeRates {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a rate, replacing any rate for the same pair.
    pub fn add(&mut self, rate: ExchangeRate) -> &mut Self {
        self.rates.insert(
            (rate.from.code().to_string(), rate.to.code().to_string()),
            rate,
        );
        self
    }

    /// The rate for a pair, or the exact inverse of the opposite
    /// pair when only that is registered.
    #[must_use]
    pub fn rate(&self, from: &Currency, to: &Currency) -> Option<ExchangeRate> {
        if let Some(rate) = self
            .rates
            .get(&(from.code().to_string(), to.code().to_string()))
        {
            return Some(rate.clone());
        }
        self.rates
            .get(&(to.code().to_string(), from.code().to_string()))
            .map(ExchangeRate::inverse)
    }

    /// Convert `amount` into `to`, rounding under `mode`.
    /// Converting into the amount's own currency returns it
    /// unchanged and needs no rate.
    ///
    /// # Errors
    ///
    /// [`MoneyError::MissingRate`] or [`MoneyError::Overflow`].
    pub fn convert(
        &self,
        amount: &Money,
        to: Currency,
        mode: RoundingMode,
    ) -> Result<Money, MoneyError> {
        if amount.currency() == &to {
            return Ok(amount.clone());
        }
        let rate = self
            .rate(amount.currency(), &to)
            .ok_or_else(|| MoneyError::MissingRate {
                from: amount.currency().code().to_string(),
                to: to.code().to_string(),
            })?;
        rate.convert(amount, mode)
    }
}
