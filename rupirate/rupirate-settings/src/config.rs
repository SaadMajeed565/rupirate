use laravel::config::Section;

/// Configuration for the settings package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct SettingsConfig {
    /// The database table settings live in.
    #[env("SETTINGS_TABLE", default = "settings")]
    pub table: String,

    /// Cache all settings in memory after the first read, so hot settings
    /// cost no query. Writes on this process update the cache; other processes
    /// still need [`Settings::clear_cache`] (or disable caching) to see them.
    #[env("SETTINGS_CACHE", default = true)]
    pub cache: bool,

    /// How long the in-memory cache lives, in seconds. `0` (the
    /// default) never expires: the cache is only refreshed by writes
    /// on this process or [`Settings::clear_cache`].
    #[env("SETTINGS_CACHE_TTL", default = 0)]
    pub cache_ttl: u64,

    /// Where settings live: `"database"` (the default, one row per
    /// key), `"memory"` (an in-memory store — handy for tests, or
    /// for apps with no database; nothing persists across restarts),
    /// or `"redis"` (needs the crate's `redis` feature).
    #[env("SETTINGS_DRIVER", default = "database")]
    pub driver: String,

    /// Named framework Redis connection the redis driver uses.
    #[env("SETTINGS_REDIS_CONNECTION", default = "default")]
    pub redis_connection: String,

    /// Key prefix for the redis driver: values live in the hash
    /// `{prefix}:values`, locks in the set `{prefix}:locked`.
    #[env("SETTINGS_REDIS_PREFIX", default = "settings")]
    pub redis_prefix: String,
}
