use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::SitemapConfig;
use crate::crawler::SitemapGenerator;
use crate::sitemap::{Sitemap, SitemapIndex};

/// Entry point for the sitemap package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_sitemap::SitemapServiceProvider);
/// })
/// ```
///
/// A `GET /sitemap.xml` route serves the sitemap built from the
/// [`Sitemap`] service. When `SITEMAP_SERVE_INDEX` is true, a
/// `GET /sitemap-index.xml` route serves the [`SitemapIndex`] service.
pub struct SitemapServiceProvider;

impl ServiceProvider for SitemapServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            Ok(Sitemap::from_config(
                app.config().section::<SitemapConfig>(),
            ))
        });

        app.singleton(|_app| async move { Ok(SitemapIndex::new()) });

        app.singleton(|app| async move {
            Ok(SitemapGenerator::from_config(
                app.config().section::<SitemapConfig>(),
            ))
        });

        let serve_index = app.config().section::<SitemapConfig>().serve_index;
        app.routing().web(move |route| {
            route.get("/sitemap.xml", crate::http::index);
            if serve_index {
                route.get("/sitemap-index.xml", crate::http::index_of_indexes);
            }
        });

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}
