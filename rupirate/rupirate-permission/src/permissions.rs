//! Permissions: the permission concept class, plus the
//! [`Permission`] row.
//!
//! Everything about permissions lives on [`Permissions`]: creating,
//! finding, and deleting permissions, giving a permission directly to
//! a model, and checking what a model may do (`can`, `has`,
//! `has_direct`). Everything about roles lives on
//! [`Roles`](crate::Roles), including putting permissions in a role
//! and checking role membership. The two classes share one internal
//! engine, so a write through either class invalidates the shared
//! permission cache the same way.
//!
//! Before 0.5.0 every method sat on `Permissions`, roles included.
//! The old role methods remain here as deprecated shims delegating to
//! the same engine, so existing code keeps compiling with warnings;
//! new code resolves [`Roles`](crate::Roles) for role work. See the
//! migration table in DOCUMENTATION.md.

use std::time::Duration;

use crate::config::PermissionConfig;
use crate::core::Core;
use crate::model_id::ModelId;
use crate::roles::Role;

/// A single permission, e.g. `edit posts`. Permissions are assigned
/// directly to models or to roles.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, laravel::db::FromRow,
)]
pub struct Permission {
    pub id: i64,
    pub name: String,
    pub guard_name: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

/// The permissions service: permission CRUD, direct assignment to
/// models, and permission checks.
///
/// Models are identified by (`model_type`, `model_id`), e.g.
/// `("user", 42)`. The id is a [`ModelId`]: an integer primary key,
/// or a string primary key (a UUID, a ULID, or any other string
/// key). Every permission belongs to a guard (`web`, `api`, …);
/// methods take an optional guard and default to
/// [`PermissionConfig::default_guard`]. When teams are enabled,
/// assignments and checks are scoped to the active team (see
/// [`crate::teams`]). Permission lists are cached in the framework's
/// shared cache store; see the Caching section of DOCUMENTATION.md.
pub struct Permissions {
    core: Core,
}

impl Permissions {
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
    /// checks (`posts.*` implies `posts.create`). Off by default;
    /// checks are exact name matches.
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

    // -- permission CRUD ------------------------------------------------------

    /// Create a permission, or return the existing one with the same
    /// name/guard. Concurrent creates race on the unique index; the
    /// loser returns the winner's row instead of erroring.
    pub async fn create(&self, name: &str, guard: Option<&str>) -> laravel::Result<Permission> {
        self.core.create_permission(name, guard).await
    }

    /// Delete a permission and (via FK cascade) its pivot rows.
    /// Returns whether a row was deleted.
    pub async fn delete(&self, name: &str, guard: Option<&str>) -> laravel::Result<bool> {
        self.core.delete_permission(name, guard).await
    }

    /// The permission with this name and guard, if one exists.
    pub async fn find(&self, name: &str, guard: &str) -> laravel::Result<Option<Permission>> {
        self.core.find_permission(name, guard).await
    }

    /// Every permission, all guards, ordered by name.
    pub async fn all(&self) -> laravel::Result<Vec<Permission>> {
        self.core.permissions().await
    }

    // -- direct assignment to models -------------------------------------------

    /// Give a permission directly to a model. By default the
    /// permission must already exist
    /// (`PERMISSION_CREATE_ON_ASSIGN=false`). With teams enabled the
    /// assignment belongs to the active team. Giving the same
    /// permission twice is a no-op.
    pub async fn give(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.core
            .give_permission(model_type, model_id, permission_name, guard)
            .await
    }

    /// Remove a direct permission from a model. Strict like
    /// [`give`](Self::give): a typo'd name errors. With teams enabled
    /// only the active team's assignment goes.
    pub async fn revoke(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.core
            .revoke_permission(model_type, model_id, permission_name, guard)
            .await
    }

    /// Replace a model's direct permissions for `guard` with exactly
    /// this set, inside one transaction. Permissions inherited
    /// through roles are untouched. With teams enabled only the
    /// active team's rows are replaced.
    pub async fn sync(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permissions: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.core
            .sync_permissions(model_type, model_id, permissions, guard)
            .await
    }

    /// A model's permissions for `guard`: direct ones plus those
    /// inherited through its roles, ordered by name. Results are
    /// cached in the shared cache store, so a revoke on one instance
    /// is visible to every other instance sharing the store.
    pub async fn of_model(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        guard: Option<&str>,
    ) -> laravel::Result<Vec<Permission>> {
        self.core.permissions_of(model_type, model_id, guard).await
    }

    /// A model's direct permissions only (not inherited through
    /// roles), for `guard`, ordered by name.
    pub async fn direct_of_model(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        guard: Option<&str>,
    ) -> laravel::Result<Vec<Permission>> {
        let guard = guard.unwrap_or_else(|| self.core.default_guard());
        self.core
            .direct_permissions_of(model_type, model_id, guard)
            .await
    }

    // -- checks -----------------------------------------------------------------

    /// Whether the model holds the permission, directly or through a
    /// role. Matching Spatie's `can`.
    pub async fn can(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.core
            .has_permission(model_type, model_id, permission, guard)
            .await
    }

    /// The same check as [`can`](Self::can), under the `has_*` name
    /// the rest of the check family uses.
    pub async fn has(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.can(model_type, model_id, permission, guard).await
    }

    /// Whether the model holds at least one of the listed
    /// permissions, directly or through a role. An empty list is
    /// `false`.
    pub async fn has_any(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permissions: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.core
            .has_any_permission(model_type, model_id, permissions, guard)
            .await
    }

