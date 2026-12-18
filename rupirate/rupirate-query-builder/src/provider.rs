use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::QueryBuilderConfig;
use crate::query_builder::QueryBuilders;

/// Entry point for the query-builder package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_query_builder::QueryBuilderServiceProvider);
/// })
/// ```
///
/// The provider registers the [`QueryBuilders`] factory from
/// [`QueryBuilderConfig`]. Endpoints that build a
/// [`QueryBuilder`](crate::QueryBuilder) directly need no
/// registration; the factory is how parameter names, strictness, and
/// limits are set once for the whole application.
pub struct QueryBuilderServiceProvider;

impl ServiceProvider for QueryBuilderServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            let config = app.config().section::<QueryBuilderConfig>();
            Ok(QueryBuilders::from_config(config))
        });
    }
}
