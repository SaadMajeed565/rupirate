//! The bounded in-memory lookup cache.
//!
//! IP geography changes slowly, so caching is the default. The
//! cache is bounded twice, by entry count and by TTL, and negative
//! answers (no location found) expire sooner than positive ones.
//! It is per-process: several servers each keep their own, which is
//! fine for geography and keeps no shared state to poison.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::location::{Location, LocationSource};

/// Cache counters, for health checks and tuning.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Lookups answered from the cache.
    pub hits: u64,
    /// Lookups that went to the driver.
    pub misses: u64,
    /// Entries currently held.
    pub entries: usize,
}

enum Cached {
    Found(Box<Location>),
    NotFound,
}

struct Entry {
    value: Cached,
    expires_at: Instant,
}

struct Inner {
    entries: HashMap<IpAddr, Entry>,
    order: VecDeque<IpAddr>,
    hits: u64,
    misses: u64,
}

/// A bounded TTL cache keyed by normalized IP address.
pub struct LocationCache {
    capacity: usize,
    ttl: Duration,
    negative_ttl: Duration,
    inner: Mutex<Inner>,
}

impl LocationCache {
    /// A capacity of zero disables caching.
    #[must_use]
    pub fn new(capacity: usize, ttl: Duration, negative_ttl: Duration) -> Self {
        Self {
            capacity,
            ttl,
            negative_ttl,
            inner: Mutex::new(Inner {
                entries: HashMap::new(),
                order: VecDeque::new(),
                hits: 0,
                misses: 0,
            }),
        }
    }

    /// A cached location, marked with `LocationSource::Cache`, or
    /// `None` on a miss or an expired entry. A cached negative
    /// answer returns `Some(None)`.
    pub fn get(&self, ip: IpAddr) -> Option<Option<Location>> {
        if self.capacity == 0 {
            return None;
        }
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let expired = match inner.entries.get(&ip) {
            Some(entry) => entry.expires_at <= Instant::now(),
            None => {
                inner.misses += 1;
                return None;
            }
        };
        if expired {
            inner.entries.remove(&ip);
            inner.misses += 1;
            return None;
        }
        inner.hits += 1;
        match &inner.entries[&ip].value {
            Cached::Found(location) => {
                let mut location = (**location).clone();
                location.source = LocationSource::Cache;
                Some(Some(location))
            }
            Cached::NotFound => Some(None),
        }
    }

    pub fn put(&self, ip: IpAddr, location: Location) {
        self.insert(ip, Cached::Found(Box::new(location)), self.ttl);
    }

    pub fn put_not_found(&self, ip: IpAddr) {
        self.insert(ip, Cached::NotFound, self.negative_ttl);
    }

    fn insert(&self, ip: IpAddr, value: Cached, ttl: Duration) {
        if self.capacity == 0 || ttl.is_zero() {
            return;
        }
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !inner.entries.contains_key(&ip) {
            inner.order.push_back(ip);
        }
        inner.entries.insert(
            ip,
            Entry {
                value,
                expires_at: Instant::now() + ttl,
            },
        );
        // Evict oldest first until within capacity. The order queue
        // may hold addresses already removed; skip those.
        while inner.entries.len() > self.capacity {
            match inner.order.pop_front() {
                Some(oldest) => {
                    inner.entries.remove(&oldest);
                }
                None => break,
            }
        }
        // Keep the queue from growing without bound across refreshes.
        if inner.order.len() > self.capacity.saturating_mul(2).saturating_add(16) {
            let order = std::mem::take(&mut inner.order);
            inner.order = order
                .into_iter()
                .filter(|ip| inner.entries.contains_key(ip))
                .collect();
        }
    }

    /// Drop every entry.
    pub fn clear(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.entries.clear();
        inner.order.clear();
    }

    #[must_use]
    pub fn stats(&self) -> CacheStats {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        CacheStats {
            hits: inner.hits,
            misses: inner.misses,
            entries: inner.entries.len(),
        }
    }
}
