use std::sync::Arc;

use laravel::cache::CacheManager;
use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
use laravel::queue::QueueManager;

use crate::check::CheckContext;
use crate::config::HealthConfig;
use crate::endpoint;
use crate::health::Health;

// Laravel Rust: `migrations!` is a module-level declaration.
laravel::db::migrations!(fn migrations = "database/migrations");

/// Entry point for the health package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::health::HealthServiceProvider);
/// })
/// ```
///
/// Then run `migrate` once for the `health_check_results` table.
/// The provider:
///
/// - discovers the `HEALTH_*` configuration and registers one
///   [`Health`] with the configured built-in checks,
/// - registers the results migration and the `health:check` and
///   `health:prune` commands,
/// - registers the endpoint at the configured path (statuses
///   only; details need the access token),
/// - and at boot hands the checks the framework queue and cache
///   managers. A manager that cannot resolve is logged; checks
///   needing it warn instead of passing silently.
///
/// A bad setting fails the boot with a clear message.
pub struct HealthServiceProvider;

impl ServiceProvider for HealthServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<HealthConfig>().clone();
        if let Err(error) = config.validate() {
            panic!("invalid health configuration: {error}");
        }
        let health = Health::new(config.clone());
        app.instance_as::<Health>(Arc::new(health));
        app.migrations().add(migrations());
        app.commands()
            .add::<crate::commands::Check>()
            .add::<crate::commands::Prune>();
        if config.endpoint_enabled {
            let path = config.path().to_owned();
            // Outside the web group: uptime pollers carry no
            // session, and the handler changes no state.
            app.routing().routes(move |routes| {
                endpoint::routes(routes, &path);
            });
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let Ok(health) = app.resolve::<Health>().await else {
            return Ok(());
        };
        let mut context = CheckContext::new();
        match app.resolve::<QueueManager>().await {
            Ok(queue) => context = context.with_queue(queue),
            Err(error) => {
                log::warn!("health could not resolve the queue manager: {error}");
            }
        }
        match app.resolve::<CacheManager>().await {
            Ok(cache) => context = context.with_cache(cache),
            Err(error) => {
                log::warn!("health could not resolve the cache manager: {error}");
            }
        }
        health.set_context(context);
        Ok(())
    }
}
