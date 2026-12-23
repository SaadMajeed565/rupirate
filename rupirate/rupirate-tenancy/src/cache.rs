//! Tenant-scoped cache: the same keys, prefixed per tenant.
//!
//! The framework's cache has no tenant concept, so this wrapper prefixes
//! every key with `{prefix}:{tenant}:` while a tenant is current
//! (`tenant:acme:dashboard`). The prefix comes from the configuration
//! (`TENANCY_CACHE_PREFIX`, `tenant` by default); [`TenantCache::new`]
//! keeps that default, [`TenantCache::with_prefix`] overrides it.
//!
//! Key and tenant-id segments are percent-escaped (`%` → `%25`,
//! `:` → `%3A`) before they are joined, so a `:` in a key can never
//! collide with a `:` in a tenant id. Central requests (no tenant)
//! use the escaped key with no prefix, so a central caller passing the
//! literal key `tenant:acme:dashboard` reads the stored key
//! `tenant%3Aacme%3Adashboard` — never the tenant's value. Two tenants
//! can therefore share one cache store without ever reading each
//! other's values, and central code cannot craft a key into a tenant's
//! values.
//!
//! [`TenantCache::flush`] removes one tenant's keys. It works from a
//! per-tenant index: every [`TenantCache::put`] also records the
//! escaped key in a `:`-joined list stored under
//! `{prefix}:{tenant}:__keys`, and [`TenantCache::forget`] removes the
//! key from the index. The index is best-effort under concurrent
//! writes — two simultaneous puts can lose an index entry (the value
//! is still written, only the index entry can be lost, so `flush`
//! may leave that key behind). The key `__keys` is reserved: putting
//! a value under it overwrites the index.
//!
//! ```ignore
//! let cache = TenantCache::new();
//! cache.put("dashboard", &report, 10.minutes()).await?;
//! let report: Option<Report> = cache.get("dashboard").await?;
//! ```

use laravel::cache;
use laravel::time::{ToSpan, ZonedDateTimeArithmetic};
use serde::{Deserialize, Serialize};

use crate::context::TenantContext;

/// Escape one cache-key segment: `%` first, then `:`, so the join
/// separator can never appear inside a segment.
fn escape_segment(value: &str) -> String {
    value.replace('%', "%25").replace(':', "%3A")
}

/// The flush-index key is reserved: a caller value under it would
/// overwrite the index, letting a later `flush` be aimed at chosen
/// keys (or lose track of real ones). Refuse it outright.
fn reject_reserved(key: &str) -> laravel::Result<()> {
    if key == "__keys" {
        return Err(laravel::Error::msg(
            "tenancy: cache key `__keys` is reserved for the flush index",
        ));
    }
    Ok(())
}

/// A cache that scopes its keys to the current tenant.
pub struct TenantCache {
    prefix: String,
}

impl TenantCache {
    /// A cache with the default prefix (`tenant`).
    pub fn new() -> Self {
        Self::with_prefix("tenant")
    }

