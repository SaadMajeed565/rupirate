use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::db;
use laravel::foundation::ServiceProvider;

use crate::config::TenancyConfig;
use crate::Tenancy;

// Laravel Rust: `migrations!` is a module-level declaration.
laravel::db::migrations!(fn migrations = "database/migrations");

/// Entry point for the tenancy package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_tenancy::TenancyServiceProvider);
/// })
/// ```
///
/// The provider registers the `Tenancy` singleton, the `tenants:*`
/// commands, and the `tenants` table migration. At boot it pre-registers
/// every tenant's database connection (best effort — a central database
/// that isn't migrated yet just means tenants register lazily on first
/// use, which is how `IdentifyTenant` and `TenantContext::run_as` work).
pub struct TenancyServiceProvider;

impl ServiceProvider for TenancyServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            Ok(Tenancy::new(
                app.config().section::<TenancyConfig>().clone(),
            ))
        });

        app.commands().add::<crate::commands::CreateTenant>();
        app.commands().add::<crate::commands::DeleteTenant>();
        app.commands().add::<crate::commands::MigrateTenants>();
        app.commands().add::<crate::commands::SeedTenants>();

        // Discovers the `#[command]` functions in this crate (`tenants:list`).
        app.discover(env!("CARGO_CRATE_NAME"));

        app.migrations().add(migrations());
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        match app.resolve::<Tenancy>().await {
            Ok(tenancy) => {
                // Re-assert the central connection name at boot, when no
                // `using_connection` override can be active.
                tenancy.set_central_connection_name(db::manager().default_connection_name());
                if let Err(error) = tenancy.databases().register_all().await {
                    tracing::warn!(
                        "rupirate-tenancy: could not pre-register tenant connections ({error}); \
                         tenants will register lazily on first use"
                    );
                }
            }
            Err(error) => {
                tracing::warn!("rupirate-tenancy: could not resolve Tenancy at boot ({error})");
            }
        }
        Ok(())
    }
}
