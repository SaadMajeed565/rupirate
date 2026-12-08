use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::commands::{
    ForgetSetting, GetSetting, ListSettings, LockSetting, SetSetting, UnlockSetting,
};
use crate::config::SettingsConfig;
use crate::settings::Settings;

// Laravel Rust 0.2: `migrations!` is a module-level declaration.
laravel::db::migrations!(fn migrations = "database/migrations");

/// Entry point for the settings package.
///
/// Install it in an application with:
///
/// ```rust,no_run
/// use laravel::Application;
/// use rupirate_settings::SettingsServiceProvider;
///
/// Application::configure().with_providers(|providers| {
///     providers.add(SettingsServiceProvider);
/// });
/// ```
///
/// Then resolve [`Settings`] from the container, and run `migrate` once
/// so the `settings` table exists.
pub struct SettingsServiceProvider;

impl ServiceProvider for SettingsServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            Ok(Settings::new(
                app.config().section::<SettingsConfig>().clone(),
            ))
        });

        app.migrations().add(migrations());

        app.commands()
            .add::<ListSettings>()
            .add::<GetSetting>()
            .add::<SetSetting>()
            .add::<ForgetSetting>()
            .add::<LockSetting>()
            .add::<UnlockSetting>();
    }
}