    /// A cache with an explicit prefix (what [`crate::Tenancy::cache`] uses
    /// for the configured `TENANCY_CACHE_PREFIX`).
    pub fn with_prefix(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
        }
    }

    /// The prefix this cache scopes tenant keys with.
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The key as stored: `{prefix}:{tenant}:{key}` while a tenant is
    /// current (both segments escaped), the escaped key alone for
    /// central requests.
    pub fn key(&self, key: &str) -> String {
        match TenantContext::current_id() {
            Some(id) => format!(
                "{}:{}:{}",
                escape_segment(&self.prefix),
                escape_segment(&id),
                escape_segment(key)
            ),
            None => escape_segment(key),
        }
    }

    /// Read a value, or `None` on a miss.
    pub async fn get<T: for<'de> Deserialize<'de>>(&self, key: &str) -> laravel::Result<Option<T>> {
        reject_reserved(key)?;
        cache::get(&self.key(key)).await
    }

    /// Store a value with a time-to-live, e.g. `10.minutes()`.
    ///
    /// Also records the key in the per-tenant index
    /// [`TenantCache::flush`] reads, so the key can be flushed later.
    /// An index write that fails is logged and ignored: the value is
    /// stored either way, and only the index entry is lost.
    pub async fn put<T: Serialize + Send + Sync>(
        &self,
        key: &str,
        value: &T,
        ttl: impl Into<ZonedDateTimeArithmetic>,
    ) -> laravel::Result<()> {
        reject_reserved(key)?;
        cache::put(&self.key(key), value, ttl).await?;
        if let Err(error) = self.index_add(key).await {
            log::warn!("tenancy: could not record cache key `{key}` in the flush index: {error}");
        }
        Ok(())
    }

    /// Whether a key exists.
    pub async fn has(&self, key: &str) -> laravel::Result<bool> {
        reject_reserved(key)?;
        cache::has(&self.key(key)).await
    }

    /// Remove a key, and drop it from the per-tenant index.
    pub async fn forget(&self, key: &str) -> laravel::Result<()> {
        reject_reserved(key)?;
        cache::forget(&self.key(key)).await?;
        if let Err(error) = self.index_remove(key).await {
            log::warn!("tenancy: could not remove cache key `{key}` from the flush index: {error}");
        }
        Ok(())
    }

    /// Remove every key the current tenant put through this cache (or
    /// every central key, when no tenant is current). Other tenants'
    /// keys are untouched, and so are keys written outside this cache
    /// — `flush` only knows the keys [`TenantCache::put`] recorded in
    /// the index.
    ///
    /// Best-effort under concurrent writes: a key whose index entry
    /// was lost by a racing put stays behind. A flush that fails
    /// part-way returns the error and leaves the index in place, so a
    /// later flush can retry the keys it did not reach.
    pub async fn flush(&self) -> laravel::Result<()> {
        let index = self.read_index().await?;
        for segment in &index {
            cache::forget(&self.stored_key_for_segment(segment)).await?;
        }
        cache::forget(&self.index_key()).await?;
        Ok(())
    }

    /// The stored key of the flush index: `{prefix}:{tenant}:__keys`
    /// while a tenant is current, `__keys` for central requests.
    fn index_key(&self) -> String {
        self.key("__keys")
    }

    /// The stored key a recorded index segment belongs to: the segment
    /// is already the escaped user key, so it is joined back onto the
    /// tenant prefix rather than re-escaped.
    fn stored_key_for_segment(&self, segment: &str) -> String {
        match TenantContext::current_id() {
            Some(id) => format!(
                "{}:{}:{}",
                escape_segment(&self.prefix),
                escape_segment(&id),
                segment
            ),
            None => segment.to_owned(),
        }
    }

    /// The index entries: the escaped user keys this tenant (or
    /// central) recorded, in put order. Missing or empty index reads
    /// as no keys.
    async fn read_index(&self) -> laravel::Result<Vec<String>> {
        let stored: Option<String> = cache::get(&self.index_key()).await?;
        Ok(stored
            .map(|joined| {
                joined
                    .split(':')
                    .filter(|segment| !segment.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Write the index back: a `:`-joined list under the index key
    /// with a 30-day TTL (longer than any value it tracks, so the
    /// index outlives the keys), or clear the index when it is empty.
    async fn write_index(&self, keys: &[String]) -> laravel::Result<()> {
        if keys.is_empty() {
            cache::forget(&self.index_key()).await?;
        } else {
            cache::put(&self.index_key(), &keys.join(":"), 30.days()).await?;
        }
        Ok(())
    }

    /// Record a key in the index, unless it is already there. The
    /// index key itself (`__keys`) is never recorded: writing it
    /// would overwrite the index.
    async fn index_add(&self, key: &str) -> laravel::Result<()> {
        if key == "__keys" {
            return Ok(());
        }
        let segment = escape_segment(key);
        let mut index = self.read_index().await?;
        if !index.contains(&segment) {
            index.push(segment);
            self.write_index(&index).await?;
        }
        Ok(())
    }

    /// Drop a key from the index, if it is there.
    async fn index_remove(&self, key: &str) -> laravel::Result<()> {
        if key == "__keys" {
            return Ok(());
        }
        let segment = escape_segment(key);
        let mut index = self.read_index().await?;
        if let Some(position) = index.iter().position(|entry| entry == &segment) {
            index.remove(position);
            self.write_index(&index).await?;
        }
        Ok(())
    }
}

impl Default for TenantCache {
    fn default() -> Self {
        Self::new()
    }
}
