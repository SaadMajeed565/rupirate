use std::sync::Arc;
use std::time::Duration;

use laravel::config::Section;

use crate::drivers::NewsletterDriver;
use crate::error::NewsletterError;

/// Configuration for the newsletter package.
///
/// Read from the environment when the provider's `config` hook
/// runs. Applications override it in `src/config/` like any other
/// section. The API key is read here and handed to the driver at
/// boot; it is never logged, and the driver's `ApiKey` wrapper
/// keeps it out of `Debug` output. This section deliberately has
/// no `Debug` implementation: it holds the key.
#[derive(Clone, Section)]
pub struct NewsletterConfig {
    /// The provider driver: `mailchimp`, `mailerlite`, `brevo`,
    /// or `mailcoach`. Empty disables the newsletter: the
    /// application boots, and no service is registered.
    #[env("NEWSLETTER_PROVIDER", default = "")]
    pub provider: String,

    /// The provider API key (the Mailcoach API token). Required
    /// when a provider is set; a named provider with no key fails
    /// the boot.
    #[env("NEWSLETTER_API_KEY", default = "")]
    pub api_key: String,

    /// The default list id the short forms act on: a Mailchimp
    /// audience id, a MailerLite group id, a Brevo numeric list
    /// id, or a Mailcoach email-list UUID. Empty means every call
    /// names its list.
    #[env("NEWSLETTER_LIST", default = "")]
    pub list: String,

    /// The Mailcoach base URL (`https://my-app.mailcoach.app`).
    /// Required for the `mailcoach` provider, ignored by the
    /// others, whose endpoints are fixed.
    #[env("NEWSLETTER_ENDPOINT", default = "")]
    pub endpoint: String,

    /// The Brevo double opt-in confirmation template id. With
    /// `NEWSLETTER_DOUBLE_OPT_IN_REDIRECT_URL`, enables Brevo
    /// double opt-in subscribes.
    #[env("NEWSLETTER_DOUBLE_OPT_IN_TEMPLATE_ID", default = 0)]
    pub double_opt_in_template_id: u64,

    /// Where Brevo redirects after a double opt-in confirmation.
    #[env("NEWSLETTER_DOUBLE_OPT_IN_REDIRECT_URL", default = "")]
    pub double_opt_in_redirect_url: String,

    /// Seconds to wait for the provider before reporting it
    /// unavailable.
    #[env("NEWSLETTER_TIMEOUT_SECONDS", default = 10)]
    pub timeout_seconds: u64,
}

impl NewsletterConfig {
    /// The default list id, when one is configured.
    #[must_use]
    pub fn default_list(&self) -> Option<&str> {
        let list = self.list.trim();
        (!list.is_empty()).then_some(list)
    }

    /// The configured provider driver, or `None` when the
    /// newsletter is disabled.
    ///
    /// # Errors
    ///
    /// [`NewsletterError::Configuration`] for an unknown provider
    /// name, a provider whose feature is not enabled, or a
    /// missing or malformed API key or endpoint.
    #[allow(unreachable_code, unreachable_patterns)] // every arm diverges when no driver feature is enabled
    pub fn driver(&self) -> Result<Option<Arc<dyn NewsletterDriver>>, NewsletterError> {
        let name = self.provider.trim().to_ascii_lowercase();
        if name.is_empty() {
            return Ok(None);
        }
        if self.api_key.trim().is_empty() {
            return Err(NewsletterError::Configuration(
                "NEWSLETTER_API_KEY is required when NEWSLETTER_PROVIDER is set",
            ));
        }
        let timeout = Duration::from_secs(self.timeout_seconds.clamp(1, 60));
        let driver: Arc<dyn NewsletterDriver> = match name.as_str() {
            #[cfg(feature = "mailchimp")]
            "mailchimp" => {
                Arc::new(crate::drivers::Mailchimp::new(&self.api_key)?.with_timeout(timeout))
            }
            #[cfg(feature = "mailerlite")]
            "mailerlite" => {
                Arc::new(crate::drivers::MailerLite::new(&self.api_key)?.with_timeout(timeout))
            }
            #[cfg(feature = "brevo")]
            "brevo" => {
                let driver = crate::drivers::Brevo::new(&self.api_key)?.with_timeout(timeout);
                let driver = if self.double_opt_in_template_id > 0
                    || !self.double_opt_in_redirect_url.trim().is_empty()
                {
                    driver.with_double_opt_in(
                        self.double_opt_in_template_id,
                        &self.double_opt_in_redirect_url,
                    )?
                } else {
                    driver
                };
                Arc::new(driver)
            }
            #[cfg(feature = "mailcoach")]
            "mailcoach" => {
                if self.endpoint.trim().is_empty() {
                    return Err(NewsletterError::Configuration(
                        "NEWSLETTER_ENDPOINT is required for the mailcoach provider",
                    ));
                }
                Arc::new(
                    crate::drivers::Mailcoach::new(&self.api_key, &self.endpoint)?
                        .with_timeout(timeout),
                )
            }
            #[cfg(not(all(
                feature = "mailchimp",
                feature = "mailerlite",
                feature = "brevo",
                feature = "mailcoach"
            )))]
            "mailchimp" | "mailerlite" | "brevo" | "mailcoach" => {
                return Err(NewsletterError::Configuration(
                    "the configured newsletter provider feature is not enabled",
                ));
            }
            _ => {
                return Err(NewsletterError::Configuration(
                    "unknown NEWSLETTER_PROVIDER: use mailchimp, mailerlite, brevo, or mailcoach",
                ));
            }
        };
        Ok(Some(driver))
    }
}
