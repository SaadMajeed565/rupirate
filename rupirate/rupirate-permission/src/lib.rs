//! Permission: database-backed roles and permissions.
//!
//! Two concept classes, in the shape of Spatie Permission:
//! [`Roles`] owns everything about roles (create, find, delete,
//! permissions on a role, giving a role to a model, role checks) and
//! [`Permissions`] owns everything about permissions (create, find,
//! delete, giving a permission directly to a model, and the `can`
//! check). Assignment verbs live on the class of the thing being
//! assigned, so there is no third assignment service to discover.
//! Both classes share one internal engine, so guard scoping, team
//! scoping, wildcard matching, and shared-cache invalidation behave
//! identically whichever class a write goes through.
//!
//! ```no_run
//! # async fn example() -> laravel::Result<()> {
//! use laravel::resolve;
//! use rupirate_permission::{Permissions, Roles};
//!
//! let roles = resolve::<Roles>().await?;
//! let permissions = resolve::<Permissions>().await?;
//!
//! roles.create("editor", None).await?;
//! permissions.create("edit posts", None).await?;
//! roles.assign_permission("editor", "edit posts", None).await?;
//! roles.give("user", 42, "editor", None).await?;
//!
//! if permissions.can("user", 42, "edit posts", None).await? {
//!     // Ada may edit posts.
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Before 0.5.0 every method sat on `Permissions`. The old methods
//! remain as deprecated shims on [`Permissions`], so existing code
//! keeps compiling with warnings; see the migration table in
//! DOCUMENTATION.md.

pub mod commands;
pub mod config;
pub(crate) mod core;
pub mod middleware;
pub mod model_id;
pub mod permissions;
pub mod provider;
pub mod roles;
pub mod teams;
pub mod wildcard;

pub use config::PermissionConfig;
pub use middleware::{RequirePermission, RequireRole, RequireRoleOrPermission};
pub use model_id::ModelId;
pub use permissions::{Permission, Permissions};
pub use provider::PermissionServiceProvider;
pub use roles::{Role, Roles};
pub use teams::{
    clear_permissions_team_id, get_permissions_team_id, set_permissions_team_id, SetTeam,
    TeamSource,
};
pub use wildcard::wildcard_implies;
