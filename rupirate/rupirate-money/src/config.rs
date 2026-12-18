use laravel::config::Section;

use crate::currency::Currency;

/// Configuration for the money package.
///
/// Read from the environment when the provider's `config` hook
/// runs. Applications override it in `src/config/` like any other
/// section.
#[derive(Clone, Section)]
pub struct MoneyConfig {
    /// The application's default currency, as an ISO 4217 code
    /// such as `USD`. [`MoneyRule::default_currency`] uses it when
    /// a rule names no currency of its own. Empty means no
    /// default, and such a rule rejects everything. An unknown
    /// code fails the boot.
    ///
    /// [`MoneyRule::default_currency`]: crate::MoneyRule::default_currency
    #[env("MONEY_DEFAULT_CURRENCY", default = "")]
    pub default_currency: String,
}

impl MoneyConfig {
    /// The configured default currency, or `None` when unset.
    ///
    /// # Errors
    ///
    /// Returns an error naming the value when
    /// `MONEY_DEFAULT_CURRENCY` is set to something that is not a
    /// known ISO code, so a typo fails the boot instead of
    /// quietly rejecting every amount.
    pub fn currency(&self) -> laravel::Result<Option<Currency>> {
        let code = self.default_currency.trim();
        if code.is_empty() {
            return Ok(None);
        }
        Currency::from_code(code).map(Some).map_err(|_| {
            laravel::Error::msg(format!(
                "unknown MONEY_DEFAULT_CURRENCY `{code}`: use an ISO 4217 code such as `USD`"
            ))
        })
    }
}
