use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::NestedSetConfig;
use crate::tree::Tree;

/// Entry point for the nestedset package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_nestedset::NestedSetServiceProvider);
/// })
/// ```
///
/// The provider registers the [`Tree`] service from
/// [`NestedSetConfig`]. Models need no registration: a model
/// implements [`NestedSet`](crate::NestedSet) and calls
/// `tree_creating` from its own `Hooks`, which the framework
/// already runs on every create.
pub struct NestedSetServiceProvider;

impl ServiceProvider for NestedSetServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            let config = app.config().section::<NestedSetConfig>();
            Ok(Tree::from_config(config))
        });
    }
}
