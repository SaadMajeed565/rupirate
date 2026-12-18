//! Deduplication: providers retry deliveries, and a retry must
//! not run your handler twice.
//!
//! The key is the provider's own delivery or message identifier.
//! A delivery with no identifier is never deduplicated: guessing
//! a key from the contents would eventually swallow a legitimate
//! repeat email.

use std::collections::{HashSet, VecDeque};
use std::sync::Mutex;

/// Where seen-delivery keys live.
///
/// `claim` must be atomic: two concurrent deliveries of the same
/// email race, and exactly one may win. `release` undoes a claim
/// when the handler failed, so the provider's retry is processed
/// again. Implement this over your database (a unique column and
/// an insert) when deliveries can land on more than one process;
/// the in-memory store covers a single process.
pub trait DedupStore: Send + Sync {
    /// Claim a key. `true` means this delivery is the first and
    /// should be handled; `false` means it is a duplicate.
    fn claim(&self, key: &str) -> bool;

    /// Release a claim after a handler failure.
    fn release(&self, key: &str);
}

/// A bounded in-memory [`DedupStore`]: the most recent
/// `capacity` keys, evicted oldest-first. Bounded on purpose: an
/// unbounded seen-set is a memory leak an attacker can drive by
/// sending mail. The trade-off is stated plainly: a retry that
/// arrives after its key was evicted, or after a restart, runs
/// the handler again. Size the capacity to your retry window,
/// or implement [`DedupStore`] over your database.
pub struct InMemoryDedup {
    capacity: usize,
    state: Mutex<(HashSet<String>, VecDeque<String>)>,
}

impl InMemoryDedup {
    /// The default capacity: 10,000 recent deliveries.
    pub const DEFAULT_CAPACITY: usize = 10_000;

    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.clamp(1, 1_000_000),
            state: Mutex::new((HashSet::new(), VecDeque::new())),
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.state.lock().map(|state| state.0.len()).unwrap_or(0)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for InMemoryDedup {
    fn default() -> Self {
        Self::new(Self::DEFAULT_CAPACITY)
    }
}

impl DedupStore for InMemoryDedup {
    fn claim(&self, key: &str) -> bool {
        let Ok(mut state) = self.state.lock() else {
            // A poisoned lock means a handler panicked while
            // holding it. Fail closed for deduplication: treat
            // the delivery as a duplicate rather than risk
            // double-processing. The provider retry after a
            // restart recovers it.
            return false;
        };
        if state.0.contains(key) {
            return false;
        }
        state.0.insert(key.to_string());
        state.1.push_back(key.to_string());
        while state.1.len() > self.capacity {
            if let Some(oldest) = state.1.pop_front() {
                state.0.remove(&oldest);
            }
        }
        true
    }

    fn release(&self, key: &str) {
        if let Ok(mut state) = self.state.lock() {
            state.0.remove(key);
            state.1.retain(|seen| seen != key);
        }
    }
}
