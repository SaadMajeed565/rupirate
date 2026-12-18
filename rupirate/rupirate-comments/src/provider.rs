use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::comments::Comments;
use crate::config::CommentsConfig;
use crate::moderation::Moderation;
use crate::reactions::Reactions;

// `migrations!` is a module-level declaration.
laravel::db::migrations!(fn migrations = "database/migrations");

/// Entry point for the comments package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_comments::CommentsServiceProvider);
/// })
/// ```
///
/// The provider registers the [`Comments`], [`Moderation`], and
/// [`Reactions`] services from [`CommentsConfig`] and adds the
/// comment tables to the application's migrations. Run
/// `laravel migrate` after installing. It registers no routes:
/// comment endpoints, and who may call them, belong to the
/// application.
pub struct CommentsServiceProvider;

impl ServiceProvider for CommentsServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            let config = app.config().section::<CommentsConfig>();
            Ok(Comments::from_config(config))
        });
        app.singleton(|_app| async move { Ok(Moderation::new()) });
        app.singleton(|app| async move {
            let config = app.config().section::<CommentsConfig>();
            Ok(Reactions::from_config(config))
        });
        app.migrations().add(migrations());
    }
}
