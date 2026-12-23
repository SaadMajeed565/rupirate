//! The shared engine behind [`Roles`](crate::Roles) and
//! [`Permissions`](crate::Permissions): every query, check, and cache
//! write lives here exactly once, so the two concept classes can never
//! drift apart on guard, team, wildcard, or cache semantics.
//!
//! This module is internal (`pub(crate)`). Callers use `Roles` for
//! everything about roles and `Permissions` for everything about
//! permissions; assignment-to-model verbs live on the class of the
//! thing being assigned (`Roles::give`, `Permissions::give`).
//!
//! Models are identified by (`model_type`, `model_id`), e.g. `("user", 42),
//! so any model can hold roles and permissions without the package
//! knowing about the app's model types. The id is a [`ModelId`]: an
//! integer primary key, or a string primary key (a UUID, a ULID, or
//! any other string key).
//!
//! # Guards
//!
//! Every role and permission belongs to a guard (`web`, `api`, …). Assignment
//! and check helpers take an optional guard and default to
//! [`PermissionConfig::default_guard`](crate::PermissionConfig::default_guard).
//! A `web` role named `admin` is never the same as an `api` role named `admin`.
//!
//! # Teams
//!
//! When teams are enabled (`PERMISSION_ENABLE_TEAMS=true`), assignments
//! and checks are scoped to the active team (see [`crate::teams`]).
//! The pivot team is an exact match: an assignment made in team 1 is
//! visible only in team 1, and an assignment made with no team set is
//! visible only when no team is set. The role team is global-or-current:
//! a role with no team is global and can be assigned in any team, a
//! role with a team is visible only in that team. When teams are off,
//! the team is ignored and every row is global.
//!
//! # Cache
//!
//! Permission lookups are cached in the framework's shared cache
//! store (the store `CACHE_STORE` names), keyed per
//! `(model, guard, team)`. A revoke on one instance is visible to every
//! other instance sharing the store: every write bumps a shared
//! generation counter, and a cached entry is only trusted while the
//! generation it was stored under still matches. A cached entry also
//! expires after `PERMISSION_CACHE_TTL_SECONDS` (default 3600, one
//! hour), so a stale entry cannot survive an invalidation that was
//! missed. The generation counter lives 30 days; if it expires or
//! is evicted, the next reader re-initializes it to a fresh,
//! never-before-used value, so every entry stored under the old
//! counter becomes a miss (a re-query, never a stale read) — a
//! lost counter must not resurrect grants revoked since an old
//! entry was stored. A cache error likewise bypasses the cache.
//!
//! The store must be shared and durable for this to work: set
//! `CACHE_STORE=database` (the default store for apps that run the
//! framework's cache tables migration) or `redis`. With the default
//! `memory` store the cache is per-process, and a revoke on one
//! instance does not reach the others; the crate logs a warning once
//! per process when it sees `memory` or `discard`. A cache failure
//! never fails a check: the database is queried instead, and the
//! entry is simply not stored. Call `permission:cache-reset` (or
//! [`Permissions::forget_cached`](crate::Permissions::forget_cached)) after out-of-band
//! database changes, which bumps the generation on every instance
//! sharing the store.
//!
//! # Wildcards
//!
//! When [`PermissionConfig::enable_wildcard`] is on, permission checks
//! use Spatie-style wildcard matching: a granted `posts.*` implies
//! `posts.create`, `posts.edit`, and everything else under `posts`,
//! `*.create` matches any `*.create`, and `posts.create,edit` matches
//! both actions. See [`crate::wildcard`]. Off by default: checks are
//! exact name matches.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use laravel::cache;
use laravel::db;
use laravel::time::ExactDuration;
use serde::{Deserialize, Serialize};

use crate::config::PermissionConfig;
use crate::model_id::ModelId;
use crate::permissions::Permission;
use crate::roles::Role;
use crate::teams::{get_permissions_team_id, set_permissions_team_id};
use crate::wildcard::WildcardIndex;

/// The shared-cache key holding the permission generation: a counter
/// bumped on every write, so a reader can tell whether a cached entry
/// predates a change.
const GENERATION_KEY: &str = "permission:generation";

/// How long the generation counter lives in the shared cache. It is
/// long on purpose; if it expires or is evicted it is
/// re-initialized to a fresh value (see `shared_generation`), so
/// every cached entry becomes a miss, never a stale read.
const GENERATION_TTL: Duration = Duration::from_secs(30 * 24 * 3600);

/// Warn once per process when the default cache store cannot back
/// the shared cache durably (see [`warn_about_nondurable_cache_store`]).
static CACHE_STORE_WARNED: AtomicBool = AtomicBool::new(false);

/// One cached permission list, stamped with the generation it was
/// loaded under. A reader only trusts the entry when its generation
/// matches the current generation, so a role-level write (which bumps
/// the generation) invalidates every entry without enumerating keys.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedPermissions {
    generation: i64,
    permissions: Vec<Permission>,
}

/// The shared-cache key for one model's permission list. With teams
/// off the key is exactly `permission:perms:{type}:{id}:{guard}`; with
/// teams on it gains a `:team:{id}` (or `:team:global`) segment, so a
/// cached list for one team is never served to another.
fn entry_key(
    model_type: &str,
    model_id: &ModelId,
    guard: &str,
    teams: bool,
    team: Option<i64>,
) -> String {
    // Length-prefix every segment: with plain `:` joins, model type
    // `a` + text id `1` and model type `a:text` + int id `1` produced
    // the identical key, serving one model's grants to another.
    let id = model_id.cache_key();
    let key = format!(
        "permission:perms:v2:{}:{model_type}:{}:{id}:{}:{guard}",
        model_type.len(),
        id.len(),
        guard.len()
    );
    if !teams {
        return key;
    }
    let team = team.map_or_else(|| "global".to_string(), |id| id.to_string());
    format!("{key}:team:{team}")
}

