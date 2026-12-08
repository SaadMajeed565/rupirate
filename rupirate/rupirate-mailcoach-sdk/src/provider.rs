use std::time::Duration;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::client::Mailcoach;
use crate::config::MailcoachSdkConfig;

/// Entry point for the Mailcoach SDK package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_mailcoach_sdk::MailcoachSdkServiceProvider);
/// })
/// ```
///
/// Then inject `Mailcoach` wherever it is needed. The provider builds the
/// client from `MAILCOACH_URL`, `MAILCOACH_API_TOKEN`, and
/// `MAILCOACH_TIMEOUT_SECONDS`; a bad token, URL, or timeout fails when the
/// client is first resolved, with a typed
/// [`rupirate_mailcoach_sdk::Error`].
pub struct MailcoachSdkServiceProvider;

impl ServiceProvider for MailcoachSdkServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            let config = app.config().section::<MailcoachSdkConfig>();
            Ok(Mailcoach::try_new(
                config.token.clone(),
                config.url.clone(),
                Duration::from_secs(config.timeout_secs),
            )?)
        });

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}
