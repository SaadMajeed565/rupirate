//! The `Tenancy` service: tenant records, connection switching, and the
//! current tenant.
//!
//! Tenants live in the central database's `tenants` table. Each tenant
//! gets a runtime database connection named `{prefix}{id}` (registered
//! once, via the framework's `DatabaseManager`), and the current tenant
//! travels in the request context (`tenant`), which queued jobs and
//! workflows inherit from the code that dispatched them.
//!
//! The service never holds the current tenant in a field: a singleton's
//! fields must never hold per-request data. The context value is the
//! single source of truth; [`Tenancy::current`] loads the record from it.
//!
//! The central connection name is captured once, when the service is
//! constructed (at provider boot, before any `using_connection` override
//! exists), and every central lookup uses that stored name. Central
//! lookups therefore query the central database even inside
//! [`Tenancy::run_as`], where the ambient default connection is the
//! tenant's.

use std::collections::HashSet;
use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::sync::RwLock;

use laravel::config::database::ConnectionConfig;
use laravel::context;
use laravel::db;
use laravel::model::create;

use crate::config::TenancyConfig;
use crate::models::{Tenant, TenantDomain};

/// The context key the current tenant id is stored under.
pub const TENANT_CONTEXT_KEY: &str = "tenant";

/// Options for [`Tenancy::create_with_options`].
#[derive(Clone, Copy, Debug, Default)]
pub struct CreateOptions {
    /// Allow a SQLite tenant database file outside the configured
    /// [`TenancyConfig::database_directory`]. The same-file check still
    /// applies: the file may never be another tenant's database.
    pub allow_outside_directory: bool,
}

/// Validate a tenant id: a lowercase slug, `[a-z0-9][a-z0-9_-]*`, at
/// most 64 characters. Empty ids, `.`, `..`, `/`, `\`, `:`, whitespace,
/// and uppercase are all rejected, because the id is used as a database
/// connection name, a cache-key segment, and a storage-path segment.
pub fn validate_tenant_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("invalid tenant id: the id must not be empty".to_owned());
    }
    if id.len() > 64 {
        return Err(format!(
            "invalid tenant id `{id}`: at most 64 characters, got {}",
            id.len()
        ));
    }
    let mut chars = id.chars();
    let first = chars.next().unwrap_or_default();
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return Err(format!(
            "invalid tenant id `{id}`: the first character must be a lowercase letter or digit"
        ));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(format!(
            "invalid tenant id `{id}`: only lowercase letters, digits, `-`, and `_` are allowed"
        ));
    }
    Ok(())
}

/// Normalize a domain for matching and storage: lowercase, with any
/// trailing dots stripped (`ACME.EXAMPLE.COM.` → `acme.example.com`).
/// DNS names are case-insensitive and a trailing dot is the same name,
/// so lookups must not depend on either.
pub(crate) fn normalize_domain(domain: &str) -> String {
    domain.trim_end_matches('.').to_ascii_lowercase()
}

/// Resolve a path lexically (`.` and `..` resolved, no filesystem
/// access) and make it absolute against the working directory when it
/// is relative.
fn resolve_lexical(path: &Path) -> laravel::Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| {
                laravel::Error::msg(format!(
                    "tenancy: could not resolve a relative path: {error}"
                ))
            })?
            .join(path)
    };
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(segment) => out.push(segment),
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
        }
    }
    Ok(out)
}

/// The SQLite file a `sqlite://...` URL points at, resolved lexically,
/// or `None` when the value is not a SQLite file URL (`:memory:` and
/// bare template names have no file).
fn sqlite_file_of(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("sqlite://")?;
    let path = rest.split(['?', '#']).next().unwrap_or("");
    if path.is_empty() || path == ":memory:" {
        return None;
    }
    resolve_lexical(Path::new(path)).ok()
}