/// Shared state and implementation for [`Roles`](crate::Roles) and
/// [`Permissions`](crate::Permissions). Internal only: the public
/// surface is the two concept classes wrapping this.
pub(crate) struct Core {
    default_guard: String,
    create_on_assign: bool,
    /// Whether permission checks use Spatie-style wildcard matching
    /// (`posts.*` implies `posts.create`). Off by default.
    wildcard: bool,
    /// How long a cached permission list lives in the shared cache
    /// store. Revokes still clear it immediately; the TTL only bounds
    /// how long a stale entry can survive if an invalidation is
    /// missed.
    cache_ttl: Duration,
    /// Whether roles and permissions are scoped per team. Off by
    /// default; when off, every row is global.
    teams: bool,
}

impl Core {
    pub(crate) fn new(default_guard: impl Into<String>) -> Self {
        Self::with_options(default_guard, false)
    }

    /// Build from package config.
    pub(crate) fn from_config(config: &PermissionConfig) -> Self {
        Self::with_options(config.default_guard.clone(), config.create_on_assign)
            .with_wildcard(config.enable_wildcard)
            .with_cache_ttl(Duration::from_secs(config.cache_ttl_seconds))
            .with_teams(config.enable_teams)
    }

    pub(crate) fn with_options(default_guard: impl Into<String>, create_on_assign: bool) -> Self {
        Self {
            default_guard: default_guard.into(),
            create_on_assign,
            wildcard: false,
            cache_ttl: Duration::from_secs(3600),
            teams: false,
        }
    }

    /// Enable or disable Spatie-style wildcard matching on permission
    /// checks. Off by default; checks are exact name matches.
    pub(crate) fn with_wildcard(mut self, wildcard: bool) -> Self {
        self.wildcard = wildcard;
        self
    }

    /// How long a cached permission list lives in the shared cache
    /// store. Default one hour.
    pub(crate) fn with_cache_ttl(mut self, ttl: Duration) -> Self {
        // Clamp well below the generation counter's 30-day life, as
        // defense in depth: an entry must not outlive the counter
        // generation it was stamped under.
        self.cache_ttl = ttl.min(Duration::from_secs(7 * 24 * 3600));
        self
    }

    /// Enable or disable team scoping. Off by default; when off, the
    /// team is ignored and every row is global.
    pub(crate) fn with_teams(mut self, teams: bool) -> Self {
        self.teams = teams;
        self
    }

    /// Whether wildcard matching is enabled on permission checks.
    pub(crate) fn wildcard_enabled(&self) -> bool {
        self.wildcard
    }

    /// Whether team scoping is enabled.
    pub(crate) fn teams_enabled(&self) -> bool {
        self.teams
    }

    pub(crate) fn default_guard(&self) -> &str {
        &self.default_guard
    }

    fn guard<'a>(&'a self, guard: Option<&'a str>) -> &'a str {
        guard.unwrap_or(&self.default_guard)
    }

    /// The team assignments and checks use: the active team when teams
    /// are enabled, `None` (the global scope) otherwise. When teams
    /// are off the context team, if one was set, is ignored.
    fn effective_team(&self) -> Option<i64> {
        if self.teams {
            get_permissions_team_id()
        } else {
            None
        }
    }

    /// Set the active team id for the current request. See
    /// [`set_permissions_team_id`](crate::teams::set_permissions_team_id).
    pub(crate) fn set_team_id(&self, team_id: i64) {
        set_permissions_team_id(team_id);
    }

    /// Clear the active team id for the current request, back to the
    /// global scope.
    pub(crate) fn clear_team_id(&self) {
        crate::teams::clear_permissions_team_id();
    }

    /// The active team id for the current request, or `None` when none
    /// is set.
    pub(crate) fn current_team_id(&self) -> Option<i64> {
        get_permissions_team_id()
    }

    fn now() -> laravel::time::Timestamp {
        laravel::now().timestamp()
    }

    // -- roles & permissions ------------------------------------------------

