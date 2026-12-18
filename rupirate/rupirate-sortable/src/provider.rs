use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::SortableConfig;
use crate::ordering::Ordering;

/// Entry point for the sortable package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_sortable::SortableServiceProvider);
/// })
/// ```
///
/// The provider registers the [`Ordering`] service from
/// [`SortableConfig`]. Models need no registration: a model
/// implements [`Sortable`](crate::Sortable) and calls
/// `sort_creating` from its own `Hooks`, which the framework already
/// runs on every create.
pub struct SortableServiceProvider;

impl ServiceProvider for SortableServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            let config = app.config().section::<SortableConfig>();
            Ok(Ordering::from_config(config))
        });
    }
}
