//! The `Tenancy` entry point: configuration, the central connection,
//! and accessors for the concept classes that do the work.
//!
//! Tenants live in the central database's `tenants` table. Each tenant
//! gets a runtime database connection named `{prefix}{id}`, and the
//! current tenant travels in the request context (`tenant`), which
//! queued jobs and workflows inherit from the code that dispatched
//! them.
//!
//! The API is split by concept, one class per concern, reached
//! through accessors on this service:
//!
//! | Accessor | Class | Concern |
//! |---|---|
//! | [`Tenancy::tenants`] | [`Tenants`] | Tenant registry: find, list, create, delete, id generation |
//! | [`Tenancy::domains`] | [`TenantDomains`] | Secondary domains: add, remove, list, resolve |
//! | [`Tenancy::databases`] | [`TenantDatabases`] | Connection names, URLs, derived names, registration |
//! | [`Tenancy::context`] | [`TenantContext`] | Current tenant: initialize, forget, `run_as` |
//! | [`Tenancy::queue`] | [`TenantQueue`] | Per-tenant queue names and dispatch |
//! | [`Tenancy::redis`] | [`TenantRedis`] | Tenant-scoped Redis keys and commands |
//! | [`Tenancy::cache`] | [`TenantCache`](crate::TenantCache) | Tenant-scoped cache |
//! | [`Tenancy::storage`] | [`TenantStorage`](crate::TenantStorage) | Tenant-scoped file storage |
//! | [`Tenancy::store`] | [`TenantStore`](crate::TenantStore) | Key-value store on the tenant's database |
//! | [`Tenancy::session`] | [`TenantSession`](crate::TenantSession) | Tenant-scoped session keys |
//!
//! Identification itself is the
//! [`IdentifyTenant`](crate::IdentifyTenant) middleware (with
//! [`RequireTenant`](crate::RequireTenant) and
//! [`tenant_group`](crate::tenant_group) for tenant-only routes).
//!
//! The service never holds the current tenant in a field: a
//! singleton's fields must never hold per-request data. The context
//! value is the single source of truth. The central connection name
//! is captured once, when the service is constructed (at provider
//! boot, before any `using_connection` override exists), and every
//! central lookup uses that stored name, so central lookups keep
//! working inside [`TenantContext::run_as`].
//!
//! Before 0.6.0 every operation above was a method on `Tenancy`
//! itself. Those methods remain as deprecated aliases delegating to
//! the concept classes, so existing code keeps compiling with a
//! warning naming the replacement.

use std::collections::HashSet;
use std::future::Future;
use std::sync::{Arc, RwLock};

use laravel::db;

use crate::config::TenancyConfig;
use crate::context::TenantContext;
use crate::databases::TenantDatabases;
use crate::dispatch::TenantQueue;
use crate::domains::TenantDomains;
use crate::models::{Tenant, TenantDomain};
use crate::redis::TenantRedis;
use crate::tenants::Tenants;

/// The context key the current tenant id is stored under.
pub const TENANT_CONTEXT_KEY: &str = "tenant";

/// Options for [`Tenants::create_with_options`].
#[derive(Clone, Copy, Debug, Default)]
pub struct CreateOptions {
    /// Allow a SQLite tenant database file outside the configured
    /// [`TenancyConfig::database_directory`]. The same-file check
    /// still applies: the file may never be another tenant's database.
    pub allow_outside_directory: bool,
}

/// Validate a tenant id: a lowercase slug, `[a-z0-9][a-z0-9_-]*`, at
/// most 64 characters. Empty ids, `.`, `..`, `/`, `\`, `:`,
/// whitespace, and uppercase are all rejected, because the id is used
/// as a database connection name, a cache-key segment, and a
/// storage-path segment.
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

/// Shared state behind [`Tenancy`] and every concept class. Cloning
/// clones the `Arc`, never the state, so the registered-connection
/// set and the central connection name are always the ones the
/// provider booted with.
pub(crate) struct Inner {
    pub(crate) config: TenancyConfig,
    /// Captured at construction (provider boot) and re-asserted by
    /// the provider at boot. Central lookups use this name, never the
    /// ambient default, which inside `run_as` is the tenant's.
    pub(crate) central_connection: RwLock<String>,
    /// Connections already registered with the `DatabaseManager`, by
    /// name: each tenant registers exactly once per process.
    pub(crate) registered: RwLock<HashSet<String>>,
}

/// The tenancy service, registered as a singleton by the provider.
///
/// This is the entry point, not the whole API: resolve it once, then
/// work through its concept accessors. Cheap to clone; clones share
/// the same state.
#[derive(Clone)]
pub struct Tenancy {
    pub(crate) inner: Arc<Inner>,
}

impl Tenancy {
    pub fn new(config: TenancyConfig) -> Self {
        Self {
            inner: Arc::new(Inner {
                central_connection: RwLock::new(db::manager().default_connection_name()),
                config,
                registered: RwLock::new(HashSet::new()),
            }),
        }
    }

    /// The package's configuration.
    pub fn config(&self) -> &TenancyConfig {
        &self.inner.config
    }

