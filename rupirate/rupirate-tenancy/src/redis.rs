//! Per-tenant Redis key prefixing.
//!
//! [`Tenancy::redis_key`] prefixes a raw Redis key with the current
//! tenant id, so direct Redis use — outside the cache store — stays
//! tenant-scoped. The cache store itself is already tenant-scoped
//! through [`crate::TenantCache`] on every store, including Redis, so
//! use [`Tenancy::redis_key`] only for Redis calls that do not go
//! through the cache (a lock, a counter, a pub/sub channel name).
//!
//! The key is `{cache_prefix}:{tenant}:{key}` with the default cache
//! prefix (`tenant`) and both segments percent-escaped the same way
//! [`crate::TenantCache`] escapes them. When no tenant is current it
//! returns the escaped key unchanged, the same convention as
//! [`crate::TenantCache`]. An application that configured a different
//! `TENANCY_CACHE_PREFIX` and needs the configured prefix here should
//! use `tenancy.cache().key(key)` instead.
//!
//! No live Redis verification is possible on this VM — there is no
//! Redis server here — so `redis_key` is verified at the key-string
//! level only. A `TenantRedis` wrapper around the framework's
//! `laravel::redis::Connection` (`get` / `set` / `del`) was not built:
//! `laravel::redis` is behind the `redis` feature, which this crate
//! does not enable, so the wrapper cannot compile without a
//! Cargo.toml change. Enabling the feature and adding the wrapper is
//! a coordinator decision, not a code problem — the key function is
//! the whole feature until then.

use crate::{Tenancy, TenantCache};

impl Tenancy {
    /// The Redis key for `key` under the current tenant:
    /// `tenant:{tenant}:{key}` (both segments escaped), or the escaped
    /// key alone for central requests.
    pub fn redis_key(key: &str) -> String {
        TenantCache::new().key(key)
    }
}