    /// Create a role, or return the existing one with the same name/guard.
    ///
    /// With teams enabled the role belongs to the active team (or is
    /// global when no team is set); use [ `Roles::create_in_team`](crate::Roles::create_in_team)
    /// to pick the team explicitly.
    ///
    /// Concurrent creates race on the unique `(team_id, name, guard_name)`
    /// index; the loser re-reads and returns the winner's row instead
    /// of erroring.
    pub(crate) async fn create_role(
        &self,
        name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<Role> {
        self.create_role_in_team(name, guard, self.effective_team())
            .await
    }

    /// Create a role for one team, or return the existing one with the
    /// same name/guard/team. `None` is a global role. The team is
    /// ignored when teams are off (the role is always global then).
    /// Useful when seeding team roles without switching the request's
    /// team first.
    pub(crate) async fn create_role_in_team(
        &self,
        name: &str,
        guard: Option<&str>,
        team_id: Option<i64>,
    ) -> laravel::Result<Role> {
        let name = normalize_name(name, "role")?;
        let guard = self.guard(guard);
        let team_id = if self.teams { team_id } else { None };
        if let Some(role) = self.find_role_in_team(&name, guard, team_id).await? {
            return Ok(role);
        }
        let now = Self::now();
        // Insert inside a transaction: global roles have
        // team_id NULL, which never collides in the unique
        // index, so a lost-connection retry of a bare insert
        // would duplicate the role. Inside a transaction the
        // framework does not retry the write.
        let created = match db::transaction(async |tx| {
            db::query!(
                tx,
                "INSERT INTO roles (name, guard_name, team_id, created_at, updated_at) VALUES ({name}, {guard}, {team_id}, {now}, {now}) RETURNING id"
            )
            .insert_returning_id()
            .await
        })
        .await
        {
            Ok(Some(id)) => self
                .find_role_by_id(id)
                .await?
                .ok_or_else(|| laravel::Error::msg("role row disappeared after insert")),
            Ok(None) => Err(laravel::Error::msg("role insert returned no id")),
            Err(error) => {
                // Unique violation from a concurrent create, return the row.
                if let Some(role) = self.find_role_in_team(&name, guard, team_id).await? {
                    Ok(role)
                } else {
                    Err(error)
                }
            }
        }?;
        log::info!(
            "permission: role `{}` created (guard `{guard}`{})",
            created.name,
            team_suffix(team_id)
        );
        Ok(created)
    }

    /// Create a permission, or return the existing one with the same
    /// name/guard. Same concurrent-create handling as role creation.
    pub(crate) async fn create_permission(
        &self,
        name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<Permission> {
        let name = normalize_name(name, "permission")?;
        let guard = self.guard(guard);
        if let Some(permission) = self.find_permission(&name, guard).await? {
            return Ok(permission);
        }
        let now = Self::now();
        let created = match db::transaction(async |tx| {
            db::query!(
                tx,
                "INSERT INTO permissions (name, guard_name, created_at, updated_at) VALUES ({name}, {guard}, {now}, {now}) RETURNING id"
            )
            .insert_returning_id()
            .await
        })
        .await
        {
            Ok(Some(id)) => self
                .find_permission_by_id(id)
                .await?
                .ok_or_else(|| laravel::Error::msg("permission row disappeared after insert")),
            Ok(None) => Err(laravel::Error::msg("permission insert returned no id")),
            Err(error) => {
                if let Some(permission) = self.find_permission(&name, guard).await? {
                    Ok(permission)
                } else {
                    Err(error)
                }
            }
        }?;
        log::info!(
            "permission: permission `{}` created (guard `{guard}`)",
            created.name
        );
        Ok(created)
    }

    /// Delete a role and (via FK cascade) its pivot rows. Returns whether
    /// a row was deleted. With teams enabled this deletes the role
    /// [ `Roles::find`](crate::Roles::find) resolves to: the active team's
    /// role when one exists, else the global role. The other team's
    /// role with the same name is untouched.
    pub(crate) async fn delete_role(
        &self,
        name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        let name = normalize_name(name, "role")?;
        let guard = self.guard(guard);
        let Some(role) = self.find_role(&name, guard).await? else {
            return Ok(false);
        };
        let id = role.id;
        let deleted = db::query!("DELETE FROM roles WHERE id = {id}")
            .delete()
            .await?;
        if deleted > 0 {
            self.forget_all().await;
            log::info!(
                "permission: role `{name}` deleted (guard `{guard}`{})",
                team_suffix(role.team_id)
            );
        }
        Ok(deleted > 0)
    }

    /// Delete a permission and (via FK cascade) its pivot rows.
    pub(crate) async fn delete_permission(
        &self,
        name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        let name = normalize_name(name, "permission")?;
        let guard = self.guard(guard);
        let deleted =
            db::query!("DELETE FROM permissions WHERE name = {name} AND guard_name = {guard}")
                .delete()
                .await?;
        if deleted > 0 {
            self.forget_all().await;
            log::info!("permission: permission `{name}` deleted (guard `{guard}`)");
        }
        Ok(deleted > 0)
    }

    /// The role with this name and guard for the active team, falling
    /// back to the global role when the team has none: a team role is
    /// more specific than the global role of the same name. With teams
    /// off (or no team set) this is exactly the role by name and guard.
    pub(crate) async fn find_role(&self, name: &str, guard: &str) -> laravel::Result<Option<Role>> {
        let name = normalize_name(name, "role")?;
        let team = self.effective_team();
        if let Some(role) = self.find_role_in_team(&name, guard, team).await? {
            return Ok(Some(role));
        }
        if team.is_some() {
            return self.find_role_in_team(&name, guard, None).await;
        }
        Ok(None)
    }

    /// The role with this name, guard, and team, exactly: `None` is
    /// the global role. No fallback to another team.
    async fn find_role_in_team(
        &self,
        name: &str,
        guard: &str,
        team_id: Option<i64>,
    ) -> laravel::Result<Option<Role>> {
        db::query!(
            "SELECT id, name, guard_name, team_id, created_at, updated_at FROM roles WHERE name = {name} AND guard_name = {guard} AND ((team_id IS NULL AND {team_id} IS NULL) OR team_id = {team_id})"
        )
        .select_one_as()
        .await
    }

    pub(crate) async fn find_permission(
        &self,
        name: &str,
        guard: &str,
    ) -> laravel::Result<Option<Permission>> {
        let name = normalize_name(name, "permission")?;
        db::query!(
            "SELECT id, name, guard_name, created_at, updated_at FROM permissions WHERE name = {name} AND guard_name = {guard}"
        )
        .select_one_as()
        .await
    }

    async fn find_role_by_id(&self, id: i64) -> laravel::Result<Option<Role>> {
        db::query!(
            "SELECT id, name, guard_name, team_id, created_at, updated_at FROM roles WHERE id = {id}"
        )
        .select_one_as()
        .await
    }

    async fn find_permission_by_id(&self, id: i64) -> laravel::Result<Option<Permission>> {
        db::query!(
            "SELECT id, name, guard_name, created_at, updated_at FROM permissions WHERE id = {id}"
        )
        .select_one_as()
        .await
    }

    pub(crate) async fn roles(&self) -> laravel::Result<Vec<Role>> {
        db::query!(
            "SELECT id, name, guard_name, team_id, created_at, updated_at FROM roles ORDER BY name"
        )
        .select_as::<Role>()
        .await
    }

    pub(crate) async fn permissions(&self) -> laravel::Result<Vec<Permission>> {
        db::query!(
            "SELECT id, name, guard_name, created_at, updated_at FROM permissions ORDER BY name"
        )
        .select_as::<Permission>()
        .await
    }

    async fn require_role(&self, name: &str, guard: &str) -> laravel::Result<Role> {
        let name = normalize_name(name, "role")?;
        if self.create_on_assign {
            return self.create_role(&name, Some(guard)).await;
        }
        self.find_role(&name, guard).await?.ok_or_else(|| {
            laravel::Error::msg(format!("role `{name}` does not exist for guard `{guard}`"))
        })
    }

    async fn require_permission(&self, name: &str, guard: &str) -> laravel::Result<Permission> {
        let name = normalize_name(name, "permission")?;
        if self.create_on_assign {
            return self.create_permission(&name, Some(guard)).await;
        }
        self.find_permission(&name, guard).await?.ok_or_else(|| {
            laravel::Error::msg(format!(
                "permission `{name}` does not exist for guard `{guard}`"
            ))
        })
    }

    // -- assignment ----------------------------------------------------------

    /// Give a role to a model. By default the role must already exist
    /// (`PERMISSION_CREATE_ON_ASSIGN=false`); set that flag to recreate
    /// Spatie's old auto-create behaviour. With teams enabled the
    /// assignment belongs to the active team (or is global when no team
    /// is set). Giving the same role twice is a no-op.
    pub(crate) async fn give_role(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        role_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        let guard = self.guard(guard);
        let role_name = normalize_name(role_name, "role")?;
        let role = self.require_role(&role_name, guard).await?;
        let role_id = role.id;
        let model_id = model_id.into();
        let (int_id, text_id) = model_id.parts();
        let team = self.effective_team();
        // The pivot has no primary key (it cannot hold the nullable
        // team and string ids), so duplicates are prevented here: an
        // existing row for this model, role, and team is a no-op.
        let exists: Option<i64> = db::query!(
            "SELECT role_id FROM model_has_roles WHERE role_id = {role_id} AND model_type = {model_type} AND ((model_id = {int_id} AND model_uuid IS NULL) OR (model_uuid = {text_id} AND model_id IS NULL)) AND ((team_id IS NULL AND {team} IS NULL) OR team_id = {team})"
        )
        .scalar()
        .await?;
        if exists.is_some() {
            return Ok(());
        }
        // Transaction-wrapped: the pivot has no unique index, so
        // a lost-connection retry would duplicate the assignment.
        db::transaction(async |tx| {
            db::query!(
                tx,
                "INSERT INTO model_has_roles (role_id, model_type, model_id, model_uuid, team_id) VALUES ({role_id}, {model_type}, {int_id}, {text_id}, {team})"
            )
            .insert()
            .await
        })
        .await?;
        self.forget_model(model_type, &model_id, guard).await;
        log::info!(
            "permission: role `{role_name}` given to {model_type} {}{} (guard `{guard}`)",
            model_id.display(),
            team_suffix(team)
        );
        Ok(())
    }

    pub(crate) async fn revoke_role(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        role_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        let guard = self.guard(guard);
        // Strict like the assign path: a typo'd revoke must error
        // instead of silently doing nothing while the caller believes
        // the access was removed.
        let role = self.require_role(role_name, guard).await?;
        let role_id = role.id;
        let model_id = model_id.into();
        let (int_id, text_id) = model_id.parts();
        let team = self.effective_team();
        // Only this team's row goes: another team's assignment of the
        // same role survives.
        db::query!(
            "DELETE FROM model_has_roles WHERE role_id = {role_id} AND model_type = {model_type} AND ((model_id = {int_id} AND model_uuid IS NULL) OR (model_uuid = {text_id} AND model_id IS NULL)) AND ((team_id IS NULL AND {team} IS NULL) OR team_id = {team})"
        )
        .delete()
        .await?;
        self.forget_model(model_type, &model_id, guard).await;
        log::info!(
            "permission: role `{}` revoked from {model_type} {}{} (guard `{guard}`)",
            role.name,
            model_id.display(),
            team_suffix(team)
        );
        Ok(())
    }

    /// Replace a model's roles for `guard` with exactly this set, inside
    /// one transaction so a mid-loop failure cannot leave a partial set.
    /// With teams enabled only the active team's rows are replaced;
    /// other teams' roles are untouched.
    pub(crate) async fn sync_roles(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        roles: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        let guard = self.guard(guard);
        // Resolve first so a missing name fails before we delete anything.
        // Duplicate names are deduped (a list built from checkboxes or a
        // config file may repeat one) so the sync does not assign the
        // same role twice.
        let mut role_ids = Vec::with_capacity(roles.len());
        for name in roles {
            let name = normalize_name(name, "role")?;
            let id = self.require_role(&name, guard).await?.id;
            if !role_ids.contains(&id) {
                role_ids.push(id);
            }
        }
        let guard = guard.to_owned();
        let model_id = model_id.into();
        let (int_id, text_id) = model_id.parts();
        let team = self.effective_team();

        db::transaction(async |tx| {
            // Remove only roles of this guard and this team, leaving
            // other guards and other teams alone.
            db::query!(
                tx,
                "DELETE FROM model_has_roles WHERE model_type = {model_type} AND ((model_id = {int_id} AND model_uuid IS NULL) OR (model_uuid = {text_id} AND model_id IS NULL)) AND ((team_id IS NULL AND {team} IS NULL) OR team_id = {team}) AND role_id IN (SELECT id FROM roles WHERE guard_name = {guard})"
            )
            .delete()
            .await?;

            for role_id in &role_ids {
                db::query!(
                    tx,
                    "INSERT INTO model_has_roles (role_id, model_type, model_id, model_uuid, team_id) VALUES ({role_id}, {model_type}, {int_id}, {text_id}, {team})"
                )
                .insert()
                .await?;
            }
            Ok(())
        })
        .await?;

        self.forget_model(model_type, &model_id, &guard).await;
        log::info!(
            "permission: roles synced for {model_type} {}{} (guard `{guard}`): {}",
            model_id.display(),
            team_suffix(team),
            roles.join(", ")
        );
        Ok(())
    }

    /// Give a permission directly to a model.
    pub(crate) async fn give_permission(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        let guard = self.guard(guard);
        let permission_name = normalize_name(permission_name, "permission")?;
        let permission = self.require_permission(&permission_name, guard).await?;
        let permission_id = permission.id;
        let model_id = model_id.into();
        let (int_id, text_id) = model_id.parts();
        let team = self.effective_team();
        let exists: Option<i64> = db::query!(
            "SELECT permission_id FROM model_has_permissions WHERE permission_id = {permission_id} AND model_type = {model_type} AND ((model_id = {int_id} AND model_uuid IS NULL) OR (model_uuid = {text_id} AND model_id IS NULL)) AND ((team_id IS NULL AND {team} IS NULL) OR team_id = {team})"
        )
        .scalar()
        .await?;
        if exists.is_some() {
            return Ok(());
        }
        db::transaction(async |tx| {
            db::query!(
                tx,
                "INSERT INTO model_has_permissions (permission_id, model_type, model_id, model_uuid, team_id) VALUES ({permission_id}, {model_type}, {int_id}, {text_id}, {team})"
            )
            .insert()
            .await
        })
        .await?;
        self.forget_model(model_type, &model_id, guard).await;
        log::info!(
            "permission: permission `{permission_name}` given to {model_type} {}{} (guard `{guard}`)",
            model_id.display(),
            team_suffix(team)
        );
        Ok(())
    }

    pub(crate) async fn revoke_permission(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        let guard = self.guard(guard);
        let permission = self.require_permission(permission_name, guard).await?;
        let permission_id = permission.id;
        let model_id = model_id.into();
        let (int_id, text_id) = model_id.parts();
        let team = self.effective_team();
        db::query!(
            "DELETE FROM model_has_permissions WHERE permission_id = {permission_id} AND model_type = {model_type} AND ((model_id = {int_id} AND model_uuid IS NULL) OR (model_uuid = {text_id} AND model_id IS NULL)) AND ((team_id IS NULL AND {team} IS NULL) OR team_id = {team})"
        )
        .delete()
        .await?;
        self.forget_model(model_type, &model_id, guard).await;
        log::info!(
            "permission: permission `{}` revoked from {model_type} {}{} (guard `{guard}`)",
            permission.name,
            model_id.display(),
            team_suffix(team)
        );
        Ok(())
    }

    /// Replace a model's direct permissions for `guard` with exactly this
    /// set, inside one transaction. With teams enabled only the active
    /// team's rows are replaced; other teams' permissions are untouched.
    pub(crate) async fn sync_permissions(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permissions: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        let guard = self.guard(guard);
        let mut permission_ids = Vec::with_capacity(permissions.len());
        for name in permissions {
            let name = normalize_name(name, "permission")?;
            let id = self.require_permission(&name, guard).await?.id;
            if !permission_ids.contains(&id) {
                permission_ids.push(id);
            }
        }
        let guard = guard.to_owned();
        let model_id = model_id.into();
        let (int_id, text_id) = model_id.parts();
        let team = self.effective_team();

        db::transaction(async |tx| {
            db::query!(
                tx,
                "DELETE FROM model_has_permissions WHERE model_type = {model_type} AND ((model_id = {int_id} AND model_uuid IS NULL) OR (model_uuid = {text_id} AND model_id IS NULL)) AND ((team_id IS NULL AND {team} IS NULL) OR team_id = {team}) AND permission_id IN (SELECT id FROM permissions WHERE guard_name = {guard})"
            )
            .delete()
            .await?;

            for permission_id in &permission_ids {
                db::query!(
                    tx,
                    "INSERT INTO model_has_permissions (permission_id, model_type, model_id, model_uuid, team_id) VALUES ({permission_id}, {model_type}, {int_id}, {text_id}, {team})"
                )
                .insert()
                .await?;
            }
            Ok(())
        })
        .await?;

        self.forget_model(model_type, &model_id, &guard).await;
        log::info!(
            "permission: permissions synced for {model_type} {}{} (guard `{guard}`): {}",
            model_id.display(),
            team_suffix(team),
            permissions.join(", ")
        );
        Ok(())
    }

    /// Attach a permission to a role. Both must share the same guard:
    /// they are resolved under the same guard
    /// with the same `guard`, so a cross-guard pair cannot reach this
    /// point: the lookup for the other guard's row fails first.
    pub(crate) async fn assign_permission_to_role(
        &self,
        role_name: &str,
        permission_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        let guard = self.guard(guard);
        let role_name = normalize_name(role_name, "role")?;
        let permission_name = normalize_name(permission_name, "permission")?;
        let role = self.require_role(&role_name, guard).await?;
        let permission = self.require_permission(&permission_name, guard).await?;
        let (role_id, permission_id) = (role.id, permission.id);
        if let Err(error) = db::query!(
            "INSERT INTO role_has_permissions (role_id, permission_id) VALUES ({role_id}, {permission_id})"
        )
        .insert()
        .await
        {
            let exists: Option<i64> = db::query!(
                "SELECT role_id FROM role_has_permissions WHERE role_id = {role_id} AND permission_id = {permission_id}"
            )
            .scalar()
            .await?;
            if exists.is_none() {
                return Err(error);
            }
        }
        self.forget_all().await;
        log::info!(
            "permission: permission `{}` assigned to role `{}` (guard `{guard}`)",
            permission.name,
            role.name
        );
        Ok(())
    }

    pub(crate) async fn revoke_permission_from_role(
        &self,
        role_name: &str,
        permission_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<()> {
        let guard = self.guard(guard);
        let role = self.require_role(role_name, guard).await?;
        let permission = self.require_permission(permission_name, guard).await?;
        let (role_id, permission_id) = (role.id, permission.id);
        db::query!(
            "DELETE FROM role_has_permissions WHERE role_id = {role_id} AND permission_id = {permission_id}"
        )
        .delete()
        .await?;
        self.forget_all().await;
        log::info!(
            "permission: permission `{}` revoked from role `{}` (guard `{guard}`)",
            permission.name,
            role.name
        );
        Ok(())
    }

    /// Permissions attached to a role (the role-side assignment
    /// query, `Roles::permissions_of`). The role is resolved like
    /// [ `Roles::find`](crate::Roles::find) (active team's role first, then
    /// global) but a missing role errors instead of returning an
    /// empty list, and it is never auto-created: this is a read, so
    /// `create_on_assign` must not turn a typo into a new role.
    pub(crate) async fn permissions_of_role(
        &self,
        role_name: &str,
        guard: Option<&str>,
    ) -> laravel::Result<Vec<Permission>> {
        let guard = self.guard(guard);
        let role_name = normalize_name(role_name, "role")?;
        let role = self.find_role(&role_name, guard).await?.ok_or_else(|| {
            laravel::Error::msg(format!(
                "role `{role_name}` does not exist for guard `{guard}`"
            ))
        })?;
        let role_id = role.id;
        let mut permissions = db::query!(
            "SELECT p.id, p.name, p.guard_name, p.created_at, p.updated_at FROM permissions p JOIN role_has_permissions rhp ON rhp.permission_id = p.id WHERE rhp.role_id = {role_id} AND p.guard_name = {guard} ORDER BY p.name"
        )
        .select_as::<Permission>()
        .await?;
        permissions.dedup_by(|b, a| a.id == b.id);
        Ok(permissions)
    }

    // -- lookup --------------------------------------------------------------

    /// Roles assigned to the model for `guard` (default guard when `None`).
    /// With teams enabled only the active team's roles are returned,
    /// plus global roles assigned in this team; another team's roles
    /// never appear. Results are deduped by role id, so a duplicate
    /// pivot row (two concurrent assigns of the same role, which the
    /// missing primary key cannot stop) never surfaces a role twice.
    pub(crate) async fn roles_of(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        guard: Option<&str>,
    ) -> laravel::Result<Vec<Role>> {
        let guard = self.guard(guard);
        let model_id = model_id.into();
        let (int_id, text_id) = model_id.parts();
        let team = self.effective_team();
        let mut roles = db::query!(
            "SELECT r.id, r.name, r.guard_name, r.team_id, r.created_at, r.updated_at FROM roles r JOIN model_has_roles mhr ON mhr.role_id = r.id WHERE mhr.model_type = {model_type} AND ((mhr.model_id = {int_id} AND mhr.model_uuid IS NULL) OR (mhr.model_uuid = {text_id} AND mhr.model_id IS NULL)) AND ((mhr.team_id IS NULL AND {team} IS NULL) OR mhr.team_id = {team}) AND (r.team_id IS NULL OR r.team_id = {team}) AND r.guard_name = {guard} ORDER BY r.name"
        )
        .select_as::<Role>()
        .await?;
        roles.dedup_by(|b, a| a.id == b.id);
        Ok(roles)
    }

    /// A model's permissions for `guard`: direct ones plus those inherited
    /// through its roles. Results are cached in the framework's shared
    /// cache store (see the Cache section in the module docs), so a
    /// revoke on one instance is visible to every other instance that
    /// shares the store. A cache failure never fails the check: the
    /// database is queried instead, and the entry is simply not stored.
    pub(crate) async fn permissions_of(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        guard: Option<&str>,
    ) -> laravel::Result<Vec<Permission>> {
        let guard = self.guard(guard);
        let model_id = model_id.into();
        let key = entry_key(
            model_type,
            &model_id,
            guard,
            self.teams,
            self.effective_team(),
        );
        let generation = self.shared_generation().await;
        if let Some(cached) = self.cached_permissions(&key, generation).await {
            return Ok(cached);
        }
        let (int_id, text_id) = model_id.parts();
        let team = self.effective_team();
        let permissions = db::query!(
            "SELECT p.id, p.name, p.guard_name, p.created_at, p.updated_at FROM permissions p WHERE p.guard_name = {guard} AND p.id IN (SELECT permission_id FROM model_has_permissions WHERE model_type = {model_type} AND ((model_id = {int_id} AND model_uuid IS NULL) OR (model_uuid = {text_id} AND model_id IS NULL)) AND ((team_id IS NULL AND {team} IS NULL) OR team_id = {team}) UNION SELECT rhp.permission_id FROM role_has_permissions rhp JOIN model_has_roles mhr ON mhr.role_id = rhp.role_id JOIN roles r ON r.id = mhr.role_id WHERE mhr.model_type = {model_type} AND ((mhr.model_id = {int_id} AND mhr.model_uuid IS NULL) OR (mhr.model_uuid = {text_id} AND mhr.model_id IS NULL)) AND ((mhr.team_id IS NULL AND {team} IS NULL) OR mhr.team_id = {team}) AND (r.team_id IS NULL OR r.team_id = {team}) AND r.guard_name = {guard}) ORDER BY p.name"
        )
        .select_as::<Permission>()
        .await?;

        // If a write bumped the generation while we were querying, do
        // not put the stale snapshot back. With no trustworthy
        // generation (cache failure) nothing is stored either.
        if let Some(generation) = generation {
            if self.shared_generation().await == Some(generation) {
                self.store_permissions(&key, generation, &permissions).await;
            }
        }
        Ok(permissions)
    }

    /// The current permission generation from the shared cache,
    /// or `None` when none can be trusted (a cache failure): the
    /// caller then bypasses the cache and queries the database.
    ///
    /// A missing key is NOT generation 0. Entries stored before
    /// a revoke carry the generation of their day; if a lost
    /// counter (expiry, eviction, a flushed store that kept the
    /// entries) read back as 0, an old entry stamped 0 would be
    /// trusted again and the revoked grant would resurrect.
    /// Instead a missing key is re-initialized — atomically,
    /// with `add` — to a fresh value no stored entry can carry,
    /// so every pre-existing entry is a miss. The loser of an
    /// initialization race re-reads the winner's value.
    async fn shared_generation(&self) -> Option<i64> {
        match cache::get::<i64>(GENERATION_KEY).await {
            Ok(Some(generation)) => Some(generation),
            Ok(None) => {
                let candidate = fresh_generation();
                match cache::add(
                    GENERATION_KEY,
                    candidate,
                    ExactDuration::from(GENERATION_TTL),
                )
                .await
                {
                    Ok(true) => Some(candidate),
                    Ok(false) => match cache::get::<i64>(GENERATION_KEY).await {
                        Ok(generation) => generation,
                        Err(error) => {
                            log::warn!(
                                "permission: shared cache read failed, loading from the database: {error}"
                            );
                            None
                        }
                    },
                    Err(error) => {
                        log::warn!(
                            "permission: shared cache write failed, loading from the database: {error}"
                        );
                        None
                    }
                }
            }
            Err(error) => {
                log::warn!(
                    "permission: shared cache read failed, loading from the database: {error}"
                );
                None
            }
        }
    }

    /// A cached permission list for `key`, trusted only when the
    /// generation it was stored under still matches. Returns `None`
    /// on a miss, a generation mismatch, or a cache failure.
    async fn cached_permissions(
        &self,
        key: &str,
        generation: Option<i64>,
    ) -> Option<Vec<Permission>> {
        // No trustworthy generation: no entry is trusted, not
        // even one stamped 0.
        let generation = generation?;
        warn_about_nondurable_cache_store();
        match cache::get::<CachedPermissions>(key).await {
            Ok(Some(entry)) if entry.generation == generation => Some(entry.permissions),
            Ok(_) => None,
            Err(error) => {
                log::warn!(
                    "permission: shared cache read failed, loading from the database: {error}"
                );
                None
            }
        }
    }

    /// Store a permission list in the shared cache, stamped with the
    /// generation it was loaded under. A cache failure only logs: the
    /// caller already has the database result.
    async fn store_permissions(&self, key: &str, generation: i64, permissions: &[Permission]) {
        let entry = CachedPermissions {
            generation,
            permissions: permissions.to_vec(),
        };
        if let Err(error) = cache::put(key, &entry, ExactDuration::from(self.cache_ttl)).await {
            log::warn!("permission: shared cache write failed, continuing without it: {error}");
        }
    }

    // -- checks --------------------------------------------------------------

    /// Whether any of the granted permissions covers the wanted one.
    /// With wildcards off this is exact name equality; with wildcards
    /// on it is Spatie's wildcard match (`posts.*` implies
    /// `posts.create`). A malformed granted name errors instead of
    /// matching silently.
    fn matches_any(&self, granted: &[Permission], wanted: &str) -> laravel::Result<bool> {
        if !self.wildcard {
            return Ok(granted.iter().any(|p| p.name == wanted));
        }
        let names: Vec<String> = granted.iter().map(|p| p.name.clone()).collect();
        let index = WildcardIndex::build(&names)?;
        Ok(index.implies(wanted))
    }

    /// Whether the granted permissions cover every wanted one.
    fn matches_all(&self, granted: &[Permission], wanted: &[String]) -> laravel::Result<bool> {
        if !self.wildcard {
            return Ok(wanted.iter().all(|w| granted.iter().any(|p| &p.name == w)));
        }
        let names: Vec<String> = granted.iter().map(|p| p.name.clone()).collect();
        let index = WildcardIndex::build(&names)?;
        Ok(wanted.iter().all(|w| index.implies(w)))
    }

    /// The model's direct permissions only (not inherited through
    /// roles), for `guard`.
    pub(crate) async fn direct_permissions_of(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        guard: &str,
    ) -> laravel::Result<Vec<Permission>> {
        let model_id = model_id.into();
        let (int_id, text_id) = model_id.parts();
        let team = self.effective_team();
        db::query!(
            "SELECT p.id, p.name, p.guard_name, p.created_at, p.updated_at FROM permissions p JOIN model_has_permissions mhp ON mhp.permission_id = p.id WHERE mhp.model_type = {model_type} AND ((mhp.model_id = {int_id} AND mhp.model_uuid IS NULL) OR (mhp.model_uuid = {text_id} AND mhp.model_id IS NULL)) AND ((mhp.team_id IS NULL AND {team} IS NULL) OR mhp.team_id = {team}) AND p.guard_name = {guard} ORDER BY p.name"
        )
        .select_as::<Permission>()
        .await
    }

    pub(crate) async fn has_role(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        role: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        let role = normalize_name(role, "role")?;
        Ok(self
            .roles_of(model_type, model_id, guard)
            .await?
            .iter()
            .any(|r| r.name == role))
    }

    pub(crate) async fn has_any_role(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        roles: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        let roles: Vec<String> = roles
            .iter()
            .map(|name| normalize_name(name, "role"))
            .collect::<laravel::Result<_>>()?;
        Ok(self
            .roles_of(model_type, model_id, guard)
            .await?
            .iter()
            .any(|r| roles.iter().any(|wanted| wanted == &r.name)))
    }

    /// `true` when the model has every listed role. An empty list is
    /// `false`: a check with no required roles must not pass, or a
    /// route guarded by a list built dynamically (from config, a route,
    /// a form) would be unguarded when that list comes back empty.
    /// This deliberately differs from upstream Spatie, whose
    /// `hasAllRoles([])` is vacuously true.
    pub(crate) async fn has_all_roles(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        roles: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        if roles.is_empty() {
            return Ok(false);
        }
        let roles: Vec<String> = roles
            .iter()
            .map(|name| normalize_name(name, "role"))
            .collect::<laravel::Result<_>>()?;
        let mine = self.roles_of(model_type, model_id, guard).await?;
        Ok(roles
            .iter()
            .all(|role| mine.iter().any(|r| &r.name == role)))
    }

    /// Whether the model has a permission, directly or through a role.
    pub(crate) async fn has_permission(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        let permission = normalize_name(permission, "permission")?;
        let granted = self.permissions_of(model_type, model_id, guard).await?;
        self.matches_any(&granted, &permission)
    }

    pub(crate) async fn has_any_permission(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permissions: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        let permissions: Vec<String> = permissions
            .iter()
            .map(|name| normalize_name(name, "permission"))
            .collect::<laravel::Result<_>>()?;
        let granted = self.permissions_of(model_type, model_id, guard).await?;
        for wanted in &permissions {
            if self.matches_any(&granted, wanted)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `true` when the model has every listed permission. An empty list
    /// is `false`, for the same reason as the role check: a check
    /// with no required permissions must not pass.
    pub(crate) async fn has_all_permissions(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permissions: &[&str],
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        if permissions.is_empty() {
            return Ok(false);
        }
        let permissions: Vec<String> = permissions
            .iter()
            .map(|name| normalize_name(name, "permission"))
            .collect::<laravel::Result<_>>()?;
        let granted = self.permissions_of(model_type, model_id, guard).await?;
        self.matches_all(&granted, &permissions)
    }

    /// Direct permissions only (not inherited through roles).
    pub(crate) async fn has_direct_permission(
        &self,
        model_type: &str,
        model_id: impl Into<ModelId>,
        permission: &str,
        guard: Option<&str>,
    ) -> laravel::Result<bool> {
        let permission = normalize_name(permission, "permission")?;
        let guard = self.guard(guard);
        let granted = self
            .direct_permissions_of(model_type, model_id, guard)
            .await?;
        self.matches_any(&granted, &permission)
    }

    // -- cache ----------------------------------------------------------------

    /// Bump the shared permission generation, invalidating every
    /// cached permission list on every instance that shares the store.
    /// A cache failure only logs: the database write already happened,
    /// and the entry TTL bounds how long a stale entry can survive.
    async fn bump_generation(&self) {
        match cache::increment_or_add(GENERATION_KEY, 1, ExactDuration::from(GENERATION_TTL)).await
        {
            Ok(_) => {}
            Err(error) => {
                log::error!("permission: could not bump the shared cache generation: {error}");
                // Best effort: drop the counter so the next reader
                // re-initializes a fresh generation and every
                // entry stored under the old one becomes a miss,
                // instead of stale entries surviving to their TTL
                // once the cache recovers.
                let _ = cache::forget(GENERATION_KEY).await;
            }
        }
    }

    /// Clear one model's cached permissions: forget its entry, then
    /// bump the generation so a concurrent load cannot put the stale
    /// snapshot back.
    async fn forget_model(&self, model_type: &str, model_id: &ModelId, guard: &str) {
        let key = entry_key(
            model_type,
            model_id,
            guard,
            self.teams,
            self.effective_team(),
        );
        if let Err(error) = cache::forget(&key).await {
            log::warn!("permission: could not forget the cached permissions for {model_type} {model_id}: {error}");
        }
        self.bump_generation().await;
    }

    /// Clear every cached permission list, on every instance sharing
    /// the store: bump the generation, which makes every stored entry
    /// a mismatch on its next read. This never flushes the whole
    /// cache store, so other data in the store is untouched.
    async fn forget_all(&self) {
        self.bump_generation().await;
    }

    /// Clear the cached permissions on every instance sharing the
    /// store (after out-of-band database changes, or after a revoke
    /// made outside this service). This bumps the shared generation,
    /// so every stored entry becomes a miss on its next read.
    pub(crate) async fn forget_cached_permissions(&self) {
        self.forget_all().await;
    }
}

/// A generation value no previously stored entry can carry: the
/// current time in nanoseconds (far above any counter value the
/// old increment-from-zero scheme reached), mixed with the
/// process id so two stores initialized in the same nanosecond
/// by different processes still differ.
fn fresh_generation() -> i64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos() as u64)
        .unwrap_or(0);
    let mixed = nanos ^ (u64::from(std::process::id()) << 32) ^ 0x9e37_79b9_7f4a_7c15;
    i64::try_from(mixed & (i64::MAX as u64)).unwrap_or(i64::MAX)
}

/// Warn once per process when the default cache store cannot back the
/// shared permission cache durably. The store's name is usually its
/// driver (`memory`, `database`, `redis`, `discard`); an app that
/// named a durable store something else still gets the documentation.
fn warn_about_nondurable_cache_store() {
    if CACHE_STORE_WARNED.swap(true, Ordering::Relaxed) {
        return;
    }
    let name = cache::manager().default_store_name().to_owned();
    if name == "memory" || name == "discard" {
        log::warn!(
            "permission: the permission cache uses the default cache store ({name}), which does not persist across restarts or processes; use a durable shared store (database or redis) in production, or a revoke on one instance will not reach the others"
        );
    }
}

/// The team part of a log line: ` (team 1)` when a team is active,
/// nothing when the scope is global.
fn team_suffix(team: Option<i64>) -> String {
    team.map_or_else(String::new, |id| format!(" (team {id})"))
}

/// Trim, reject empty / control / overlong names, and return the stored form.
fn normalize_name(name: &str, kind: &str) -> laravel::Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(laravel::Error::msg(format!(
            "{kind} name must not be empty"
        )));
    }
    if trimmed.chars().count() > 255 {
        return Err(laravel::Error::msg(format!(
            "{kind} name must be at most 255 characters"
        )));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(laravel::Error::msg(format!(
            "{kind} name must not contain control characters"
        )));
    }
    Ok(trimmed.to_owned())
}

#[cfg(test)]
mod name_tests {
    use super::normalize_name;

