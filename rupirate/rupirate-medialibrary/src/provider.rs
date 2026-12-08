use std::path::PathBuf;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::MediaLibraryConfig;
use crate::library::MediaLibrary;

// Laravel Rust 0.2: `migrations!` is a module-level declaration.
laravel::db::migrations!(fn migrations = "database/migrations");

/// Entry point for the media library package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_medialibrary::MediaLibraryServiceProvider);
/// })
/// ```
pub struct MediaLibraryServiceProvider;

impl ServiceProvider for MediaLibraryServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            let mut config = app.config().section::<MediaLibraryConfig>().clone();
            // L5: a relative disk root resolves against the application
            // base path (the config doc comment promises this);
            // absolute roots are used as-is.
            let root = PathBuf::from(&config.disk_root);
            if root.is_relative() {
                config.disk_root = app
                    .config()
                    .app
                    .base_path
                    .join(root)
                    .to_string_lossy()
                    .into_owned();
            }
            Ok(MediaLibrary::new(&config))
        });

        // Command structs are not auto-discovered (only `#[command]`
        // functions are), so the clear command is registered explicitly.
        app.commands().add::<crate::commands::ClearMedia>();

        app.migrations().add(migrations());

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}
