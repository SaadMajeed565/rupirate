//! Framework events dispatched by the response cache, upstream's
//! `ResponseCacheHit`, `CacheMissed`, `ClearingResponseCache` and
//! `ClearedResponseCache`, plus `ClearingResponseCacheFailed` when a
//! clear fails.
//!
//! Dispatching an event must never fail a request or a command: a
//! listener failure, or dispatching outside an application scope, is
//! swallowed. Listen for these in the application with
//! `with_events(|events, _| events.listen(...))`.

use futures_util::FutureExt;

/// A cached response was served for a request.
#[derive(Clone, Debug)]
pub struct ResponseCacheHit {
    /// The cache key that hit.
    pub key: String,
    /// The request URL that was served from cache.
    pub url: String,
    /// Seconds since the entry was stored.
    pub age_secs: u64,
}

/// A cacheable request found no usable cached response.
#[derive(Clone, Debug)]
pub struct CacheMissed {
    /// The cache key that missed.
    pub key: String,
    /// The request URL that ran its handler.
    pub url: String,
}

/// The response cache is about to be cleared.
#[derive(Clone, Debug)]
pub struct ClearingResponseCache;

/// The response cache was cleared.
#[derive(Clone, Debug)]
pub struct ClearedResponseCache;

/// Clearing the response cache failed.
#[derive(Clone, Debug)]
pub struct ClearingResponseCacheFailed {
    /// The error that stopped the clear.
    pub error: String,
}

/// Dispatch an event, swallowing every failure: a listener error, or
/// dispatching with no application scope, must never break the request
/// or command that triggered the event.
pub(crate) async fn dispatch_best_effort<E: Send + Sync + 'static>(event: E) {
    let dispatched = std::panic::AssertUnwindSafe(laravel::event::dispatch(event))
        .catch_unwind()
        .await;
    // A listener failure, or dispatching outside a scope, is ignored
    // on purpose: cache observability must never fail a request.
    let _ = dispatched;
}
