//! Money as a framework validation rule.

use laravel::validation::{Field, RuleError, ValidationRule};

use crate::config::MoneyConfig;
use crate::currency::Currency;
use crate::error::MoneyError;
use crate::money::Money;

/// A validation rule that requires a field to be a strict decimal
/// amount in one currency, optionally bounded.
///
/// Attach it in a validated request:
///
/// ```ignore
/// use laravel::validation::Validate;
/// use rupirate::money::{Currency, Money, MoneyRule};
///
/// #[derive(serde::Deserialize, Validate)]
/// #[validate(anyone)]
/// struct Checkout {
///     #[validate(required, MoneyRule::new(Currency::from_code("USD").unwrap())
///         .min(Money::parse("0.01", Currency::from_code("USD").unwrap()).unwrap()))]
///     amount: String,
/// }
/// ```
///
/// The submitted value must be text. A JSON number is rejected: it
/// has already passed through a float on somebody's side, and
/// accepting it would store a different amount from the one the
/// user typed. The text itself goes through [`Money::parse`], so
/// exponents, grouping separators, and excess precision fail
/// validation instead of being guessed at.
#[derive(Debug, Clone)]
pub struct MoneyRule {
    currency: Option<Currency>,
    min: Option<Money>,
    max: Option<Money>,
    allow_negative: bool,
    allow_zero: bool,
}

impl MoneyRule {
    /// A rule for amounts in `currency`. Negative amounts and
    /// zero are refused until allowed explicitly; a checkout
    /// amount is positive by default.
    #[must_use]
    pub fn new(currency: Currency) -> Self {
        Self {
            currency: Some(currency),
            min: None,
            max: None,
            allow_negative: false,
            allow_zero: false,
        }
    }

    /// A rule in the configured default currency
    /// (`MONEY_DEFAULT_CURRENCY`). When no default is configured
    /// the rule rejects everything rather than guessing.
    #[must_use]
    pub fn default_currency() -> Self {
        Self {
            currency: None,
            min: None,
            max: None,
            allow_negative: false,
            allow_zero: false,
        }
    }

    /// Require at least `min` (inclusive). The bound's currency
    /// must match the rule's; a mismatched bound rejects every
    /// value instead of comparing across currencies.
    #[must_use]
    pub fn min(mut self, min: Money) -> Self {
        self.min = Some(min);
        self
    }

    /// Require at most `max` (inclusive).
    #[must_use]
    pub fn max(mut self, max: Money) -> Self {
        self.max = Some(max);
        self
    }

    /// Accept negative amounts, for refunds and adjustments.
    #[must_use]
    pub fn allow_negative(mut self) -> Self {
        self.allow_negative = true;
        self
    }

    /// Accept zero.
    #[must_use]
    pub fn allow_zero(mut self) -> Self {
        self.allow_zero = true;
        self
    }

    /// Check one submitted value against the rule, without the
    /// framework. `default_currency` is used when the rule was
    /// built with [`MoneyRule::default_currency`]; the validation
    /// pipeline passes `MONEY_DEFAULT_CURRENCY` here.
    ///
    /// # Errors
    ///
    /// [`MoneyError`] naming why the value was rejected.
    pub fn check(
        &self,
        value: &str,
        default_currency: Option<Currency>,
    ) -> Result<Money, MoneyError> {
        let currency = self
            .currency
            .clone()
            .or(default_currency)
            .ok_or_else(|| MoneyError::UnknownCurrency(String::new()))?;
        let amount = Money::parse(value, currency)?;
        if amount.is_negative() && !self.allow_negative {
            return Err(MoneyError::InvalidAmount);
        }
        if amount.is_zero() && !self.allow_zero {
            return Err(MoneyError::InvalidAmount);
        }
        if let Some(min) = &self.min {
            if amount.compare(min)? == std::cmp::Ordering::Less {
                return Err(MoneyError::InvalidAmount);
            }
        }
        if let Some(max) = &self.max {
            if amount.compare(max)? == std::cmp::Ordering::Greater {
                return Err(MoneyError::InvalidAmount);
            }
        }
        Ok(amount)
    }
}

impl ValidationRule for MoneyRule {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let Some(value) = field.value.and_then(|value| value.as_str()) else {
            return Err(field.reject("The :attribute field must be a valid amount."));
        };
        let default_currency = laravel::resolve::<MoneyConfig>()
            .await
            .ok()
            .and_then(|config| config.currency().ok().flatten());
        match self.check(value, default_currency) {
            Ok(_) => Ok(()),
            Err(_) => Err(field.reject("The :attribute field must be a valid amount.")),
        }
    }
}
