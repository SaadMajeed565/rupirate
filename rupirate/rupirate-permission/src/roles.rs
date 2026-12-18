//! Roles: the role concept class, plus the [`Role`] row.
//!
//! Everything about roles lives on [`Roles`]: creating, finding, and
//! deleting roles, putting permissions in a role, giving a role to a
//! model, and checking whether a model holds a role. Everything about
//! permissions lives on [`Permissions`](crate::Permissions). The two
//! classes share one internal engine, so guard scoping, team scoping,
//! and cache invalidation behave identically no matter which class a
//! write goes through: revoking a permission from a role through
//! `Roles` is visible to the next `Permissions::can` check, on this
//! instance and on every instance sharing the cache store.
//!
//! Resolve it from the container (the provider registers it as a
//! singleton, next to `Permissions`), or build it in code:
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
//! assert!(roles.has("user", 42, "editor", None).await?);
//! assert!(permissions.can("user", 42, "edit posts", None).await?);
//! # Ok(())
//! # }
//! ```

use std::time::Duration;

use crate::config::PermissionConfig;
use crate::core::Core;
use crate::model_id::ModelId;
use crate::permissions::Permission;

/// A role, e.g. `admin` or `editor`. Roles group permissions and are
/// assigned to models (usually users).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, laravel::db::FromRow,
)]
pub struct Role {
    pub id: i64,
    pub name: String,
    pub guard_name: String,
    /// The team this role belongs to, when teams are enabled: `None`
    /// is a global role (shared by every team), `Some(id)` is a team
    /// role. Always `None` when teams are off.
    pub team_id: Option<i64>,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

/// The roles service: role CRUD, permissions on a role, role
/// assignment to models, and role checks.
///
/// Models are identified by (`model_type`, `model_id`), e.g.
/// `("user", 42)`, so any model can hold roles without the package
/// knowing about the app's model types. The id is a [`ModelId`]: an
/// integer primary key, or a string primary key (a UUID, a ULID, or
/// any other string key).
///
/// Every role belongs to a guard (`web`, `api`, …). Methods take an
/// optional guard and default to
/// [`PermissionConfig::default_guard`]. A `web` role named `admin` is
/// never the same as an `api` role named `admin`. When teams are
/// enabled, assignments and checks are scoped to the active team
/// (see [`crate::teams`]).
pub struct Roles {
    core: Core,
}

impl Roles {
    pub fn new(default_guard: impl Into<String>) -> Self {
        Self {
            core: Core::new(default_guard),
        }
    }

    /// Build from package config. This is how the service provider
    /// registers the singleton.
    pub fn from_config(config: &PermissionConfig) -> Self {
        Self {
            core: Core::from_config(config),
        }
    }

    pub fn with_options(default_guard: impl Into<String>, create_on_assign: bool) -> Self {
        Self {
            core: Core::with_options(default_guard, create_on_assign),
        }
    }

    /// Enable or disable Spatie-style wildcard matching on permission
    /// checks. Roles never match by wildcard; the flag is shared
    /// config, kept here so a `Roles` and a `Permissions` built in
    /// code can be configured the same way. Off by default.
    pub fn with_wildcard(mut self, wildcard: bool) -> Self {
        self.core = self.core.with_wildcard(wildcard);
        self
    }

    /// How long a cached permission list lives in the shared cache
    /// store. Default one hour.
    pub fn with_cache_ttl(mut self, ttl: Duration) -> Self {
        self.core = self.core.with_cache_ttl(ttl);
        self
    }

    /// Enable or disable team scoping. Off by default; when off, the
    /// team is ignored and every row is global.
    pub fn with_teams(mut self, teams: bool) -> Self {
        self.core = self.core.with_teams(teams);
        self
    }

    /// Whether wildcard matching is enabled on permission checks.
    pub fn wildcard_enabled(&self) -> bool {
        self.core.wildcard_enabled()
    }

    /// Whether team scoping is enabled.
    pub fn teams_enabled(&self) -> bool {
        self.core.teams_enabled()
    }

    pub fn default_guard(&self) -> &str {
        self.core.default_guard()
    }

    /// Set the active team id for the current request. See
    /// [`set_permissions_team_id`](crate::teams::set_permissions_team_id).
    pub fn set_team_id(&self, team_id: i64) {
        self.core.set_team_id(team_id);
    }

    /// Clear the active team id for the current request, back to the
    /// global scope.
    pub fn clear_team_id(&self) {
        self.core.clear_team_id();
    }

    /// The active team id for the current request, or `None` when none
    /// is set.
    pub fn current_team_id(&self) -> Option<i64> {
        self.core.current_team_id()
    }

    // -- role CRUD -----------------------------------------------------------

