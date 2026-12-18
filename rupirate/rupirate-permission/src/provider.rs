use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::PermissionConfig;
use crate::permissions::Permissions;
use crate::roles::Roles;

// Laravel Rust 0.2: `migrations!` is a module-level declaration.
laravel::db::migrations!(fn migrations = "database/migrations");

/// Entry point for the permission package.
///
/// Install it in an application with:
///
/// ```rust,no_run
/// use laravel::Application;
/// use rupirate_permission::PermissionServiceProvider;
///
/// Application::configure().with_providers(|providers| {
///     providers.add(PermissionServiceProvider);
/// });
/// ```
pub struct PermissionServiceProvider;

impl ServiceProvider for PermissionServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        // Both concept classes are singletons built from the same
        // config. They share no in-process state that matters: the
        // database and the shared cache generation are the state, so
        // a write through one class is visible to checks through the
        // other, and to every instance sharing the store.
        app.singleton(|app| async move {
            Ok(Roles::from_config(
                app.config().section::<PermissionConfig>(),
            ))
        });
        app.singleton(|app| async move {
            Ok(Permissions::from_config(
                app.config().section::<PermissionConfig>(),
            ))
        });

        app.migrations().add(migrations());

        // Command structs are not auto-discovered (only
        // `#[command]` functions are), so the create commands are
        // registered explicitly.
        app.commands().add::<crate::commands::CreateRole>();
        app.commands().add::<crate::commands::CreatePermission>();

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}
