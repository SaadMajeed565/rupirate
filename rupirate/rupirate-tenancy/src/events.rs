//! Tenant lifecycle events, so applications can react to tenant
//! changes without wrapping the service methods.
//!
//! The three events follow the sanctum `TokenAuthenticated` pattern
//! exactly: `#[derive(Clone, Debug, Event)]` structs dispatched with
//! `laravel::event::dispatch(...)`. An event with no listeners
//! dispatches successfully, and a listener that fails does not fail
//! the operation that fired the event — the dispatch sites log the
//! failure and continue.
//!
//! Dispatch sites (wired by the coordinator in `tenancy.rs` and
//! `commands.rs` — this module only defines the types):
//!
//! * `TenantCreated` — at the end of `Tenancy::create_with_options`,
//!   after a successful insert.
//! * `TenantDeleted` — in `Tenancy::delete`, after the row is deleted
//!   and the runtime connection is forgotten.
//! * `TenantMigrated` — in the `tenants:migrate` command path, after a
//!   tenant's migrations run.
//!
//! ```no_run
//! use laravel::event::Event;
//! use rupirate_tenancy::events::TenantCreated;
//!
//! // Register in your application with the framework's `#[listener]`
//! // attribute (discovered automatically in the `app` crate), or with
//! // `ApplicationBuilder::with_events(|events, _|
//! // events.listen(...))`; the crate provides the event types only, no
//! // registration call of its own.
//! #[laravel::event::listener]
//! async fn on_tenant_created(event: Event<TenantCreated>) {
//!     // e.g. provision the tenant's welcome data, or notify ops.
//!     let _ = event.tenant.id;
//! }
//! ```

use laravel::event::Event;

use crate::models::Tenant;

/// Fired when a tenant is created, after the row lands on the central
/// database. The tenant carries the id, domain, and database URL as
/// stored, so a listener can provision per-tenant resources (a
/// database file, a welcome record) without re-reading the row.
///
/// Not fired when creation fails: validation, the in-tenant-context
/// refusal, and database confinement all reject before the insert, so
/// no event fires for a tenant that was never stored.
#[derive(Clone, Debug, Event)]
pub struct TenantCreated {
    /// The tenant that was created.
    pub tenant: Tenant,
}

/// Fired when a tenant is deleted, after the central row is deleted
/// and the tenant's runtime database connection is forgotten. The
/// tenant's database file (if any) is untouched by the delete, so a
/// listener that archives or removes the file must do so itself.
///
/// The tenant in the event is the record as it was before deletion —
/// it no longer exists on the central database when a listener runs.
#[derive(Clone, Debug, Event)]
pub struct TenantDeleted {
    /// The tenant that was deleted.
    pub tenant: Tenant,
}

/// Fired when a tenant's migrations run, after the migrate command
/// finishes the tenant's database. A listener can seed the tenant's
/// database or verify the schema; the tenant's connection is the
/// current default connection only inside the migrate path itself,
/// so a listener that needs the tenant's database must re-enter it
/// with [`crate::Tenancy::run_as`].
#[derive(Clone, Debug, Event)]
pub struct TenantMigrated {
    /// The tenant whose database was migrated.
    pub tenant: Tenant,
}