    /// The central connection name captured at construction.
    pub fn central_connection_name(&self) -> String {
        self.inner
            .central_connection
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Re-assert the central connection name (called by the provider
    /// at boot, when no `using_connection` override can be active).
    pub fn set_central_connection_name(&self, name: String) {
        *self
            .inner
            .central_connection
            .write()
            .unwrap_or_else(|error| error.into_inner()) = name;
    }

    /// The tenant registry: find, list, create, delete, generate ids.
    pub fn tenants(&self) -> Tenants {
        Tenants::new(self.clone())
    }

    /// Secondary tenant domains: add, remove, list, resolve.
    pub fn domains(&self) -> TenantDomains {
        TenantDomains::new(self.clone())
    }

    /// Tenant databases: connection names, URLs, derived names,
    /// runtime connection registration.
    pub fn databases(&self) -> TenantDatabases {
        TenantDatabases::new(self.clone())
    }

    /// The current-tenant context: initialize, forget, `run_as`.
    pub fn context(&self) -> TenantContext {
        TenantContext::new(self.clone())
    }

    /// Per-tenant queues: queue names and tenant-aware dispatch.
    pub fn queue(&self) -> TenantQueue {
        TenantQueue::new(self.clone())
    }

    /// Tenant-scoped Redis, using the configured cache prefix as the
    /// key prefix. Key prefixing always works; the command methods
    /// need this crate's `redis` feature.
    pub fn redis(&self) -> TenantRedis {
        TenantRedis::with_prefix(self.inner.config.cache_prefix.clone())
    }

    /// Tenant-scoped cache, on the default store, using the
    /// configured cache prefix.
    pub fn cache(&self) -> crate::TenantCache {
        crate::TenantCache::with_prefix(self.inner.config.cache_prefix.clone())
    }

    /// Tenant-scoped storage, on the configured disk.
    pub fn storage(&self) -> crate::TenantStorage {
        crate::TenantStorage::new(
            &self.inner.config.storage_disk,
            &self.inner.config.storage_prefix,
        )
    }

    /// The key-value store on the current tenant's database.
    pub fn store(&self) -> crate::TenantStore {
        crate::TenantStore::new(self)
    }

    /// Tenant-scoped session keys over a framework session taken as a
    /// handler argument.
    pub fn session(&self, session: laravel::session::Session) -> crate::TenantSession {
        crate::TenantSession::from_session(session)
    }

    // Deprecated pre-0.6.0 aliases, delegating to the concept classes.

    /// The current tenant's id, from the request context, if any.
    #[deprecated(since = "0.6.0", note = "use `TenantContext::current_id()`")]
    pub fn current_id() -> Option<String> {
        TenantContext::current_id()
    }

    /// The current tenant's record, from the central database.
    #[deprecated(since = "0.6.0", note = "use `tenancy.context().current()`")]
    pub async fn current(&self) -> laravel::Result<Option<Tenant>> {
        self.context().current().await
    }

    /// The runtime connection name for a tenant.
    #[deprecated(
        since = "0.6.0",
        note = "use `tenancy.databases().connection_name(tenant)`"
    )]
    pub fn connection_name(&self, tenant: &Tenant) -> String {
        self.databases().connection_name(tenant)
    }

    /// The database URL for a tenant.
    #[deprecated(since = "0.6.0", note = "use `tenancy.databases().url(tenant)`")]
    pub fn database_url(&self, tenant: &Tenant) -> String {
        self.databases().url(tenant)
    }

    /// The queue name for a tenant's jobs.
    #[deprecated(since = "0.6.0", note = "use `tenancy.queue().name(tenant)`")]
    pub fn queue_name(&self, tenant: &Tenant) -> String {
        self.queue().name(tenant)
    }

    /// Find a tenant by id, on the central connection.
    #[deprecated(since = "0.6.0", note = "use `tenancy.tenants().find(id)`")]
    pub async fn find(&self, id: &str) -> laravel::Result<Option<Tenant>> {
        self.tenants().find(id).await
    }

    /// Find a tenant by domain, on the central connection.
    #[deprecated(since = "0.6.0", note = "use `tenancy.domains().find_tenant(domain)`")]
    pub async fn find_by_domain(&self, domain: &str) -> laravel::Result<Option<Tenant>> {
        self.domains().find_tenant(domain).await
    }

