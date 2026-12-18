use laravel::config::mail::MailerConfig;
use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::config::SmtpConfig;
use crate::mailer::SmtpMailer;

/// Entry point for the SMTP package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::smtp::SmtpServiceProvider);
/// })
/// ```
///
/// Then set `MAIL_MAILER=smtp` and the `MAIL_HOST` / `MAIL_PORT` /
/// `MAIL_USERNAME` / `MAIL_PASSWORD` / `MAIL_ENCRYPTION` variables,
/// and send mail the usual way. The provider:
///
/// - discovers the [`SmtpConfig`] section from the environment,
/// - adds a mailer named `smtp` using the `smtp` driver, unless the
///   application defines its own (application config runs after
///   providers, so yours wins),
/// - registers the driver factory through [`SmtpMailer::register`],
/// - and, when the default mailer sends through SMTP, validates the
///   settings at boot so a bad `MAIL_ENCRYPTION` or a half-set
///   credential pair fails startup instead of the first email.
pub struct SmtpServiceProvider;

impl ServiceProvider for SmtpServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
        if !config.mail.mailers.contains_key("smtp") {
            config
                .mail
                .add_mailer("smtp", MailerConfig::custom(SmtpMailer::DRIVER));
        }
    }

    fn register(&self, app: &mut Registrar) {
        SmtpMailer::register(app);
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let config = app.config();
        let default = config.mail.mailers.get(&config.mail.default);
        let default_is_smtp = matches!(
            default,
            Some(MailerConfig::Custom(custom)) if custom.driver.eq_ignore_ascii_case(SmtpMailer::DRIVER)
        );
        if default_is_smtp {
            if let Some(smtp) = config.get::<SmtpConfig>() {
                // A default mailer with its own settings validates
                // those in the factory; the section is the fallback
                // and is what the environment describes, so check it.
                let has_own_settings = matches!(
                    default,
                    Some(MailerConfig::Custom(custom)) if custom.settings.is_some()
                );
                if !has_own_settings {
                    smtp.settings().map_err(|e| e.into_laravel_error())?;
                }
            }
        }
        Ok(())
    }
}
