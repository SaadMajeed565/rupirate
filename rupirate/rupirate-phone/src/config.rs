use laravel::config::Section;

use crate::country::Country;

/// Configuration for the phone package.
///
/// Read from the environment when the provider's `config` hook
/// runs. Applications override it in `src/config/` like any other
/// section.
#[derive(Clone, Section)]
pub struct PhoneConfig {
    /// The country national numbers are dialled from, as a
    /// two-letter ISO code such as `PK`. The [`PhoneRule`] uses it
    /// when a submitted number has no leading `+` and the rule
    /// names no country of its own. Empty means national numbers
    /// are rejected and only international numbers pass. An
    /// unknown code fails the boot.
    ///
    /// [`PhoneRule`]: crate::PhoneRule
    #[env("PHONE_DEFAULT_COUNTRY", default = "")]
    pub default_country: String,
}

impl PhoneConfig {
    /// The configured default country, or `None` when unset.
    ///
    /// # Errors
    ///
    /// Returns an error naming the value when `PHONE_DEFAULT_COUNTRY`
    /// is set to something that is not a known two-letter code, so a
    /// typo fails the boot instead of quietly rejecting every
    /// national number.
    pub fn country(&self) -> laravel::Result<Option<Country>> {
        let code = self.default_country.trim();
        if code.is_empty() {
            return Ok(None);
        }
        Country::from_code(code).map(Some).ok_or_else(|| {
            laravel::Error::msg(format!(
                "unknown PHONE_DEFAULT_COUNTRY `{code}`: use a two-letter ISO code such as `PK`"
            ))
        })
    }
}