    /// Add a secondary domain for a tenant.
    #[deprecated(
        since = "0.6.0",
        note = "use `tenancy.domains().add(tenant_id, domain)`"
    )]
    pub async fn add_domain(&self, tenant_id: &str, domain: &str) -> laravel::Result<TenantDomain> {
        self.domains().add(tenant_id, domain).await
    }

    /// Remove a secondary domain.
    #[deprecated(since = "0.6.0", note = "use `tenancy.domains().remove(domain)`")]
    pub async fn remove_domain(&self, domain: &str) -> laravel::Result<()> {
        self.domains().remove(domain).await
    }

    /// Every secondary domain of a tenant.
    #[deprecated(since = "0.6.0", note = "use `tenancy.domains().list(tenant_id)`")]
    pub async fn domains_of(&self, tenant_id: &str) -> laravel::Result<Vec<String>> {
        self.domains().list(tenant_id).await
    }

    /// The database name derived from a tenant id.
    #[deprecated(since = "0.6.0", note = "use `tenancy.databases().derived_name(id)`")]
    pub fn derived_database_name(&self, id: &str) -> String {
        self.databases().derived_name(id)
    }

    /// The database URL for the database derived from a tenant id.
    #[deprecated(since = "0.6.0", note = "use `tenancy.databases().derived_url(id)`")]
    pub fn derived_database_url(&self, id: &str) -> String {
        self.databases().derived_url(id)
    }

    /// Create a tenant record whose database is the derived one.
    #[deprecated(
        since = "0.6.0",
        note = "use `tenancy.tenants().create_with_derived_database(id, domain)`"
    )]
    pub async fn create_with_derived_database(
        &self,
        id: &str,
        domain: &str,
    ) -> laravel::Result<Tenant> {
        self.tenants()
            .create_with_derived_database(id, domain)
            .await
    }

    /// Every tenant, on the central connection.
    #[deprecated(since = "0.6.0", note = "use `tenancy.tenants().all()`")]
    pub async fn all(&self) -> laravel::Result<Vec<Tenant>> {
        self.tenants().all().await
    }

    /// Create a tenant record on the central connection.
    #[deprecated(
        since = "0.6.0",
        note = "use `tenancy.tenants().create(id, domain, database)`"
    )]
    pub async fn create(&self, id: &str, domain: &str, database: &str) -> laravel::Result<Tenant> {
        self.tenants().create(id, domain, database).await
    }

    /// Create a tenant record, with options.
    #[deprecated(
        since = "0.6.0",
        note = "use `tenancy.tenants().create_with_options(id, domain, database, options)`"
    )]
    pub async fn create_with_options(
        &self,
        id: &str,
        domain: &str,
        database: &str,
        options: CreateOptions,
    ) -> laravel::Result<Tenant> {
        self.tenants()
            .create_with_options(id, domain, database, options)
            .await
    }

    /// Make a tenant current for the rest of the request.
    #[deprecated(since = "0.6.0", note = "use `tenancy.context().initialize(tenant)`")]
    pub async fn initialize(&self, tenant: &Tenant) -> laravel::Result<()> {
        self.context().initialize(tenant).await
    }

    /// Register a tenant's database connection, once per process.
    #[deprecated(since = "0.6.0", note = "use `tenancy.databases().register(tenant)`")]
    pub async fn register_connection(&self, tenant: &Tenant) {
        self.databases().register(tenant).await
    }

    /// Register every tenant's connection.
    #[deprecated(since = "0.6.0", note = "use `tenancy.databases().register_all()`")]
    pub async fn register_all(&self) -> laravel::Result<()> {
        self.databases().register_all().await
    }

    /// Run `future` as a tenant.
    #[deprecated(
        since = "0.6.0",
        note = "use `tenancy.context().run_as(tenant, future)`"
    )]
    pub async fn run_as<F: Future>(
        &self,
        tenant: &Tenant,
        future: F,
    ) -> laravel::Result<F::Output> {
        self.context().run_as(tenant, future).await
    }

    /// Re-enter the tenant a job is already running as.
    #[deprecated(
        since = "0.6.0",
        note = "use `tenancy.context().run_as_current(future)`"
    )]
    pub async fn run_as_current<F: Future>(&self, future: F) -> laravel::Result<F::Output> {
        self.context().run_as_current(future).await
    }

    /// Stop being a tenant.
    #[deprecated(since = "0.6.0", note = "use `tenancy.context().forget(tenant)`")]
    pub async fn forget(&self, tenant: &Tenant) -> laravel::Result<()> {
        self.context().forget(tenant).await
    }

    /// Delete a tenant.
    #[deprecated(since = "0.6.0", note = "use `tenancy.tenants().delete(tenant)`")]
    pub async fn delete(&self, tenant: &Tenant) -> laravel::Result<()> {
        self.tenants().delete(tenant).await
    }

    /// Dispatch a job to the current tenant's queue.
    #[deprecated(since = "0.6.0", note = "use `tenancy.queue().dispatch(job)`")]
    pub async fn dispatch<J: laravel::queue::Job>(
        &self,
        job: J,
    ) -> laravel::Result<Option<laravel::queue::JobId>> {
        self.queue().dispatch(job).await
    }

    /// Generate a tenant id: a UUID v4 string.
    #[deprecated(since = "0.6.0", note = "use `Tenants::generate_id()`")]
    pub fn generate_id() -> String {
        Tenants::generate_id()
    }

    /// The Redis key for `key` under the current tenant, with the
    /// default prefix. Prefer [`Tenancy::redis`], which honours the
    /// configured `TENANCY_CACHE_PREFIX`.
    #[deprecated(since = "0.6.0", note = "use `tenancy.redis().key(key)`")]
    pub fn redis_key(key: &str) -> String {
        TenantRedis::new().key(key)
    }
}
