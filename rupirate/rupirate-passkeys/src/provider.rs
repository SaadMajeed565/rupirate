use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::PasskeysConfig;
use crate::passkeys::Passkeys;

/// Entry point for the passkeys package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::passkeys::PasskeysServiceProvider);
/// })
/// ```
///
/// Then set `PASSKEYS_RP_ID` and `PASSKEYS_ORIGINS`. The provider
/// discovers the `PASSKEYS_*` configuration and registers one
/// [`Passkeys`] for handlers to inject. A half-configured or unsafe
/// relying party (an origin outside the RP ID, plain HTTP off
/// localhost) fails the boot with a clear message; with nothing set
/// the application boots and no [`Passkeys`] is registered, so
/// passkey routes fail closed instead of running unbound.
///
/// The provider registers no routes and no migrations: the
/// application owns its URLs, its user table, and its credential
/// table, and each handler is a few lines over one concept class.
pub struct PasskeysServiceProvider;

impl ServiceProvider for PasskeysServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<PasskeysConfig>().clone();
        match Passkeys::from_config(&config) {
            Ok(Some(passkeys)) => {
                app.instance_as::<Passkeys>(Arc::new(passkeys));
            }
            Ok(None) => {}
            Err(error) => panic!("invalid passkeys configuration: {error}"),
        }
        app.instance_as::<PasskeysConfig>(Arc::new(config));
    }
}
