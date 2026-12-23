//! The current tenant: [`TenantContext`].
//!
//! Initializing a tenant, forgetting it, and running code as a tenant.
//! Reached through [`Tenancy::context`](crate::Tenancy::context):
//!
//! ```ignore
//! tenancy.context().run_as(&tenant, async {
//!     // Model queries here use the tenant's database.
//! }).await?;
//! ```
//!
//! The current tenant travels in the request context under the key
//! `tenant` ([`TENANT_CONTEXT_KEY`](crate::TENANT_CONTEXT_KEY)), never
//! in a service field, so it cannot leak across requests. Queued jobs
//! and workflows inherit the id from the code that dispatched them —
//! but dispatch propagates only the id, never a database connection,
//! so a job that needs the tenant's database calls
//! [`TenantContext::run_as_current`] itself.

use std::future::Future;

use laravel::context;
use laravel::db;

use crate::models::Tenant;
use crate::tenancy::TENANT_CONTEXT_KEY;
use crate::Tenancy;

/// The current-tenant context: initialize, forget, `run_as`.
#[derive(Clone)]
pub struct TenantContext {
    tenancy: Tenancy,
}

impl TenantContext {
    pub(crate) fn new(tenancy: Tenancy) -> Self {
        Self { tenancy }
    }

    /// The current tenant's id, from the request context, if any.
    /// Needs no service instance: the context is the source of truth.
    pub fn current_id() -> Option<String> {
        context::get::<String>(TENANT_CONTEXT_KEY)
    }

    /// The current tenant's record, from the central database, if any.
    /// Queries the stored central connection, so it works inside
    /// [`TenantContext::run_as`].
    pub async fn current(&self) -> laravel::Result<Option<Tenant>> {
        match Self::current_id() {
            Some(id) => self.tenancy.tenants().find(&id).await,
            None => Ok(None),
        }
    }

    /// Make a tenant current for the rest of the request (or command):
    /// register its database connection if needed and store its id in
    /// the context. It does not switch the default connection — use
    /// [`TenantContext::run_as`] (or the `IdentifyTenant` middleware)
    /// for that.
    pub async fn initialize(&self, tenant: &Tenant) -> laravel::Result<()> {
        if self.tenancy.databases().connection_name(tenant)
            == self.tenancy.central_connection_name()
        {
            return Err(laravel::Error::msg(format!(
                "tenancy: tenant `{}` would shadow the central connection; change TENANCY_CONNECTION_PREFIX",
                tenant.id
            )));
        }
        self.tenancy.databases().register(tenant).await;
        context::add(TENANT_CONTEXT_KEY, tenant.id.clone());
        log::debug!("tenancy: tenant `{}` initialized", tenant.id);
        Ok(())
    }

    /// Run `future` as a tenant: initialize it, then swap the default
    /// connection to the tenant's database for the future (models and
    /// the query builder included).
    ///
    /// Jobs do **not** switch databases by themselves: dispatch only
    /// propagates the tenant id in the context. A job that needs the
    /// tenant's database must call [`TenantContext::run_as_current`]
    /// (or this method with the tenant it re-resolved) itself.
    ///
    /// Raw `tokio::spawn` does not inherit the connection override (the
    /// context is task-local): spawned work must use
    /// `laravel::task::spawn`, which does inherit it.
    ///
    /// The tenant stays current when this returns; call
    /// [`TenantContext::forget`] before creating another tenant in the
    /// same task.
    pub async fn run_as<F: Future>(
        &self,
        tenant: &Tenant,
        future: F,
    ) -> laravel::Result<F::Output> {
        self.initialize(tenant).await?;
        let name = self.tenancy.databases().connection_name(tenant);
        Ok(db::using_connection(name, future).await)
    }

    /// Re-enter the tenant a job (or any code) is already running as:
    /// read the tenant id from the context, re-resolve the tenant on
    /// the central connection, and run `future` via
    /// [`TenantContext::run_as`].
    ///
    /// This is the helper queued jobs use — dispatch propagates only
    /// the tenant id, never a database connection, so a job must call
    /// this itself to get the tenant's database. It errors when no
    /// tenant is current, and when the tenant no longer exists: a job
    /// for a deleted tenant never runs as central.
    pub async fn run_as_current<F: Future>(&self, future: F) -> laravel::Result<F::Output> {
        let Some(id) = Self::current_id() else {
            return Err(laravel::Error::msg(
                "tenancy: no tenant is current; `run_as_current` needs a tenant id \
                 in the context (dispatched while a tenant was current)",
            ));
        };
        let Some(tenant) = self.tenancy.tenants().find(&id).await? else {
            return Err(laravel::Error::msg(format!(
                "tenancy: tenant `{id}` no longer exists; refusing to run as central"
            )));
        };
        self.run_as(&tenant, future).await
    }

    /// Stop being a tenant: remove its runtime connection and, when
    /// it is the current tenant, clear the context value. Forgetting
    /// a tenant that is not current never clears another tenant's
    /// context. The tenant's database file (if any) is untouched.
    pub async fn forget(&self, tenant: &Tenant) -> laravel::Result<()> {
        self.tenancy.databases().unregister(tenant);
        if Self::current_id().as_deref() == Some(tenant.id.as_str()) {
            context::forget(TENANT_CONTEXT_KEY);
        }
        log::debug!("tenancy: tenant `{}` forgotten", tenant.id);
        Ok(())
    }
}
