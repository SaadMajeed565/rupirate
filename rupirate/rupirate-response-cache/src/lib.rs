//! Response Cache: full-page response caching for Laravel Rust.
//!
//! Successful public GET and HEAD responses are stored in the
//! application cache and served on repeat requests, with an
//! `X-Cache` header marking hits and misses.
//!
//! ```ignore
//! // src/app.rs
//! use rupirate_response_cache::cache_response;
//!
//! Application::configure()
//!     .with_middleware(|middleware, _| {
//!         middleware.web(|web| {
//!             web.append(cache_response);
//!         });
//!     })
//! ```

pub mod commands;
pub mod config;
pub mod events;
pub mod middleware;
pub mod provider;
pub mod replacer;
pub mod response_cache;

pub use config::ResponseCacheConfig;
pub use events::{
    CacheMissed, ClearedResponseCache, ClearingResponseCache, ClearingResponseCacheFailed,
    ResponseCacheHit,
};
pub use middleware::{cache_response, do_not_cache_response, CacheResponse, DoNotCache};
pub use provider::ResponseCacheServiceProvider;
pub use replacer::{CsrfTokenReplacer, Replacer, CSRF_TOKEN_PLACEHOLDER};
pub use response_cache::{CachedResponse, ResponseCache};
