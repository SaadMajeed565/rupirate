use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::ModelStatesConfig;
use crate::field::States;

/// Entry point for the model-states package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_model_states::ModelStatesServiceProvider);
/// })
/// ```
///
/// The provider registers the [`States`] service from
/// [`ModelStatesConfig`]. Models need no registration: a model
/// implements [`HasStates`](crate::HasStates) and calls
/// `states_creating` from its own `Hooks`, which the framework
/// already runs on every create.
pub struct ModelStatesServiceProvider;

impl ServiceProvider for ModelStatesServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            let config = app.config().section::<ModelStatesConfig>();
            Ok(States::from_config(config))
        });
    }
}