/// The tenancy service, registered as a singleton by the provider.
pub struct Tenancy {
    config: TenancyConfig,
    /// The central connection name, captured at construction (provider
    /// boot, before any `using_connection` override exists) and
    /// re-asserted by the provider at boot. Central lookups use this
    /// name, never `db::manager().default_connection_name()`, which
    /// inside `run_as` returns the tenant connection.
    central_connection: RwLock<String>,
    /// Connections already registered with the `DatabaseManager`, by name.
    /// A tenant's connection is registered exactly once per process:
    /// `register_connection` holds the write lock across the
    /// check-and-add, and `add_connection` replaces an existing entry.
    registered: RwLock<HashSet<String>>,
}

impl Tenancy {
    pub fn new(config: TenancyConfig) -> Self {
        Self {
            central_connection: RwLock::new(db::manager().default_connection_name()),
            config,
            registered: RwLock::new(HashSet::new()),
        }
    }

    /// The package's configuration.
    pub fn config(&self) -> &TenancyConfig {
        &self.config
    }

    /// The central connection name captured at construction. Central
    /// lookups (`find`, `find_by_domain`, `all`, `current`, `create`)
    /// always use this name.
    pub fn central_connection_name(&self) -> String {
        self.central_connection
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Re-assert the central connection name (called by the provider at
    /// boot, when no `using_connection` override can be active).
    pub fn set_central_connection_name(&self, name: String) {
        *self
            .central_connection
            .write()
            .unwrap_or_else(|error| error.into_inner()) = name;
    }

    /// The current tenant's id, from the request context, if any.
    pub fn current_id() -> Option<String> {
        context::get::<String>(TENANT_CONTEXT_KEY)
    }

    /// The current tenant's record, from the central database, if any.
    /// Queries the stored central connection, so it works inside
    /// [`Tenancy::run_as`].
    pub async fn current(&self) -> laravel::Result<Option<Tenant>> {
        match Self::current_id() {
            Some(id) => self.find(&id).await,
            None => Ok(None),
        }
    }

    /// The runtime connection name for a tenant (`tenant_acme`, ...).
    pub fn connection_name(&self, tenant: &Tenant) -> String {
        format!("{}{}", self.config.connection_prefix, tenant.id)
    }

    /// The database URL for a tenant: the stored value when it is already a
    /// URL, otherwise the configured template with `{tenant}` replaced.
    pub fn database_url(&self, tenant: &Tenant) -> String {
        if tenant.database.contains("://") {
            return tenant.database.clone();
        }
        if self.config.database_url_template.is_empty() {
            return tenant.database.clone();
        }
        self.config
            .database_url_template
            .replace("{tenant}", &tenant.id)
            .replace("{id}", &tenant.id)
    }

    /// The queue name for a tenant's jobs (`tenant-acme`, ...).
    pub fn queue_name(&self, tenant: &Tenant) -> String {
        format!("{}{}", self.config.queue_prefix, tenant.id)
    }

    /// Tenant-scoped cache, on the default store, using the configured
    /// cache prefix.
    pub fn cache(&self) -> crate::TenantCache {
        crate::TenantCache::with_prefix(self.config.cache_prefix.clone())
    }

    /// Tenant-scoped storage, on the configured disk.
    pub fn storage(&self) -> crate::TenantStorage {
        crate::TenantStorage::new(&self.config.storage_disk, &self.config.storage_prefix)
    }

    /// Find a tenant by id, on the central connection.
    pub async fn find(&self, id: &str) -> laravel::Result<Option<Tenant>> {
        let central = self.central_connection_name();
        Tenant::query()
            .connection(central)
            .filter(Tenant::id.eq(id.to_owned()))
            .first()
            .await
    }

    /// Find a tenant by domain, on the central connection. The lookup
    /// domain is normalized (lowercased, trailing dot stripped) before
    /// matching, so `ACME.EXAMPLE.COM` and `acme.example.com.` match a
    /// stored `acme.example.com`. The tenant's legacy single `domain`
    /// is checked first; when it misses, the `tenant_domains` table is
    /// checked, so a secondary domain added with [`Tenancy::add_domain`]
    /// also identifies the tenant.
    pub async fn find_by_domain(&self, domain: &str) -> laravel::Result<Option<Tenant>> {
        let central = self.central_connection_name();
        let normalized = normalize_domain(domain);
        if let Some(tenant) = Tenant::query()
            .connection(central.clone())
            .filter(Tenant::domain.eq(normalized.clone()))
            .first()
            .await?
        {
            return Ok(Some(tenant));
        }
        let Some(row) = TenantDomain::query()
            .connection(central)
            .filter(TenantDomain::domain.eq(normalized))
            .first()
            .await?
        else {
            return Ok(None);
        };
        self.find(&row.tenant_id).await
    }

    /// Add a secondary domain for a tenant, on the central connection.
    ///
    /// The tenant must exist and the domain is normalized (lowercased,
    /// trailing dot stripped) before storage. Adding a domain that is
    /// already a secondary domain, or already a tenant's legacy domain,
    /// is an error, so one domain never identifies two tenants. Like
    /// [`Tenancy::create`], adding a domain while a tenant is current
    /// is refused: the central registry must never be written from a
    /// tenant context.
    pub async fn add_domain(&self, tenant_id: &str, domain: &str) -> laravel::Result<TenantDomain> {
        if let Some(current) = Self::current_id() {
            return Err(laravel::Error::msg(format!(
                "tenancy: cannot add a domain while tenant `{current}` is current; \
                 manage domains from central code, outside `run_as`"
            )));
        }
        if self.find(tenant_id).await?.is_none() {
            return Err(laravel::Error::msg(format!(
                "no tenant with id `{tenant_id}`"
            )));
        }
        let domain = normalize_domain(domain);
        if domain.is_empty() {
            return Err(laravel::Error::msg(
                "invalid domain: the domain must not be empty".to_owned(),
            ));
        }
        let central = self.central_connection_name();
        if TenantDomain::query()
            .connection(central.clone())
            .filter(TenantDomain::domain.eq(domain.clone()))
            .first()
            .await?
            .is_some()
        {
            return Err(laravel::Error::msg(format!(
                "domain `{domain}` is already a secondary domain of a tenant"
            )));
        }
        if Tenant::query()
            .connection(central.clone())
            .filter(Tenant::domain.eq(domain.clone()))
            .first()
            .await?
            .is_some()
        {
            return Err(laravel::Error::msg(format!(
                "domain `{domain}` is already the domain of a tenant"
            )));
        }
        let row = db::using_connection(central, async {
            create!(TenantDomain {
                tenant_id: tenant_id.to_owned(),
                domain,
            })
            .await
        })
        .await;
        if let Ok(row) = &row {
            log::info!(
                "tenancy: domain `{}` added for tenant `{}`",
                row.domain,
                row.tenant_id
            );
        }
        row
    }

    /// Remove a secondary domain, on the central connection. The
    /// tenant's legacy single `domain` is never removed by this: it
    /// lives on the `tenants` row itself. Removing a domain that is not
    /// a secondary domain of any tenant is an error.
    pub async fn remove_domain(&self, domain: &str) -> laravel::Result<()> {
        if let Some(current) = Self::current_id() {
            return Err(laravel::Error::msg(format!(
                "tenancy: cannot remove a domain while tenant `{current}` is current; \
                 manage domains from central code, outside `run_as`"
            )));
        }
        let domain = normalize_domain(domain);
        let central = self.central_connection_name();
        let Some(row) = TenantDomain::query()
            .connection(central.clone())
            .filter(TenantDomain::domain.eq(domain.clone()))
            .first()
            .await?
        else {
            return Err(laravel::Error::msg(format!(
                "no secondary domain `{domain}`"
            )));
        };
        db::using_connection(central, async { row.delete().await }).await?;
        log::info!("tenancy: secondary domain `{domain}` removed");
        Ok(())
    }

    /// Every secondary domain of a tenant, on the central connection,
    /// in domain order. The tenant's legacy single `domain` is not
    /// included: it lives on the `tenants` row itself.
    pub async fn domains_of(&self, tenant_id: &str) -> laravel::Result<Vec<String>> {
        let central = self.central_connection_name();
        let rows = TenantDomain::query()
            .connection(central)
            .filter(TenantDomain::tenant_id.eq(tenant_id.to_owned()))
            .order_by(TenantDomain::domain.asc())
            .get()
            .await?;
        Ok(rows.into_iter().map(|row| row.domain).collect())
    }

    /// The database name derived from a tenant id: the configured
    /// `database_name_prefix`, the id, and the configured
    /// `database_name_suffix` (`{prefix}{id}{suffix}`). Both are empty
    /// by default, so derivation is opt-in and the derived name is the
    /// id itself until an application configures a prefix or suffix.
    pub fn derived_database_name(&self, id: &str) -> String {
        format!(
            "{}{}{}",
            self.config.database_name_prefix, id, self.config.database_name_suffix
        )
    }

    /// The database URL for the database derived from a tenant id.
    /// When `database_url_template` is configured, the template with
    /// `{tenant}` (and `{id}`) replaced by the DERIVED name; otherwise
    /// a SQLite file URL under the configured `database_directory`:
    /// `sqlite://{database_directory}/{derived}.db?mode=rwc`.
    pub fn derived_database_url(&self, id: &str) -> String {
        let name = self.derived_database_name(id);
        if !self.config.database_url_template.is_empty() {
            return self
                .config
                .database_url_template
                .replace("{tenant}", &name)
                .replace("{id}", &name);
        }
        format!(
            "sqlite://{}/{name}.db?mode=rwc",
            self.config.database_directory
        )
    }

    /// Create a tenant record whose database is the derived one (see
    /// [`Tenancy::derived_database_url`]). The tenant id must be a
    /// lowercase slug (see [`validate_tenant_id`]) and so must the
    /// DERIVED name: a configured prefix or suffix that produces an
    /// invalid name is an error instead of a stored tenant. The derived
    /// file is under the database directory by construction, so
    /// confinement holds, and the same-file check in the underlying
    /// [`Tenancy::create`] still runs.
    pub async fn create_with_derived_database(
        &self,
        id: &str,
        domain: &str,
    ) -> laravel::Result<Tenant> {
        validate_tenant_id(id).map_err(laravel::Error::msg)?;
        let derived = self.derived_database_name(id);
        validate_tenant_id(&derived).map_err(|error| {
            laravel::Error::msg(format!(
                "tenancy: derived database name `{derived}` for tenant id `{id}` is invalid: {error}"
            ))
        })?;
        let url = self.derived_database_url(id);
        self.create(id, domain, &url).await
    }

    /// Every tenant, on the central connection.
    pub async fn all(&self) -> laravel::Result<Vec<Tenant>> {
        let central = self.central_connection_name();
        Tenant::query()
            .connection(central)
            .order_by(Tenant::id.asc())
            .get()
            .await
    }

    /// Validate a tenant's `database` value before it is stored.
    ///
    /// Bare names (no `://`, e.g. a configured template name) and
    /// `sqlite::memory:` pass through — the template is app-controlled
    /// and an in-memory database has no file to confine. Non-SQLite URLs
    /// (Postgres, MySQL, ...) pass through, because a URL is their only
    /// form. A SQLite file URL must resolve under the configured
    /// `database_directory` unless `allow_outside_directory` is set, and
    /// must never name another tenant's database file.
    async fn validate_tenant_database_url(
        &self,
        database: &str,
        allow_outside_directory: bool,
    ) -> laravel::Result<()> {
        // Only SQLite file URLs are confined. Bare names (no `://`, e.g.
        // a configured template name) and `sqlite::memory:` pass
        // through, as do non-SQLite URLs (Postgres, MySQL, ...), for
        // which a URL is the only form.
        let Some(rest) = database.strip_prefix("sqlite://") else {
            return Ok(());
        };
        let path = rest.split(['?', '#']).next().unwrap_or("");
        if path == ":memory:" {
            return Ok(());
        }
        if path.is_empty() {
            return Err(laravel::Error::msg(format!(
                "invalid SQLite database URL `{database}`: no file path"
            )));
        }
        let file = resolve_lexical(Path::new(path))?;
        if !allow_outside_directory {
            let directory = resolve_lexical(Path::new(&self.config.database_directory))?;
            if !file.starts_with(&directory) {
                return Err(laravel::Error::msg(format!(
                    "tenancy: database URL `{database}` is outside the tenant database \
                     directory `{}`; use `create_with_options` with \
                     `allow_outside_directory` (or `tenants:create --allow-outside-directory`) \
                     to allow it explicitly",
                    self.config.database_directory
                )));
            }
        }
        for other in self.all().await? {
            let other_url = self.database_url(&other);
            if let Some(other_file) = sqlite_file_of(&other_url) {
                if other_file == file {
                    return Err(laravel::Error::msg(format!(
                        "tenancy: database URL `{database}` names the database file \
                         already used by tenant `{}`",
                        other.id
                    )));
                }
            }
        }
        Ok(())
    }

    /// Create a tenant record on the central connection.
    ///
    /// The tenant id must be a lowercase slug (see
    /// [`validate_tenant_id`]); the domain is normalized (lowercased,
    /// trailing dot stripped) before storage; a SQLite `database` URL
    /// must live under the configured database directory and must not
    /// name another tenant's file (see `create_with_options` to allow an
    /// outside-directory file explicitly).
    ///
    /// Creating a tenant while a tenant is current — inside
    /// [`Tenancy::run_as`], in a tenant request, or in a job running as
    /// a tenant — is refused: the central registry must never be written
    /// from a tenant context. The insert itself runs under the stored
    /// central connection, so it lands on central even when the ambient
    /// default connection has been overridden.
    pub async fn create(&self, id: &str, domain: &str, database: &str) -> laravel::Result<Tenant> {
        self.create_with_options(id, domain, database, CreateOptions::default())
            .await
    }

    /// Create a tenant record, as [`Tenancy::create`], with options.
    /// `allow_outside_directory` permits a SQLite database file outside
    /// the configured database directory; the file must still not be
    /// another tenant's database.
    pub async fn create_with_options(
        &self,
        id: &str,
        domain: &str,
        database: &str,
        options: CreateOptions,
    ) -> laravel::Result<Tenant> {
        validate_tenant_id(id).map_err(laravel::Error::msg)?;
        if let Some(current) = Self::current_id() {
            return Err(laravel::Error::msg(format!(
                "tenancy: cannot create a tenant while tenant `{current}` is current; \
                 create tenants from central code, outside `run_as`"
            )));
        }
        let domain = normalize_domain(domain);
        self.validate_tenant_database_url(database, options.allow_outside_directory)
            .await?;
        let central = self.central_connection_name();
        let tenant = db::using_connection(central, async {
            create!(Tenant {
                id: id.to_owned(),
                domain,
                database: database.to_owned(),
            })
            .await
        })
        .await;
        if let Ok(tenant) = &tenant {
            log::info!(
                "tenancy: tenant `{}` created (domain `{}`)",
                tenant.id,
                tenant.domain
            );
            // A listener that fails does not fail the create: the event
            // is a notification, not part of the write.
            if let Err(error) = laravel::event::dispatch(crate::events::TenantCreated {
                tenant: tenant.clone(),
            })
            .await
            {
                log::warn!("tenancy: TenantCreated dispatch failed: {error}");
            }
        }
        tenant
    }

    /// Make a tenant current for the rest of the request (or command):
    /// register its database connection if needed and store its id in the
    /// context. It does not switch the default connection — use
    /// [`Tenancy::run_as`] (or the `IdentifyTenant` middleware) for that.
    pub async fn initialize(&self, tenant: &Tenant) -> laravel::Result<()> {
        self.register_connection(tenant).await;
        context::add(TENANT_CONTEXT_KEY, tenant.id.clone());
        log::debug!("tenancy: tenant `{}` initialized", tenant.id);
        Ok(())
    }

    /// Register a tenant's database connection with the `DatabaseManager`,
    /// once per process. Registering is cheap — pools connect lazily — so
    /// the provider calls [`Tenancy::register_all`] at boot; a tenant whose
    /// connection is already registered is a no-op.
    pub async fn register_connection(&self, tenant: &Tenant) {
        let name = self.connection_name(tenant);
        let url = self.database_url(tenant);
        let mut registered = self
            .registered
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if !registered.contains(&name) {
            db::manager().add_connection(name.clone(), ConnectionConfig::new(url));
            registered.insert(name);
        }
    }

    /// Register every tenant's connection. Best effort: tenants whose
    /// connection can't be registered are skipped (the provider logs them),
    /// and a central database that isn't migrated yet fails the whole call
    /// — the provider treats that as "no tenants yet".
    pub async fn register_all(&self) -> laravel::Result<()> {
        for tenant in self.all().await? {
            self.register_connection(&tenant).await;
        }
        Ok(())
    }

    /// Run `future` as a tenant: initialize it, then swap the default
    /// connection to the tenant's database for the future (models and the
    /// query builder included).
    ///
    /// Jobs do **not** switch databases by themselves: dispatch only
    /// propagates the tenant id in the context. A job that needs the
    /// tenant's database must call [`Tenancy::run_as_current`] (or this
    /// method with the tenant it re-resolved) itself.
    ///
    /// Raw `tokio::spawn` does not inherit the connection override (the
    /// context is task-local): spawned work must use
    /// `laravel::task::spawn`, which does inherit it.
    pub async fn run_as<F: Future>(
        &self,
        tenant: &Tenant,
        future: F,
    ) -> laravel::Result<F::Output> {
        self.initialize(tenant).await?;
        let name = self.connection_name(tenant);
        Ok(db::using_connection(name, future).await)
    }

    /// Re-enter the tenant a job (or any code) is already running as:
    /// read the tenant id from the context, re-resolve the tenant on the
    /// central connection, and run `future` via [`Tenancy::run_as`].
    ///
    /// This is the helper queued jobs use — dispatch propagates only the
    /// tenant id, never a database connection, so a job must call this
    /// itself to get the tenant's database. It errors when no tenant is
    /// current, and when the tenant no longer exists: a job for a deleted
    /// tenant never runs as central.
    pub async fn run_as_current<F: Future>(&self, future: F) -> laravel::Result<F::Output> {
        let Some(id) = Self::current_id() else {
            return Err(laravel::Error::msg(
                "tenancy: no tenant is current; `run_as_current` needs a tenant id \
                 in the context (dispatched while a tenant was current)",
            ));
        };
        let Some(tenant) = self.find(&id).await? else {
            return Err(laravel::Error::msg(format!(
                "tenancy: tenant `{id}` no longer exists; refusing to run as central"
            )));
        };
        self.run_as(&tenant, future).await
    }

    /// Stop being a tenant: remove its runtime connection and clear the
    /// context value. The tenant's database file (if any) is untouched.
    pub async fn forget(&self, tenant: &Tenant) -> laravel::Result<()> {
        let name = self.connection_name(tenant);
        db::manager().remove_connection(&name);
        self.registered
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&name);
        context::forget(TENANT_CONTEXT_KEY);
        log::debug!("tenancy: tenant `{}` forgotten", tenant.id);
        Ok(())
    }

    /// Delete a tenant: remove the central row, forget its runtime
    /// connection, and fire `TenantDeleted`. Refuses when the tenant
    /// being deleted is the current tenant — delete from central code,
    /// outside `run_as`. The database file is untouched. A listener
    /// that fails does not fail the delete.
    pub async fn delete(&self, tenant: &Tenant) -> laravel::Result<()> {
        if Self::current_id().as_deref() == Some(tenant.id.as_str()) {
            return Err(laravel::Error::msg(format!(
                "tenancy: cannot delete tenant `{}` while it is current; forget it first",
                tenant.id
            )));
        }
        let central = self.central_connection_name();
        db::using_connection(central, async { tenant.clone().delete().await }).await?;
        // Remove the runtime connection WITHOUT calling `self.forget`:
        // `forget` clears the current-tenant context, which may belong
        // to a different tenant. Replicate its connection removal only.
        let name = self.connection_name(tenant);
        db::manager().remove_connection(&name);
        self.registered
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&name);
        if let Err(error) = laravel::event::dispatch(crate::events::TenantDeleted {
            tenant: tenant.clone(),
        })
        .await
        {
            log::warn!("tenancy: TenantDeleted dispatch failed: {error}");
        }
        Ok(())
    }
}
