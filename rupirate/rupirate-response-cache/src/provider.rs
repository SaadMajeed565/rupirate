use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::ResponseCacheConfig;
use crate::response_cache::ResponseCache;

/// Entry point for the response-cache package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_response_cache::ResponseCacheServiceProvider);
/// })
/// ```
///
/// Then add the middleware in `src/app.rs` (providers cannot register
/// middleware themselves):
///
/// ```ignore
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.web(|web| {
///         web.append(rupirate_response_cache::cache_response);
///     });
/// })
/// ```
pub struct ResponseCacheServiceProvider;

impl ServiceProvider for ResponseCacheServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            let config = app.config().section::<ResponseCacheConfig>();
            config.validate().map_err(laravel::Error::msg)?;
            Ok(ResponseCache::new(config))
        });

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
    /// Validate configuration at boot, so a typo fails startup
    /// instead of the first request. The service itself is not
    /// resolved here: an application may bind a customised
    /// `ResponseCache` (with replacers) and that binding must win.
    async fn boot(&self, app: &laravel::container::Container) -> laravel::Result<()> {
        app.config()
            .section::<ResponseCacheConfig>()
            .validate()
            .map_err(laravel::Error::msg)
    }
}
