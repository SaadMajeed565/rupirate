//! Tenant-scoped Redis: [`TenantRedis`].
//!
//! Direct Redis use outside the cache store — a lock, a counter, a
//! pub/sub channel — stays tenant-scoped by prefixing every key with
//! the current tenant id. The cache store itself is already
//! tenant-scoped through [`crate::TenantCache`] on every store,
//! including Redis, so use this class only for Redis calls that do
//! not go through the cache.
//!
//! The key is `{prefix}:{tenant}:{key}` with both segments
//! percent-escaped the same way [`crate::TenantCache`] escapes them,
//! so a `:` in a key can never collide with a `:` in a tenant id and
//! central code cannot craft a key into a tenant's values. When no
//! tenant is current the escaped key is used unchanged, the same
//! convention as [`crate::TenantCache`].
//!
//! [`Tenancy::redis`](crate::Tenancy::redis) builds one with the
//! configured `TENANCY_CACHE_PREFIX`; [`TenantRedis::new`] uses the
//! default prefix (`tenant`) without a service instance.
//!
//! Key prefixing ([`TenantRedis::key`]) always works. The command
//! methods (`get`, `set`, `incr`, `publish`, ...) need this crate's
//! `redis` feature, which forwards the framework's own `redis`
//! feature (`redis = ["laravel-rust/redis"]`): `laravel::redis` is
//! compiled only under that feature, and enabling it here is the
//! clean, framework-supported way to reach it — the internal
//! `laravel-rust-redis` crate is not a public dependency. The feature
//! is off by default, so applications that never touch Redis directly
//! pay nothing for it. Note that Cargo feature unification means
//! enabling it also enables the framework's cache/http/queue Redis
//! integrations in the application.
//!
//! The command methods are verified against a live Redis server
//! (2026-12-15: set/incr/get/exists/set_nx/publish/del and tenant
//! isolation), in addition to compilation and the key-string tests.

use crate::TenantCache;

/// Redis scoped to the current tenant: prefixed keys, and (with the
/// `redis` feature) prefixed commands on the default or a named
/// connection.
#[derive(Clone, Debug)]
pub struct TenantRedis {
    prefix: String,
    connection: Option<String>,
}

impl TenantRedis {
    /// A tenant Redis with the default prefix (`tenant`), on the
    /// application's default Redis connection.
    pub fn new() -> Self {
        Self::with_prefix("tenant")
    }

    /// A tenant Redis with an explicit prefix (what
    /// [`Tenancy::redis`](crate::Tenancy::redis) uses for the
    /// configured `TENANCY_CACHE_PREFIX`).
    pub fn with_prefix(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
            connection: None,
        }
    }

    /// Use a named Redis connection instead of the default one
    /// (`config.redis` connection names, e.g. `"cache"`).
    pub fn on_connection(mut self, name: impl Into<String>) -> Self {
        self.connection = Some(name.into());
        self
    }

    /// The prefix this instance scopes tenant keys with.
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The Redis key for `key` under the current tenant:
    /// `{prefix}:{tenant}:{key}` (both segments escaped), or the
    /// escaped key alone for central requests. Use it to scope any
    /// framework Redis call this class does not wrap — pass the
    /// returned key, never the raw one.
    pub fn key(&self, key: &str) -> String {
        TenantCache::with_prefix(self.prefix.clone()).key(key)
    }

    /// The pub/sub channel for `channel` under the current tenant.
    /// Channels are prefixed exactly like keys, so tenants never hear
    /// each other's messages and central code cannot publish into a
    /// tenant's channel by naming it literally.
    pub fn channel(&self, channel: &str) -> String {
        self.key(channel)
    }
}

impl Default for TenantRedis {
    fn default() -> Self {
        Self::new()
    }
}

/// Command methods, compiled only with the `redis` feature. Every
/// method prefixes its key (or channel) through
/// [`TenantRedis::key`] before it reaches the framework connection,
/// and takes a single key: multi-key commands are deliberately not
/// wrapped, because one call must never span two tenants' keys. For
/// anything not wrapped here, prefix with [`TenantRedis::key`] and
/// call `laravel::redis` directly.
#[cfg(feature = "redis")]
impl TenantRedis {
    /// The framework connection this instance targets, resolved
    /// lazily per call (lookups never open a connection).
    fn connection(&self) -> laravel::Result<laravel::redis::Connection> {
        match &self.connection {
            Some(name) => laravel::redis::connection(name),
            None => laravel::redis::default_connection(),
        }
    }

    /// Get the string value of `key` under the current tenant, or
    /// `None` when it doesn't exist.
    pub async fn get(&self, key: &str) -> laravel::Result<Option<String>> {
        use laravel::redis::Commands;
        let mut connection = self.connection()?;
        Ok(connection.get(self.key(key)).await?)
    }

