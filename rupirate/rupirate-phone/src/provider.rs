use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::PhoneConfig;

/// Entry point for the phone package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_phone::PhoneServiceProvider);
/// })
/// ```
///
/// The provider registers the [`PhoneConfig`] so the
/// [`PhoneRule`](crate::PhoneRule) can read `PHONE_DEFAULT_COUNTRY`
/// for national numbers. Parsing and formatting work without the
/// provider; only the rule's default country needs it. A bad
/// country code fails the boot with a clear message instead of
/// quietly rejecting every national number.
pub struct PhoneServiceProvider;

impl ServiceProvider for PhoneServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<PhoneConfig>();
        if let Err(error) = config.country() {
            panic!("invalid phone configuration: {error}");
        }
        app.instance_as::<PhoneConfig>(Arc::new(config.clone()));
    }
}
