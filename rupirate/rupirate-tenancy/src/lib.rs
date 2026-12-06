//! Multi-tenancy for Laravel Rust, in the spirit of stancl/tenancy.
//!
//! Tenants live in the central database's `tenants` table. Each tenant
//! gets a runtime database connection (`tenant_<id>`), identified by
//! domain, subdomain, or header through the [`IdentifyTenant`]
//! middleware, and cache, storage, and queue names scope to the tenant
//! through [`TenantCache`], [`TenantStorage`], and
//! [`Tenancy::queue_name`].
//!
//! Install the provider, then identify tenants on the routes that serve
//! them:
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
pub mod dispatch;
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

pub use cache::TenantCache;
pub use config::TenancyConfig;
pub use events::{TenantCreated, TenantDeleted, TenantMigrated};
pub use middleware::{tenant_group, IdentifyTenant, RequireTenant};
pub use models::{Tenant, TenantDomain};
pub use provider::TenancyServiceProvider;
pub use session::TenantSession;
pub use storage::TenantStorage;
pub use store::TenantStore;
pub use tenancy::{validate_tenant_id, CreateOptions, Tenancy, TENANT_CONTEXT_KEY};
