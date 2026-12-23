//! Tenant databases: [`TenantDatabases`].
//!
//! Connection names, database URLs, derived database names, and
//! runtime connection registration. Reached through
//! [`Tenancy::databases`](crate::Tenancy::databases):
//!
//! ```ignore
//! let name = tenancy.databases().connection_name(&tenant); // "tenant_acme"
//! tenancy.databases().register(&tenant).await;
//! ```
//!
//! A tenant's connection is registered with the framework's
//! `DatabaseManager` exactly once per process; pools connect lazily,
//! so registering is cheap and the provider registers every tenant at
//! boot (best effort — tenants also register lazily on first use).

use laravel::config::database::ConnectionConfig;
use laravel::db;

use crate::models::Tenant;
use crate::Tenancy;

/// Tenant database connections and naming.
#[derive(Clone)]
pub struct TenantDatabases {
    tenancy: Tenancy,
}

impl TenantDatabases {
    pub(crate) fn new(tenancy: Tenancy) -> Self {
        Self { tenancy }
    }

    /// The runtime connection name for a tenant (`tenant_acme`, ...):
    /// the configured connection prefix plus the tenant id.
    pub fn connection_name(&self, tenant: &Tenant) -> String {
        format!("{}{}", self.tenancy.config().connection_prefix, tenant.id)
    }

    /// The database URL for a tenant: the stored value when it is
    /// already a URL, otherwise the configured template with
    /// `{tenant}` (and `{id}`) replaced by the tenant id.
    pub fn url(&self, tenant: &Tenant) -> String {
        if tenant.database.contains("://") {
            return tenant.database.clone();
        }
        let template = &self.tenancy.config().database_url_template;
        if template.is_empty() {
            return tenant.database.clone();
        }
        template
            .replace("{tenant}", &tenant.id)
            .replace("{id}", &tenant.id)
    }

    /// The database name derived from a tenant id: the configured
    /// `database_name_prefix`, the id, and the configured
    /// `database_name_suffix` (`{prefix}{id}{suffix}`). Both are empty
    /// by default, so derivation is opt-in and the derived name is the
    /// id itself until an application configures a prefix or suffix.
    pub fn derived_name(&self, id: &str) -> String {
        let config = self.tenancy.config();
        format!(
            "{}{}{}",
            config.database_name_prefix, id, config.database_name_suffix
        )
    }

    /// The database URL for the database derived from a tenant id.
    /// When `database_url_template` is configured, the template with
    /// `{tenant}` (and `{id}`) replaced by the DERIVED name; otherwise
    /// a SQLite file URL under the configured `database_directory`:
    /// `sqlite://{database_directory}/{derived}.db?mode=rwc`.
    pub fn derived_url(&self, id: &str) -> String {
        let name = self.derived_name(id);
        let config = self.tenancy.config();
        if !config.database_url_template.is_empty() {
            return config
                .database_url_template
                .replace("{tenant}", &name)
                .replace("{id}", &name);
        }
        format!("sqlite://{}/{name}.db?mode=rwc", config.database_directory)
    }

    /// Register a tenant's database connection with the
    /// `DatabaseManager`, once per process. Registering is cheap —
    /// pools connect lazily — so the provider calls
    /// [`TenantDatabases::register_all`] at boot; a tenant whose
    /// connection is already registered is a no-op.
    pub async fn register(&self, tenant: &Tenant) {
        let name = self.connection_name(tenant);
        if name == self.tenancy.central_connection_name() {
            // Registering would replace the central connection with
            // this tenant's database: every central lookup (the
            // tenant registry itself) would hit tenant data.
            log::error!(
                "tenancy: refusing to register tenant `{}` over the central connection `{name}`; change TENANCY_CONNECTION_PREFIX",
                tenant.id
            );
            return;
        }
        let url = self.url(tenant);
        let mut registered = self
            .tenancy
            .inner
            .registered
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if !registered.contains(&name) {
            db::manager().add_connection(name.clone(), ConnectionConfig::new(url));
            registered.insert(name);
        }
    }

    /// Register every tenant's connection. Best effort: a central
    /// database that isn't migrated yet fails the whole call — the
    /// provider treats that as "no tenants yet".
    pub async fn register_all(&self) -> laravel::Result<()> {
        for tenant in self.tenancy.tenants().all().await? {
            self.register(&tenant).await;
        }
        Ok(())
    }

    /// Remove a tenant's runtime connection. The tenant's database
    /// file (if any) is untouched, and the current-tenant context is
    /// NOT cleared — that is
    /// [`TenantContext::forget`](crate::TenantContext::forget).
    pub fn unregister(&self, tenant: &Tenant) {
        let name = self.connection_name(tenant);
        if name == self.tenancy.central_connection_name() {
            // Never remove the central connection under a tenant's name.
            return;
        }
        // Hold the lock across the removal, as `register` does across
        // the addition: otherwise a concurrent register could see the
        // name still in the set, skip re-adding a connection this call
        // is about to remove, and leave the tenant unregistered.
        let mut registered = self
            .tenancy
            .inner
            .registered
            .write()
            .unwrap_or_else(|error| error.into_inner());
        db::manager().remove_connection(&name);
        registered.remove(&name);
    }
}