    /// Create a role, or return the existing one with the same
    /// name/guard. With teams enabled the role belongs to the active
    /// team (or is global when no team is set); use
    /// [`create_in_team`](Self::create_in_team) to pick the team
    /// explicitly. Concurrent creates race on the unique index; the
    /// loser returns the winner's row instead of erroring.
    pub async fn create(&self, name: &str, guard: Option<&str>) -> laravel::Result<Role> {
        self.core.create_role(name, guard).await
    }

    /// Create a role for one team, or return the existing one with the
    /// same name/guard/team. `None` is a global role. The team is
    /// ignored when teams are off.
    pub async fn create_in_team(
        &self,
        name: &str,
        guard: Option<&str>,
        team_id: Option<i64>,
    ) -> laravel::Result<Role> {
        self.core.create_role_in_team(name, guard, team_id).await
    }

    /// Delete a role and (via FK cascade) its pivot rows. Returns
    /// whether a row was deleted. With teams enabled this deletes the
    /// role [`find`](Self::find) resolves to: the active team's role
    /// when one exists, else the global role.
    pub async fn delete(&self, name: &str, guard: Option<&str>) -> laravel::Result<bool> {
        self.core.delete_role(name, guard).await
    }

    /// The role with this name and guard for the active team, falling
    /// back to the global role when the team has none.
    pub async fn find(&self, name: &str, guard: &str) -> laravel::Result<Option<Role>> {
        self.core.find_role(name, guard).await
    }

    /// Every role, all guards, ordered by name.
    pub async fn all(&self) -> laravel::Result<Vec<Role>> {
        self.core.roles().await
    }

    // -- permissions on a role ------------------------------------------------

    /// Attach a permission to a role. Both must share the same guard:
    /// they are resolved under the same `guard`, so a cross-guard pair
    /// cannot be attached. Every model holding the role gains the
    /// permission; cached permission lists are invalidated on every
    /// instance sharing the store.
    pub async fn assign_permission(
        &self,
        role_name: &str,
        permission_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.core
            .assign_permission_to_role(role_name, permission_name, guard)
            .await
    }

    /// Remove a permission from a role. Every model holding the role
    /// loses it (unless granted directly or through another role);
    /// cached permission lists are invalidated everywhere.
    pub async fn revoke_permission(
        &self,
        role_name: &str,
        permission_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.core
            .revoke_permission_from_role(role_name, permission_name, guard)
            .await
    }

    /// The permissions attached to a role, ordered by name. Errors
    /// when the role does not exist for the guard (a typo must not
    /// read as "this role grants nothing"), and never auto-creates
    /// the role, even with `PERMISSION_CREATE_ON_ASSIGN` on.
    pub async fn permissions_of(
        &self,
        role_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<Vec<Permission>> {
        self.core.permissions_of_role(role_name, guard).await
    }

    // -- assignment to models ---------------------------------------------------

    /// Give a role to a model. By default the role must already exist
    /// (`PERMISSION_CREATE_ON_ASSIGN=false`); set that flag to
    /// recreate Spatie's old auto-create behaviour. With teams
    /// enabled the assignment belongs to the active team. Giving the
    /// same role twice is a no-op.
    pub async fn give(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        role_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.core
            .give_role(model_type, model_id, role_name, guard)
            .await
    }

    /// Remove a role from a model. Strict like [`give`](Self::give):
    /// a typo'd role name errors instead of silently doing nothing.
    /// With teams enabled only the active team's assignment goes.
    pub async fn revoke(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        role_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.core
            .revoke_role(model_type, model_id, role_name, guard)
            .await
    }

    /// Replace a model's roles for `guard` with exactly this set,
    /// inside one transaction. With teams enabled only the active
    /// team's rows are replaced.
    pub async fn sync(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        roles: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.core
            .sync_roles(model_type, model_id, roles, guard)
            .await
    }

    /// Roles assigned to the model for `guard` (the default guard
    /// when `None`), ordered by name and deduped by role id. With
    /// teams enabled only the active team's roles are returned.
    pub async fn of_model(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        guard: Option<&str>,
    ) -> laravel::Result<Vec<Role>> {
        self.core.roles_of(model_type, model_id, guard).await
    }

    // -- checks -----------------------------------------------------------------

    /// Whether the model holds the role.
    pub async fn has(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        role: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.core.has_role(model_type, model_id, role, guard).await
    }

    /// Whether the model holds at least one of the listed roles. An
    /// empty list is `false`.
    pub async fn has_any(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        roles: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.core
            .has_any_role(model_type, model_id, roles, guard)
            .await
    }

    /// Whether the model holds every listed role. An empty list is
    /// `false`: a check with no required roles must not pass, or a
    /// route guarded by a dynamically built list would be unguarded
    /// when that list comes back empty. This deliberately differs
    /// from upstream Spatie, whose `hasAllRoles([])` is vacuously
    /// true.
    pub async fn has_all(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        roles: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.core
            .has_all_roles(model_type, model_id, roles, guard)
            .await
    }
}
