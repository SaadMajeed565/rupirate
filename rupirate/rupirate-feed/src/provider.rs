use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::FeedConfig;
use crate::registry::FeedRegistry;

/// Entry point for the feed package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_feed::FeedServiceProvider);
/// })
/// ```
///
/// Then register feeds (e.g. in a `booted` hook) and they are served at
/// `GET /feed/{name}`:
///
/// ```ignore
/// app.resolve::<FeedRegistry>().await.register("blog", || {
///     Feed::new("My Blog", "Posts", "https://example.com").item(...)
/// });
/// ```
///
/// A feed can also load its items asynchronously on each request, for
/// example from the database:
///
/// ```ignore
/// app.resolve::<FeedRegistry>().await.register_items(
///     "blog",
///     Feed::new("My Blog", "Posts", "https://example.com"),
///     || async { Ok(load_posts().await) },
/// );
/// ```
pub struct FeedServiceProvider;

impl ServiceProvider for FeedServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move { Ok(app.config().section::<FeedConfig>().clone()) });

        app.singleton(|_app| async move { Ok(FeedRegistry::new()) });

        app.routing().web(|route| {
            route.get("/feed/{name}", crate::http::show_feed);
        });
    }
}
