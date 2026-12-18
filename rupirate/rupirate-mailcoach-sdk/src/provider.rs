use std::time::Duration;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::client::Mailcoach;
use crate::config::MailcoachConfig;

/// Entry point for the Mailcoach package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_mailcoach_sdk::MailcoachServiceProvider);
/// })
/// ```
///
/// Then inject `Mailcoach` wherever it is needed. The provider builds
/// the client from `MAILCOACH_API_TOKEN`, `MAILCOACH_TIMEOUT_SECONDS`,
/// and the endpoint (`MAILCOACH_API_BASE_URL` over `MAILCOACH_URL` over
/// the legacy bare `MAILCOACH_DOMAIN`); a bad token, endpoint, or
/// timeout fails when the client is first resolved, with a typed
/// [`rupirate_mailcoach_sdk::Error`].
///
/// With the `mailer` feature the same provider also registers a
/// `mailcoach` mailer (a custom driver backed by `MailcoachTransport`,
/// reading the same configuration section), so it can be used with
/// `mail::mailer("mailcoach").to(..).send(mailable)`, or made the
/// default mailer (`MAIL_MAILER=mailcoach`), and discovers the
/// `mailcoach-mailer:send-test` command.
pub struct MailcoachServiceProvider;

/// The pre-0.4.0 name of [`MailcoachServiceProvider`]. Kept for one
/// release so SDK users can rename at their own pace; removed in 0.5.0.
#[deprecated(since = "0.4.0", note = "renamed to MailcoachServiceProvider")]
pub type MailcoachSdkServiceProvider = MailcoachServiceProvider;

impl ServiceProvider for MailcoachServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
        #[cfg(feature = "mailer")]
        config.mail.add_mailer(
            "mailcoach",
            laravel::config::mail::MailerConfig::custom("mailcoach"),
        );
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            let config = app.config().section::<MailcoachConfig>();
            Ok(Mailcoach::try_new_from_parts(
                &config.token,
                &config.url,
                &config.domain,
                &config.api_base_url,
                Duration::from_secs(config.timeout_secs),
            )?)
        });

        #[cfg(feature = "mailer")]
        app.mail()
            .extend("mailcoach", |app, _definition| async move {
                let config = app.config().section::<MailcoachConfig>();
                // One endpoint precedence for both surfaces:
                // api_base_url over url over domain. The transport
                // takes the winning URL form in its base-URL slot and
                // the bare domain as its fallback.
                let api_base_url = if config.api_base_url.trim().is_empty() {
                    config.url.clone()
                } else {
                    config.api_base_url.clone()
                };
                Ok(crate::mailer::MailcoachTransport::new(
                    config.domain.clone(),
                    config.token.clone(),
                    api_base_url,
                )
                .with_timeout(Duration::from_secs(config.timeout_secs)))
            });

        // Discovers the `#[command]` functions in this crate (the
        // mailer's send-test command, with the `mailer` feature).
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}
