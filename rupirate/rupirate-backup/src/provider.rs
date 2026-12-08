use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::backup::Backup;
use crate::config::BackupConfig;
use crate::notifications::Notifier;

/// Entry point for the backup package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_backup::BackupServiceProvider);
/// })
/// ```
pub struct BackupServiceProvider;

impl ServiceProvider for BackupServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move { Ok(Backup::new(app.config().section::<BackupConfig>())) });
        app.singleton(
            |app| async move { Ok(Notifier::new(app.config().section::<BackupConfig>())) },
        );

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}
