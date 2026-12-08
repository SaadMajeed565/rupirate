use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::analytics::Analytics;
use crate::config::AnalyticsConfig;

/// Entry point for the analytics package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_analytics::AnalyticsServiceProvider);
/// })
/// ```
pub struct AnalyticsServiceProvider;

impl ServiceProvider for AnalyticsServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            let config = app.config().section::<AnalyticsConfig>();
            Analytics::from_config(config)
        });
    }
}
