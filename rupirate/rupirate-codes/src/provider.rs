use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::config::CodesConfig;

/// Entry point for the codes package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::codes::CodesServiceProvider);
/// })
/// ```
///
/// Generating codes in code needs nothing else. The provider:
///
/// - discovers the [`CodesConfig`] section from the environment,
/// - registers the signed image route when `CODES_ROUTE_ENABLED`
///   is true, on `CODES_ROUTE_PATH`,
/// - and validates the section at boot, so enabling the route
///   without a signing key fails startup instead of serving an
///   open code generator.
pub struct CodesServiceProvider;

impl ServiceProvider for CodesServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move { Ok(app.config().section::<CodesConfig>().clone()) });

        let config = app.config().section::<CodesConfig>().clone();
        if config.route_enabled {
            let path = config.route_path.clone();
            app.routing().web(move |route| {
                route.get(&path, crate::http::show_code);
            });
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        if let Some(config) = app.config().get::<CodesConfig>() {
            config
                .validate()
                .map_err(|error| laravel::Error::new(error.status(), error))?;
        }
        Ok(())
    }
}