    #[test]
    fn rejects_empty_and_control_names() {
        assert!(normalize_name("", "role").is_err());
        assert!(normalize_name("   ", "role").is_err());
        assert!(normalize_name("ok\nname", "permission").is_err());
        assert_eq!(normalize_name("editor", "role").unwrap(), "editor");
    }

    #[test]
    fn trims_and_counts_characters_not_bytes() {
        assert_eq!(normalize_name("  admin  ", "role").unwrap(), "admin");
        // 255 Unicode scalar values is allowed; 256 is not.
        let ok = "é".repeat(255);
        assert!(normalize_name(&ok, "role").is_ok());
        let long = "é".repeat(256);
        assert!(normalize_name(&long, "role").is_err());
    }

    #[test]
    fn cache_keys_cannot_collide_across_model_type_and_id_kind() {
        // SECURITY PoC: ("a", text "1") and ("a:text", int 1) used to
        // produce the identical key, serving one model's grants to another.
        let a = super::entry_key("a", &super::ModelId::Text("1".into()), "web", false, None);
        let b = super::entry_key("a:text", &super::ModelId::Int(1), "web", false, None);
        assert_ne!(a, b);
        let c = super::entry_key("a", &super::ModelId::Int(1), "web:team:1", false, None);
        let d = super::entry_key("a", &super::ModelId::Int(1), "web", true, Some(1));
        assert_ne!(c, d);
    }

    #[test]
    fn fresh_generation_never_collides_with_counter_values() {
        // SECURITY: a re-initialized generation must not equal 0
        // or any small counter value an old entry may carry, or
        // losing the counter resurrects revoked grants.
        let generation = super::fresh_generation();
        assert!(generation > 1_000_000_000_000);
    }

    #[test]
    fn cache_ttl_is_clamped_below_generation_lifetime() {
        // SECURITY PoC: an entry outliving the 30-day generation
        // counter must not be trusted under a later generation.
        let core =
            super::Core::new("web").with_cache_ttl(std::time::Duration::from_secs(u64::MAX / 2));
        assert!(core.cache_ttl <= std::time::Duration::from_secs(7 * 24 * 3600));
    }
}
