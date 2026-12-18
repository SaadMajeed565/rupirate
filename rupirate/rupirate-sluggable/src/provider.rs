use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::SluggableConfig;
use crate::slugs::Slugs;

/// Entry point for the sluggable package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_sluggable::SluggableServiceProvider);
/// })
/// ```
///
/// The provider registers the [`Slugs`] service from
/// [`SluggableConfig`]. Models need no registration: a model
/// implements [`Sluggable`](crate::Sluggable) and calls its options
/// from its own `Hooks`, which the framework already runs on every
/// create and update. A bad separator in the configuration fails the
/// boot with a clear message instead of producing broken URLs later.
pub struct SluggableServiceProvider;

impl ServiceProvider for SluggableServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        // Validate now so a bad separator fails the boot, not the
        // first slug a request asks for.
        let config = app.config().section::<SluggableConfig>();
        if let Err(error) = Slugs::from_config(config) {
            panic!("invalid sluggable configuration: {error}");
        }
        app.singleton(|app| async move {
            let config = app.config().section::<SluggableConfig>();
            Slugs::from_config(config)
        });
    }
}
