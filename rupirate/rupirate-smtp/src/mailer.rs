use laravel::config::mail::{CustomMailer, MailerConfig};
use laravel::container::Registrar;

use crate::config::SmtpConfig;
use crate::error::SmtpError;
use crate::settings::SmtpSettings;
use crate::transport::SmtpTransport;

/// Registration helpers for the `smtp` mail driver.
///
/// The provider calls [`SmtpMailer::register`] for you. Call it
/// yourself only when you wire drivers by hand in `with_services`
/// instead of registering the provider. Either way, a mailer uses
/// the driver by name:
///
/// ```ignore
/// config.mail.add_mailer("smtp", MailerConfig::custom("smtp"));
/// ```
///
/// A mailer with its own [`SmtpSettings`] sends through that server;
/// a mailer without settings uses the `MAIL_*` environment section
/// ([`SmtpConfig`]).
pub struct SmtpMailer;

impl SmtpMailer {
    /// The driver name mailers reference: `"smtp"`.
    pub const DRIVER: &'static str = "smtp";

    /// A mailer configuration that sends through SMTP with these
    /// settings, for a second server beside the environment one:
    ///
    /// ```ignore
    /// config.mail.add_mailer(
    ///     "broadcasts",
    ///     SmtpMailer::config(
    ///         SmtpSettings::new("smtp.broadcasts.example.com")
    ///             .credentials("user", "secret"),
    ///     ),
    /// );
    /// ```
    #[must_use]
    pub fn config(settings: SmtpSettings) -> CustomMailer {
        MailerConfig::custom(Self::DRIVER).settings(settings)
    }

    /// Register the `smtp` driver factory with the application.
    ///
    /// The factory runs on a mailer's first send. It prefers the
    /// mailer's own [`SmtpSettings`], falls back to the
    /// [`SmtpConfig`] section the provider discovered from the
    /// environment, and fails with a clear message when neither
    /// exists.
    pub fn register(app: &mut Registrar) {
        app.mail()
            .extend(Self::DRIVER, |app, definition| async move {
                // Settings of the wrong type are a configuration bug and
                // fail loudly; only a mailer with no settings at all
                // falls back to the environment section.
                let has_settings = matches!(
                    definition.config(),
                    MailerConfig::Custom(custom) if custom.settings.is_some()
                );
                let settings = if has_settings {
                    definition.settings::<SmtpSettings>()?.clone()
                } else {
                    match app.config().get::<SmtpConfig>() {
                        Some(config) => config.settings().map_err(|e| e.into_laravel_error())?,
                        None => {
                            return Err(SmtpError::config(
                                "the smtp mailer has no settings; register \
                             SmtpServiceProvider or give the mailer SmtpSettings \
                             with SmtpMailer::config",
                            )
                            .into_laravel_error());
                        }
                    }
                };
                SmtpTransport::new(settings).map_err(|e| e.into_laravel_error())
            });
    }
}
