//! Multi-tenancy for Laravel Rust: tenant identification,
//! per-tenant database connections, and scoped cache, storage,
//! session, Redis, and queue names.
//!
//! Tenants live in the central database's `tenants` table. Each tenant
//! gets a runtime database connection (`tenant_<id>`), identified by
//! domain, subdomain, header, or path through the [`IdentifyTenant`]
//! middleware, and cache, storage, session, Redis, and queue names
//! scope to the tenant.
//!
//! The API is split by concept. [`Tenancy`] is the entry point
//! (configuration plus accessors); the work lives on one class per
//! concern:
//!
//! - [`Tenants`] - the registry: find, list, create, delete, ids
//!   (`tenancy.tenants()`)
//! - [`TenantDomains`] - secondary domains (`tenancy.domains()`)
//! - [`TenantDatabases`] - connection names, URLs, registration
//!   (`tenancy.databases()`)
//! - [`TenantContext`] - current tenant, `run_as` (`tenancy.context()`)
//! - [`TenantQueue`] - queue names and dispatch (`tenancy.queue()`)
//! - [`TenantRedis`] - Redis keys and commands (`tenancy.redis()`)
//! - [`TenantCache`], [`TenantStorage`], [`TenantStore`],
//!   [`TenantSession`] - scoped data plane (`tenancy.cache()`, ...)
//!
//! Install the provider, then identify tenants on the routes that
//! serve them:
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(rupirate_tenancy::TenancyServiceProvider);
//! })
//! ```
//!
//! ```ignore
//! route.middleware(IdentifyTenant).group(|route| {
//!     route.get("/dashboard", dashboard::show);
//! });
//! ```

pub mod cache;
pub mod commands;
pub mod config;
pub mod context;
pub mod databases;
pub mod dispatch;
pub mod domains;
pub mod events;
pub mod ids;
pub mod middleware;
pub mod models;
pub mod provider;
pub mod redis;
pub mod session;
pub mod storage;
pub mod store;
pub mod tenancy;
pub mod tenants;

pub use cache::TenantCache;
pub use config::TenancyConfig;
pub use context::TenantContext;
pub use databases::TenantDatabases;
pub use dispatch::TenantQueue;
pub use domains::TenantDomains;
pub use events::{TenantCreated, TenantDeleted, TenantMigrated};
pub use middleware::{tenant_group, IdentifyTenant, RequireTenant};
pub use models::{Tenant, TenantDomain};
pub use provider::TenancyServiceProvider;
pub use redis::TenantRedis;
pub use session::TenantSession;
pub use storage::TenantStorage;
pub use store::TenantStore;
pub use tenancy::{validate_tenant_id, CreateOptions, Tenancy, TENANT_CONTEXT_KEY};
pub use tenants::Tenants;
