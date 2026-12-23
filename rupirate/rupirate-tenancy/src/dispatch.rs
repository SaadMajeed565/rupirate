//! Per-tenant queues: [`TenantQueue`].
//!
//! Queue names and automatic tenant queue dispatch. Reached through
//! [`Tenancy::queue`](crate::Tenancy::queue):
//!
//! ```ignore
//! let job_id = tenancy.queue().dispatch(job).await?;
//! ```
//!
//! Dispatch sends a job to the current tenant's queue (or the central
//! queue when no tenant is current), so jobs dispatched while a tenant
//! is active land on the tenant's queue without the caller naming it.
//! It is the queue half of what the `IdentifyTenant` middleware
//! starts: once the middleware has identified the tenant for a
//! request, everything that request switches happens without the
//! caller naming the tenant.
//!
//! * **Database** — the middleware (and
//!   [`TenantContext::run_as`](crate::TenantContext::run_as)) swaps the
//!   default connection to the tenant's database, so models and the
//!   query builder read and write the tenant's data.
//! * **Cache and storage** — [`crate::TenantCache`] and
//!   [`crate::TenantStorage`] read the current tenant from the
//!   context and prefix keys and paths per tenant, on every store.
//! * **Queue** — this class: `tenancy.queue().dispatch(job).await`
//!   pushes the job to `tenant-{id}` (the configured queue prefix plus
//!   the tenant id) while a tenant is current, and to the
//!   application's default queue when no tenant is current.
//! * **Session** — [`crate::TenantSession`] prefixes session keys per
//!   tenant; **key-value store** — [`crate::TenantStore`] reads and
//!   writes the tenant's own database; **Redis** —
//!   [`crate::TenantRedis`] prefixes Redis keys per tenant.
//!
//! A job dispatched this way still only carries the tenant id in its
//! context — dispatch never switches a database. A job that needs the
//! tenant's database must call
//! [`TenantContext::run_as_current`](crate::TenantContext::run_as_current)
//! itself.

use laravel::queue::{Job, JobId};

use crate::context::TenantContext;
use crate::models::Tenant;
use crate::Tenancy;

/// Per-tenant queue names and dispatch.
#[derive(Clone)]
pub struct TenantQueue {
    tenancy: Tenancy,
}

impl TenantQueue {
    pub(crate) fn new(tenancy: Tenancy) -> Self {
        Self { tenancy }
    }

    /// The queue name for a tenant's jobs (`tenant-acme`, ...): the
    /// configured queue prefix plus the tenant id.
    pub fn name(&self, tenant: &Tenant) -> String {
        format!("{}{}", self.tenancy.config().queue_prefix, tenant.id)
    }

    /// Dispatch a job to the current tenant's queue
    /// (`{queue_prefix}{tenant}`, `tenant-acme` by default), or to the
    /// application's default queue when no tenant is current. Returns
    /// the job's id, or `None` when the framework skipped dispatch
    /// because a unique job's lock is already held (Laravel Rust 0.5
    /// `Option<JobId>` semantics, mirrored here: a skipped unique
    /// job is not an error).
    ///
    /// **Unique jobs:** the framework's unique lock key contains
    /// neither tenant nor queue, so the same unique job dispatched
    /// by two tenants collides — the second dispatch returns
    /// `Ok(None)` and never reaches that tenant's queue. Give
    /// unique jobs a tenant-scoped `unique_id` (include the tenant
    /// id) when dispatching per tenant.
    ///
    /// The tenant is read from the request context at dispatch time,
    /// so a job dispatched inside `run_as` — or from a request the
    /// `IdentifyTenant` middleware identified — lands on that
    /// tenant's queue. An explicit `.on_queue(...)` on a
    /// [`laravel::queue::PendingDispatch`] still wins over this
    /// helper: use that when a job belongs on a named queue rather
    /// than the tenant's.
    pub async fn dispatch<J: Job>(&self, job: J) -> laravel::Result<Option<JobId>> {
        match TenantContext::current_id() {
            Some(id) => {
                let queue = format!("{}{}", self.tenancy.config().queue_prefix, id);
                laravel::queue::dispatch(job).on_queue(queue).await
            }
            None => laravel::queue::dispatch(job).await,
        }
    }
}
