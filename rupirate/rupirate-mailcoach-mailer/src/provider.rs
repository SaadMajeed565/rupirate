use std::time::Duration;

use laravel::config::mail::MailerConfig;
use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::MailcoachMailerConfig;
use crate::transport::MailcoachTransport;

/// Entry point for the Mailcoach mailer package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_mailcoach_mailer::MailcoachMailerServiceProvider);
/// })
/// ```
///
/// The provider registers a `mailcoach` mailer (a custom driver backed by
/// `MailcoachTransport`), so it can be used with
/// `mail::mailer("mailcoach").to(..).send(mailable)`, or made the default
/// mailer (`MAIL_MAILER=mailcoach`).
pub struct MailcoachMailerServiceProvider;

impl ServiceProvider for MailcoachMailerServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
        config
            .mail
            .add_mailer("mailcoach", MailerConfig::custom("mailcoach"));
    }

    fn register(&self, app: &mut Registrar) {
        app.mail()
            .extend("mailcoach", |app, _definition| async move {
                let config = app.config().section::<MailcoachMailerConfig>();
                Ok(MailcoachTransport::new(
                    config.domain.clone(),
                    config.token.clone(),
                    config.api_base_url.clone(),
                )
                .with_timeout(Duration::from_secs(config.timeout_secs)))
            });

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}
