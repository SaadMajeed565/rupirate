use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::TagsConfig;
use crate::query::TaggedQuery;
use crate::tags::Tags;
use crate::types::TagTypes;

// `migrations!` is a module-level declaration.
laravel::db::migrations!(fn migrations = "database/migrations");

/// Entry point for the tags package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_tags::TagsServiceProvider);
/// })
/// ```
///
/// The provider registers the [`Tags`], [`TagTypes`], and
/// [`TaggedQuery`] services from [`TagsConfig`] and adds the tag
/// tables to the application's migrations. Run `laravel migrate`
/// after installing. It registers no routes: tag endpoints, and
/// who may call them, belong to the application.
pub struct TagsServiceProvider;

impl ServiceProvider for TagsServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            let config = app.config().section::<TagsConfig>();
            Ok(Tags::from_config(config))
        });
        app.singleton(|app| async move {
            let config = app.config().section::<TagsConfig>();
            Ok(TagTypes::from_config(config))
        });
        app.singleton(|app| async move {
            let config = app.config().section::<TagsConfig>();
            Ok(TaggedQuery::from_config(config))
        });
        app.migrations().add(migrations());
    }
}
