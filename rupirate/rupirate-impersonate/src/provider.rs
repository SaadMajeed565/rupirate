use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::ImpersonateConfig;
use crate::impersonation::Impersonation;

/// Entry point for the impersonate package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_impersonate::ImpersonateServiceProvider);
/// })
/// ```
///
/// The provider registers one [`Impersonation`] built from the
/// `IMPERSONATE_*` settings, for handlers and the
/// [`protect_from_impersonation`](crate::protect_from_impersonation)
/// middleware to inject. A bad setting fails the boot with a clear
/// message. The provider registers no routes: which URL takes or
/// leaves an impersonation, and who may reach it, is the
/// application's decision, as it should be for a feature this
/// powerful.
pub struct ImpersonateServiceProvider;

impl ServiceProvider for ImpersonateServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<ImpersonateConfig>();
        if let Err(error) = config.validate() {
            panic!("invalid impersonate configuration: {error}");
        }
        app.instance_as::<Impersonation>(Arc::new(Impersonation::new(config.clone())));
    }
}