    /// Set `key` to `value` under the current tenant.
    pub async fn set(&self, key: &str, value: impl ToString) -> laravel::Result<()> {
        use laravel::redis::Commands;
        let mut connection = self.connection()?;
        Ok(connection.set(self.key(key), value.to_string()).await?)
    }

    /// Set `key` to `value` under the current tenant, expiring after
    /// `ttl`. Sub-second positive durations round up to one second,
    /// matching Redis's `SETEX` granularity; a zero `ttl` is an
    /// error, not a silent no-expiry write.
    pub async fn set_ex(
        &self,
        key: &str,
        value: impl ToString,
        ttl: std::time::Duration,
    ) -> laravel::Result<()> {
        use laravel::redis::Commands;
        let seconds = ttl_seconds(ttl)?;
        let mut connection = self.connection()?;
        Ok(connection
            .set_ex(self.key(key), value.to_string(), seconds)
            .await?)
    }

    /// Set `key` to `value` under the current tenant only if it
    /// doesn't already exist. Returns `true` when the key was set.
    /// This is the lock-acquire primitive; pair it with
    /// [`TenantRedis::expire`] or use `set_ex` semantics via a script
    /// if the lock must never be left without a lifetime.
    pub async fn set_nx(&self, key: &str, value: impl ToString) -> laravel::Result<bool> {
        use laravel::redis::Commands;
        let mut connection = self.connection()?;
        Ok(connection.set_nx(self.key(key), value.to_string()).await?)
    }

    /// Delete `key` under the current tenant. Returns how many keys
    /// were removed (0 or 1).
    pub async fn del(&self, key: &str) -> laravel::Result<usize> {
        use laravel::redis::Commands;
        let mut connection = self.connection()?;
        Ok(connection.del(self.key(key)).await?)
    }

    /// Whether `key` exists under the current tenant.
    pub async fn exists(&self, key: &str) -> laravel::Result<bool> {
        use laravel::redis::Commands;
        let mut connection = self.connection()?;
        Ok(connection.exists(self.key(key)).await?)
    }

    /// Make `key` expire after `ttl` under the current tenant.
    /// Returns `true` when the key exists. A zero `ttl` is an error:
    /// Redis would delete the key immediately, which is `del`, not
    /// an expiry.
    pub async fn expire(&self, key: &str, ttl: std::time::Duration) -> laravel::Result<bool> {
        use laravel::redis::Commands;
        let seconds = i64::try_from(ttl_seconds(ttl)?)
            .map_err(|_| laravel::Error::msg("tenancy: Redis TTL is too large"))?;
        let mut connection = self.connection()?;
        Ok(connection.expire(self.key(key), seconds).await?)
    }

    /// Increment the integer stored at `key` under the current tenant
    /// by `delta` and return the new value.
    pub async fn incr(&self, key: &str, delta: i64) -> laravel::Result<isize> {
        use laravel::redis::Commands;
        let mut connection = self.connection()?;
        Ok(connection.incr(self.key(key), delta).await?)
    }

    /// Decrement the integer stored at `key` under the current tenant
    /// by `delta` and return the new value.
    pub async fn decr(&self, key: &str, delta: i64) -> laravel::Result<isize> {
        use laravel::redis::Commands;
        let mut connection = self.connection()?;
        Ok(connection.decr(self.key(key), delta).await?)
    }

    /// Publish `message` on `channel` under the current tenant, and
    /// return how many subscribers received it. Strings, numbers, and
    /// booleans are sent as they are; structs, maps, and collections
    /// are sent as JSON (the framework connection's rule).
    pub async fn publish(
        &self,
        channel: &str,
        message: impl serde::Serialize,
    ) -> laravel::Result<usize> {
        self.connection()?
            .publish(&self.channel(channel), message)
            .await
    }
}

/// Whole seconds for a TTL, rounding sub-second remainders up so a
/// positive duration never becomes a zero-second expiry. A zero TTL
/// is an error: `SETEX` rejects it and `EXPIRE 0` deletes the key,
/// neither of which is what a caller passing `Duration::ZERO` to an
/// expiry method should get silently.
#[cfg(feature = "redis")]
fn ttl_seconds(ttl: std::time::Duration) -> laravel::Result<u64> {
    if ttl.is_zero() {
        return Err(laravel::Error::msg(
            "tenancy: Redis TTL must be greater than zero",
        ));
    }
    Ok(ttl.as_secs() + u64::from(ttl.subsec_nanos() > 0))
}

#[cfg(all(test, feature = "redis"))]
mod tests {
    use super::ttl_seconds;
    use std::time::Duration;

    #[test]
    fn zero_ttl_is_an_error_not_a_delete() {
        assert!(ttl_seconds(Duration::ZERO).is_err());
        assert_eq!(ttl_seconds(Duration::from_millis(1)).unwrap(), 1);
        assert_eq!(ttl_seconds(Duration::from_secs(30)).unwrap(), 30);
        assert_eq!(ttl_seconds(Duration::from_millis(30_500)).unwrap(), 31);
    }
}