    /// Whether the model holds every listed permission. An empty
    /// list is `false`: a check with no required permissions must not
    /// pass. This deliberately differs from upstream Spatie, whose
    /// `hasAllPermissions([])` is vacuously true.
    pub async fn has_all(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permissions: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.core
            .has_all_permissions(model_type, model_id, permissions, guard)
            .await
    }

    /// Whether the model holds the permission directly, ignoring
    /// permissions inherited through roles.
    pub async fn has_direct(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.core
            .has_direct_permission(model_type, model_id, permission, guard)
            .await
    }

    // -- cache --------------------------------------------------------------------

    /// Clear the cached permissions on every instance sharing the
    /// store (after out-of-band database changes). This bumps the
    /// shared generation, so every stored entry becomes a miss on
    /// its next read. It never flushes the whole cache store.
    pub async fn forget_cached(&self) {
        self.core.forget_cached_permissions().await;
    }

    // -- deprecated pre-0.5.0 surface ---------------------------------------------
    //
    // Before 0.5.0 every method, roles included, sat on `Permissions`.
    // These shims delegate to the same engine and keep existing code
    // compiling with a deprecation warning pointing at the new home.

    #[deprecated(since = "0.5.0", note = "use Roles::create instead")]
    pub async fn create_role(&self, name: &str, guard: Option<&str>) -> laravel::Result<Role> {
        self.core.create_role(name, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Roles::create_in_team instead")]
    pub async fn create_role_in_team(
        &self,
        name: &str,
        guard: Option<&str>,
        team_id: Option<i64>,
    ) -> laravel::Result<Role> {
        self.core.create_role_in_team(name, guard, team_id).await
    }

    #[deprecated(since = "0.5.0", note = "use Roles::delete instead")]
    pub async fn delete_role(&self, name: &str, guard: Option<&str>) -> laravel::Result<bool> {
        self.core.delete_role(name, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Roles::find instead")]
    pub async fn find_role(&self, name: &str, guard: &str) -> laravel::Result<Option<Role>> {
        self.core.find_role(name, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Roles::all instead")]
    pub async fn roles(&self) -> laravel::Result<Vec<Role>> {
        self.core.roles().await
    }

    #[deprecated(since = "0.5.0", note = "use Permissions::create instead")]
    pub async fn create_permission(
        &self,
        name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<Permission> {
        self.create(name, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Permissions::delete instead")]
    pub async fn delete_permission(
        &self,
        name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.delete(name, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Permissions::find instead")]
    pub async fn find_permission(
        &self,
        name: &str,
        guard: &str,
    ) -> laravel::Result<Option<Permission>> {
        self.find(name, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Permissions::all instead")]
    pub async fn permissions(&self) -> laravel::Result<Vec<Permission>> {
        self.all().await
    }

    #[deprecated(since = "0.5.0", note = "use Roles::give instead")]
    pub async fn give_role(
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

    #[deprecated(since = "0.5.0", note = "use Roles::revoke instead")]
    pub async fn revoke_role(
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

    #[deprecated(since = "0.5.0", note = "use Roles::sync instead")]
    pub async fn sync_roles(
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

    #[deprecated(since = "0.5.0", note = "use Permissions::give instead")]
    pub async fn give_permission(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.give(model_type, model_id, permission_name, guard)
            .await
    }

    #[deprecated(since = "0.5.0", note = "use Permissions::revoke instead")]
    pub async fn revoke_permission(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.revoke(model_type, model_id, permission_name, guard)
            .await
    }

    #[deprecated(since = "0.5.0", note = "use Permissions::sync instead")]
    pub async fn sync_permissions(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permissions: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.sync(model_type, model_id, permissions, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Roles::assign_permission instead")]
    pub async fn assign_permission_to_role(
        &self,
        role_name: &str,
        permission_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.core
            .assign_permission_to_role(role_name, permission_name, guard)
            .await
    }

    #[deprecated(since = "0.5.0", note = "use Roles::revoke_permission instead")]
    pub async fn revoke_permission_from_role(
        &self,
        role_name: &str,
        permission_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        self.core
            .revoke_permission_from_role(role_name, permission_name, guard)
            .await
    }

    #[deprecated(since = "0.5.0", note = "use Roles::of_model instead")]
    pub async fn roles_of(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        guard: Option<&str>,
    ) -> laravel::Result<Vec<Role>> {
        self.core.roles_of(model_type, model_id, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Permissions::of_model instead")]
    pub async fn permissions_of(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        guard: Option<&str>,
    ) -> laravel::Result<Vec<Permission>> {
        self.of_model(model_type, model_id, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Roles::has instead")]
    pub async fn has_role(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        role: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.core.has_role(model_type, model_id, role, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Roles::has_any instead")]
    pub async fn has_any_role(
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

    #[deprecated(since = "0.5.0", note = "use Roles::has_all instead")]
    pub async fn has_all_roles(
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

    #[deprecated(
        since = "0.5.0",
        note = "use Permissions::has or Permissions::can instead"
    )]
    pub async fn has_permission(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.has(model_type, model_id, permission, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Permissions::has_any instead")]
    pub async fn has_any_permission(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permissions: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.has_any(model_type, model_id, permissions, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Permissions::has_all instead")]
    pub async fn has_all_permissions(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permissions: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.has_all(model_type, model_id, permissions, guard).await
    }

    #[deprecated(since = "0.5.0", note = "use Permissions::has_direct instead")]
    pub async fn has_direct_permission(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        self.has_direct(model_type, model_id, permission, guard)
            .await
    }

    #[deprecated(since = "0.5.0", note = "use Permissions::forget_cached instead")]
    pub async fn forget_cached_permissions(&self) {
        self.forget_cached().await;
    }
}
