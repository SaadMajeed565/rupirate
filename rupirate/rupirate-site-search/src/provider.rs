use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::SiteSearchConfig;
use crate::search::SiteSearch;

/// Entry point for the site-search package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_site_search::SiteSearchServiceProvider);
/// })
/// ```
///
/// A `GET /search?q=…` JSON route is registered. Index content with the
/// [`SiteSearch`] service (e.g. from a seeder or a command).
pub struct SiteSearchServiceProvider;

impl ServiceProvider for SiteSearchServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            Ok(SiteSearch::from_config(
                app.config().section::<SiteSearchConfig>(),
            ))
        });

        app.routing().web(|route| {
            route.get("/search", crate::http::search);
        });

        // Struct commands are not picked up by `discover`; register
        // them explicitly.
        app.commands().add::<crate::commands::CreateProfile>();
        app.commands().add::<crate::commands::CrawlSite>();

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}
