use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::FortifyConfig;
use crate::fortify::Fortify;

/// Entry point for the fortify package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::fortify::FortifyServiceProvider);
/// })
/// ```
///
/// The provider discovers the `FORTIFY_*` configuration and
/// registers one [`Fortify`] for handlers to inject. A bad setting
/// fails the boot with a clear message. The provider registers no
/// routes and no migrations: fortify is headless, the application
/// owns its user table and its URLs (including the framework
/// two-factor column and challenge/confirmation pages), and each
/// handler is a few lines over one concept class. That is also how it composes with
/// the framework personal access tokens and `rupirate-passport`:
/// fortify logs the session in, they issue tokens for the same
/// account.
pub struct FortifyServiceProvider;

impl ServiceProvider for FortifyServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<FortifyConfig>().clone();
        if let Err(error) = config.validate() {
            panic!("invalid fortify configuration: {error}");
        }
        app.instance_as::<Fortify>(Arc::new(Fortify::new(config.clone())));
    }
}
