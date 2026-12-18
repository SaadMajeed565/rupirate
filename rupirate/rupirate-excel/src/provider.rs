use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::ExcelConfig;
use crate::excel::Excel;

/// Entry point for the excel package. Requires the `laravel` feature;
/// this module is only compiled with it.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_excel::ExcelServiceProvider);
/// })
/// ```
///
/// Then resolve [`Excel`] from the container.
pub struct ExcelServiceProvider;

impl ServiceProvider for ExcelServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            Ok(Excel::new(app.config().section::<ExcelConfig>().clone()))
        });
    }
}
