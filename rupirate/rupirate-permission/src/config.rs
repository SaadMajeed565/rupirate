use laravel::config::Section;

/// Configuration for the permission package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct PermissionConfig {
    /// Guard name used when a role or permission is created / checked
    /// without an explicit guard.
    #[env("PERMISSION_DEFAULT_GUARD", default = "web")]
    pub default_guard: String,

    /// When `true`, `Roles::give` / `Permissions::give` /
    /// `Roles::assign_permission` create the named role/permission if it
    /// is missing. Default `false` (Spatie-like): typos fail instead of
    /// silently creating a new role.
    #[env("PERMISSION_CREATE_ON_ASSIGN", default = false)]
    pub create_on_assign: bool,

    /// When `true`, permission checks use Spatie-style wildcard
    /// matching: a granted `posts.*` matches `posts.create`,
    /// `posts.edit`, and everything else under `posts`, `*.create`
    /// matches any `*.create`, and `posts.create,edit` matches both
    /// actions. Default `false`: checks are exact name matches, as
    /// upstream Spatie behaves with wildcards off.
    #[env("PERMISSION_ENABLE_WILDCARD", default = false)]
    pub enable_wildcard: bool,

    /// How long a cached permission list lives in the shared cache
    /// store, in seconds. A revoke still clears it immediately; the
    /// TTL only bounds how long a stale entry can survive if an
    /// invalidation is missed. Default 3600 (one hour).
    #[env("PERMISSION_CACHE_TTL_SECONDS", default = 3600)]
    pub cache_ttl_seconds: u64,

    /// When `true`, roles and permissions are scoped per team
    /// (upstream Spatie's teams feature): assignments carry the
    /// active team id, and checks use it. Default `false`: teams are
    /// off and every row is global, as before.
    #[env("PERMISSION_ENABLE_TEAMS", default = false)]
    pub enable_teams: bool,
}
