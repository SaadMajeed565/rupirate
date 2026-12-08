use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use laravel::cache;
use laravel::http::Request;
use laravel::time::ExactDuration;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::ResponseCacheConfig;
use crate::events::{
    dispatch_best_effort, CacheMissed, ClearedResponseCache, ClearingResponseCache,
    ClearingResponseCacheFailed, ResponseCacheHit,
};
use crate::replacer::Replacer;

/// One cached response: status, headers, and body bytes.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CachedResponse {
    /// HTTP status code.
    pub status: u16,
    /// Response headers (name, value). Stored entries never contain
    /// `set-cookie`: the middleware judges a response on its raw
    /// headers, then strips the cookie before storing.
    pub headers: Vec<(String, String)>,
    /// Response body bytes.
    pub body: Vec<u8>,
    /// Unix seconds when the response was stored. `0` for entries
    /// stored before this field existed.
    #[serde(default)]
    pub cached_at: u64,
    /// `Vary` header names from the stored response, lowercased.
    #[serde(default)]
    pub vary: Vec<String>,
    /// The request header values seen at store time, one per [`Self::vary`] name.
    #[serde(default)]
    pub vary_values: Vec<(String, String)>,
}

impl CachedResponse {
    /// Build a response for storage, stamping it with the current time.
    pub fn new(status: u16, headers: Vec<(String, String)>, body: Vec<u8>) -> Self {
        Self {
            status,
            headers,
            body,
            cached_at: unix_now(),
            vary: vec![],
            vary_values: vec![],
        }
    }

    /// Seconds since this entry was stored.
    pub fn age_secs(&self) -> u64 {
        unix_now().saturating_sub(self.cached_at)
    }

    /// The response's `Cache-Control` directives, lowercased and split.
    fn directives(&self) -> Vec<String> {
        self.headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("cache-control"))
            .flat_map(|(_, value)| value.split(','))
            .map(|directive| directive.trim().to_ascii_lowercase())
            .filter(|directive| !directive.is_empty())
            .collect()
    }

    /// The value of one `Cache-Control` directive, without quotes.
    fn directive_value(&self, name: &str) -> Option<String> {
        let prefix = format!("{name}=");
        self.directives().into_iter().find_map(|directive| {
            directive
                .strip_prefix(prefix.as_str())
                .map(|raw| raw.trim_matches('"').to_string())
        })
    }

    /// `true` when the cached response must not be served (e.g. it says
    /// `Cache-Control: no-store`).
    pub fn is_no_store(&self) -> bool {
        self.directives()
            .iter()
            .any(|directive| directive == "no-store" || directive == "no-cache")
    }

    /// `true` when the response belongs to one user and must never be
    /// shared through the cache: it sets a cookie, or it is marked
    /// `Cache-Control: private`. Such responses must neither be stored
    /// nor served from the cache, even when they were cached before
    /// this check existed.
    pub fn is_private(&self) -> bool {
        self.headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
            || self
                .directives()
                .iter()
                .any(|directive| directive == "private")
    }

    /// `true` when the response varies by everything (`Vary: *`): it
    /// can never be served from the cache, because no request can prove
    /// it matches.
    pub fn is_vary_star(&self) -> bool {
        self.headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("vary"))
            .flat_map(|(_, value)| value.split(','))
            .any(|value| value.trim().eq_ignore_ascii_case("*"))
    }

    /// The TTL this response may be stored for, or `None` when it must
    /// not be stored at all. A shared cache honours `s-maxage` over
    /// `max-age`; either one caps the configured TTL, and `0` means do
    /// not store.
    pub fn effective_ttl(&self, default_ttl: Duration) -> Option<Duration> {
        if self.is_no_store() || self.is_private() {
            return None;
        }
        let seconds = self
            .directive_value("s-maxage")
            .or_else(|| self.directive_value("max-age"))
            .and_then(|raw| raw.parse::<u64>().ok());
        match seconds {
            Some(0) => None,
            Some(seconds) => Some(default_ttl.min(Duration::from_secs(seconds))),
            None => Some(default_ttl),
        }
    }

    /// The `Vary` names of a response and the values the request carried
    /// for them, for storage alongside the entry. Names that are not
    /// valid header names are dropped. `Vary: *` yields no names: such
    /// a response is never stored (see [`Self::is_vary_star`]).
    pub fn capture_vary(
        request_headers: &http::HeaderMap,
        headers: &[(String, String)],
    ) -> (Vec<String>, Vec<(String, String)>) {
        let mut names: Vec<String> = headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("vary"))
            .flat_map(|(_, value)| value.split(','))
            .map(|name| name.trim().to_ascii_lowercase())
            .filter(|name| {
                !name.is_empty()
                    && name != "*"
                    && http::header::HeaderName::from_bytes(name.as_bytes()).is_ok()
            })
            .collect();
        names.sort();
        names.dedup();
        let values = names
            .iter()
            .map(|name| {
                let value = http::header::HeaderName::from_bytes(name.as_bytes())
                    .ok()
                    .and_then(|header_name| request_headers.get(header_name))
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                (name.clone(), value)
            })
            .collect();
        (names, values)
    }

    /// `true` when the request carries the same values for every varied
    /// header as the request that stored this entry. A mismatch means
    /// the stored variant is not this request's variant.
    pub fn vary_matches(&self, request_headers: &http::HeaderMap) -> bool {
        if self.vary.len() != self.vary_values.len() {
            return false;
        }
        self.vary
            .iter()
            .zip(self.vary_values.iter())
            .all(|(name, (_, expected))| {
                http::header::HeaderName::from_bytes(name.as_bytes())
                    .ok()
                    .and_then(|header_name| request_headers.get(header_name))
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or("")
                    == expected.as_str()
            })
    }
}

/// Unix seconds now, `0` when the clock is before the epoch.
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Split a URL into the part before `?` (fragment removed) and the
/// query string, or `""` when there is none.
fn split_path_and_query(url: &str) -> (&str, &str) {
    let without_fragment = url.split('#').next().unwrap_or(url);
    match without_fragment.split_once('?') {
        Some((path, query)) => (path, query),
        None => (without_fragment, ""),
    }
}

/// The SHA-256 hex of the canonical query string: ignored parameters
/// removed, the rest sorted, so `?b=2&a=1` and `?a=1&b=2` are one
/// entry. `None` when nothing is left to key on. Secrets in the query
/// never appear in the key, only their hash does.
fn canonical_query_hash(query: &str, ignored: &[String]) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    let mut pairs: Vec<(&str, &str)> = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((name, value)) => (name, value),
            None => (pair, ""),
        })
        .filter(|(name, _)| {
            !ignored
                .iter()
                .any(|ignored| ignored.eq_ignore_ascii_case(name))
        })
        .collect();
    if pairs.is_empty() {
        return None;
    }
    pairs.sort();
    let joined = pairs
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("&");
    let mut hasher = Sha256::new();
    hasher.update(joined.as_bytes());
    Some(format!("{:x}", hasher.finalize()))
}

/// Full-page response cache, backed by the application's cache store.
///
/// The middleware uses this; handlers and commands can use it directly to
/// warm, forget, or flush entries.
#[derive(Clone, Debug)]
pub struct ResponseCache {
    enabled: Arc<AtomicBool>,
    ttl_secs: u64,
    prefix: String,
    add_cache_header: bool,
    debug_headers: bool,
    max_body_bytes: usize,
    store: Option<String>,
    bypass_header_name: Option<String>,
    bypass_header_value: Option<String>,
    excluded_request_headers: Vec<String>,
    ignored_query_parameters: Vec<String>,
    minimum_requests: u64,
    replacers: Vec<Arc<dyn Replacer>>,
}

impl ResponseCache {
    /// Build from the package config section.
    pub fn new(config: &ResponseCacheConfig) -> Self {
        Self {
            enabled: Arc::new(AtomicBool::new(config.enabled)),
            ttl_secs: config.ttl_secs.max(1),
            prefix: config.prefix.clone(),
            add_cache_header: config.add_cache_header,
            debug_headers: config.debug_headers,
            max_body_bytes: config.max_body_bytes.max(1),
            store: config.store.clone(),
            bypass_header_name: config.bypass_header_name.clone(),
            bypass_header_value: config.bypass_header_value.clone(),
            excluded_request_headers: config.excluded_request_headers.clone(),
            ignored_query_parameters: config.ignored_query_parameters.clone(),
            minimum_requests: config.minimum_requests,
            replacers: vec![],
        }
    }

    /// Add a replacer, applied to responses at store time and again
    /// when they are served. See `src/replacer.rs`.
    pub fn with_replacer(mut self, replacer: impl Replacer + 'static) -> Self {
        self.replacers.push(Arc::new(replacer));
        self
    }

    /// Whether caching is switched on.
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    /// Switch caching on at runtime.
    pub fn enable(&self) {
        self.enabled.store(true, Ordering::SeqCst);
    }

    /// Switch caching off at runtime. In-flight lookups finish, but no
    /// new response is served from or stored into the cache.
    pub fn disable(&self) {
        self.enabled.store(false, Ordering::SeqCst);
    }

    /// The TTL applied to new entries, before a response's own
    /// `s-maxage` / `max-age` caps it.
    pub fn ttl(&self) -> Duration {
        Duration::from_secs(self.ttl_secs)
    }

    /// Whether responses get an `X-Cache: HIT|MISS` header.
    pub fn adds_cache_header(&self) -> bool {
        self.add_cache_header
    }

    /// Whether cached responses get debug headers (`X-Cache-Time`,
    /// `X-Cache-Age`, `X-Cache-Key`).
    pub fn debug_headers(&self) -> bool {
        self.debug_headers
    }

    /// Maximum body size the middleware will buffer for caching.
    pub fn max_body_bytes(&self) -> usize {
        self.max_body_bytes
    }

    /// The key prefix.
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The named cache store, or `None` for the default store.
    pub fn store_name(&self) -> Option<&str> {
        self.store.as_deref()
    }

    /// How many cacheable requests must arrive before the first store.
    pub fn minimum_requests(&self) -> u64 {
        self.minimum_requests
    }

    /// The repository every operation uses: the configured named store,
    /// or the application's default store.
    fn repository(&self) -> laravel::Result<laravel::cache::Repository> {
        match &self.store {
            Some(name) => cache::store(name),
            None => cache::manager().default_store(),
        }
    }

    /// The cache key for a method + URL pair (same format as [`Self::key_for`]).
    ///
    /// The key is method + URL path, plus the SHA-256 hex of the
    /// canonical query string when one remains after ignored tracking
    /// parameters are removed. Secrets in query strings (password-reset
    /// links, signed URLs) never persist in the cache table via the
    /// cache key, and two URLs that differ only in their query string
    /// are different entries.
    pub fn key_for_url(&self, method: &str, url: &str) -> String {
        let (path, query) = split_path_and_query(url);
        match canonical_query_hash(query, &self.ignored_query_parameters) {
            Some(hash) => format!("{}:{}:{}:{}", self.prefix, method, path, hash),
            None => format!("{}:{}:{}", self.prefix, method, path),
        }
    }

    /// The cache key for a request: method + full URL under the prefix,
    /// with the query string hashed as in [`Self::key_for_url`].
    /// Note this uses the full URL, query string included: `url()`
    /// without the query would collapse every page of a list into one
    /// entry.
    pub fn key_for(&self, request: &Request) -> String {
        self.key_for_url(request.method().as_str(), &request.full_url())
    }

    /// Only GET and HEAD requests are cacheable.
    pub fn is_cacheable_method(request: &Request) -> bool {
        request.method() == http::Method::GET || request.method() == http::Method::HEAD
    }

    /// Whether a request may be served from, or stored into, the shared
    /// cache. Requests carrying credentials — an `Authorization` header
    /// or any `Cookie` header — must bypass the cache entirely: the
    /// cache key has no user in it, so a response cached for a
    /// signed-in user would otherwise be served to a guest (and a
    /// guest's response to a signed-in user). Empty header values count
    /// as absent.
    pub fn is_cacheable_request(authorization: Option<&str>, cookie: Option<&str>) -> bool {
        let blank = |value: Option<&str>| value.is_none_or(|v| v.trim().is_empty());
        blank(authorization) && blank(cookie)
    }

    /// Whether a request bypasses the cache for a reason beyond
    /// credentials: the configured bypass header matches, an excluded
    /// request header is present, the request is AJAX, or it asks for
    /// revalidation (`Cache-Control: no-cache` / `Pragma: no-cache`).
    pub fn is_bypassed(&self, request: &Request) -> bool {
        if let (Some(name), Some(value)) = (&self.bypass_header_name, &self.bypass_header_value) {
            let active = !name.trim().is_empty() && !value.trim().is_empty();
            let matches = http::header::HeaderName::from_bytes(name.as_bytes())
                .is_ok_and(|header_name| request.header(header_name) == Some(value.as_str()));
            if active && matches {
                return true;
            }
        }
        if self.excluded_request_headers.iter().any(|name| {
            http::header::HeaderName::from_bytes(name.as_bytes())
                .is_ok_and(|header_name| request.header(header_name).is_some())
        }) {
            return true;
        }
        if request.ajax() {
            return true;
        }
        let control = request.header("cache-control").unwrap_or("");
        if control.split(',').any(|directive| {
            let directive = directive.trim();
            directive.eq_ignore_ascii_case("no-cache") || directive.eq_ignore_ascii_case("no-store")
        }) {
            return true;
        }
        request.header("pragma").is_some_and(|pragma| {
            pragma
                .split(',')
                .any(|directive| directive.trim().eq_ignore_ascii_case("no-cache"))
        })
    }

    /// Only plain 200 responses are cached.
    pub fn is_cacheable_status(status: u16) -> bool {
        status == 200
    }

    /// Apply the registered replacers to a response before it is
    /// stored. Runs on the caller's copy; the stored entry keeps the
    /// placeholder until it is served.
    pub(crate) fn apply_prepare(&self, response: &mut CachedResponse) {
        for replacer in &self.replacers {
            replacer.prepare(response);
        }
    }

    /// Apply the registered replacers to a stored response copy before
    /// it is served. The stored entry is never mutated.
    pub(crate) fn apply_replace(&self, response: &mut CachedResponse) {
        for replacer in &self.replacers {
            replacer.replace(response);
        }
    }

    /// Look a cached response up. Private, no-store, and `Vary: *`
    /// entries are never returned, even when they were stored before
    /// those checks existed.
    pub async fn get(&self, key: &str) -> laravel::Result<Option<CachedResponse>> {
        let found: Option<CachedResponse> = self.repository()?.get(key).await?;
        Ok(found.filter(|response| {
            !response.is_no_store() && !response.is_private() && !response.is_vary_star()
        }))
    }

    /// `true` when a usable cached response exists under `key`.
    pub async fn has(&self, key: &str) -> laravel::Result<bool> {
        Ok(self.get(key).await?.is_some())
    }

    /// Store a response under `key` for its effective TTL. Private,
    /// no-store, and oversized responses are refused silently: a cache
    /// must never hold a response it may not share. A disabled cache
    /// stores nothing.
    pub async fn put(&self, key: &str, response: &CachedResponse) -> laravel::Result<()> {
        self.put_with_ttl(key, response, self.ttl()).await
    }

    /// Store a response under `key`, capping its effective TTL at
    /// `default_ttl` instead of the configured TTL. The per-route
    /// lifetime middleware uses this.
    pub async fn put_with_ttl(
        &self,
        key: &str,
        response: &CachedResponse,
        default_ttl: Duration,
    ) -> laravel::Result<()> {
        if !self.is_enabled() {
            return Ok(());
        }
        if response.body.len() > self.max_body_bytes {
            return Ok(());
        }
        let Some(ttl) = response.effective_ttl(default_ttl) else {
            return Ok(());
        };
        self.repository()?
            .put(key, response, ExactDuration::from(ttl))
            .await
    }

    /// Count this miss towards the minimum-requests gate. Returns `true`
    /// when the response may be stored now. With a minimum of 1 (the
    /// default) every miss may store, and no counter is written.
    pub async fn admit(&self, key: &str) -> laravel::Result<bool> {
        if self.minimum_requests <= 1 {
            return Ok(true);
        }
        // The counter key is a hash of the response key, so it can never
        // collide with a response entry however the URL is shaped.
        let mut hasher = Sha256::new();
        hasher.update(key.as_bytes());
        let counter_key = format!("{}:requests:{:x}", self.prefix, hasher.finalize());
        let count = self
            .repository()?
            .increment_or_add(&counter_key, 1, ExactDuration::from(self.ttl()))
            .await?;
        Ok(count as u64 >= self.minimum_requests)
    }

    /// Forget one entry. Returns `true` when something was removed.
    pub async fn forget(&self, key: &str) -> laravel::Result<bool> {
        self.repository()?.forget(key).await
    }

    /// Forget the entry for a request's URL.
    pub async fn forget_request(&self, request: &Request) -> laravel::Result<bool> {
        let key = self.key_for(request);
        self.forget(&key).await
    }

    /// Clear every cached response. This flushes the configured store
    /// when one is set; without a configured store it flushes the whole
    /// default cache store, including entries other packages wrote.
    /// Point `RESPONSE_CACHE_DRIVER` at a dedicated store to scope the
    /// clear to response entries only.
    pub async fn flush(&self) -> laravel::Result<()> {
        dispatch_best_effort(ClearingResponseCache).await;
        match self.clear_store().await {
            Ok(()) => {
                dispatch_best_effort(ClearedResponseCache).await;
                Ok(())
            }
            Err(error) => {
                dispatch_best_effort(ClearingResponseCacheFailed {
                    error: error.to_string(),
                })
                .await;
                Err(error)
            }
        }
    }

    /// Flush the configured store (or the default store).
    async fn clear_store(&self) -> laravel::Result<()> {
        self.repository()?.flush().await
    }

    /// Clear every cached response (upstream's name for [`Self::flush`]).
    pub async fn clear(&self) -> laravel::Result<()> {
        self.flush().await
    }
}

/// Dispatch a hit event for a served entry, and a miss event for a
/// cacheable request that ran its handler. Failures are swallowed by
/// [`dispatch_best_effort`]; cache observability never fails a request.
pub(crate) async fn dispatch_hit(key: &str, url: &str, age_secs: u64) {
    dispatch_best_effort(ResponseCacheHit {
        key: key.to_string(),
        url: url.to_string(),
        age_secs,
    })
    .await;
}

/// See [`dispatch_hit`].
pub(crate) async fn dispatch_missed(key: &str, url: &str) {
    dispatch_best_effort(CacheMissed {
        key: key.to_string(),
        url: url.to_string(),
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache() -> ResponseCache {
        ResponseCache::new(&ResponseCacheConfig {
            enabled: true,
            ttl_secs: 60,
            prefix: "test-cache".to_string(),
            add_cache_header: true,
            max_body_bytes: 16_777_216,
            store: None,
            debug_headers: false,
            bypass_header_name: None,
            bypass_header_value: None,
            excluded_request_headers: vec![],
            ignored_query_parameters: vec![
                "utm_source".to_string(),
                "utm_medium".to_string(),
                "utm_campaign".to_string(),
                "utm_term".to_string(),
                "utm_content".to_string(),
                "gclid".to_string(),
                "fbclid".to_string(),
            ],
            minimum_requests: 1,
        })
    }

    fn make_response(headers: Vec<(&str, &str)>) -> CachedResponse {
        CachedResponse {
            status: 200,
            headers: headers
                .into_iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            body: vec![],
            cached_at: 0,
            vary: vec![],
            vary_values: vec![],
        }
    }

    #[test]
    fn no_store_responses_are_detected() {
        let response = make_response(vec![("cache-control", "no-store, max-age=0")]);
        assert!(response.is_no_store());
        let mixed_case = make_response(vec![("Cache-Control", "No-Store")]);
        assert!(mixed_case.is_no_store());
        let plain = make_response(vec![]);
        assert!(!plain.is_no_store());
    }

    #[test]
    fn cacheable_status_is_200_only() {
        assert!(ResponseCache::is_cacheable_status(200));
        assert!(!ResponseCache::is_cacheable_status(201));
        assert!(!ResponseCache::is_cacheable_status(404));
        assert!(!ResponseCache::is_cacheable_status(500));
    }

    #[test]
    fn ttl_and_flags_come_from_config() {
        let cache = cache();
        assert!(cache.is_enabled());
        assert_eq!(cache.ttl(), Duration::from_secs(60));
        assert!(cache.adds_cache_header());
    }

    #[test]
    fn cache_key_hashes_the_query_string() {
        // Secrets in query strings (password-reset links, signed URLs)
        // must never persist in the cache table via the cache key, and
        // two URLs that differ in their query string are different
        // entries: page 2 must not be served page 1.
        let cache = cache();
        let secret =
            cache.key_for_url("GET", "http://127.0.0.1:8000/blog?leak=CANARY_SECRET_TOKEN");
        let other = cache.key_for_url("GET", "http://127.0.0.1:8000/blog?page=2");
        let plain = cache.key_for_url("GET", "http://127.0.0.1:8000/blog");
        assert_ne!(secret, other);
        assert_ne!(secret, plain);
        assert_ne!(other, plain);
        assert!(!secret.contains("CANARY_SECRET_TOKEN"));
        assert!(!secret.contains('?'));
        // Same query in a different order is the same entry.
        assert_eq!(
            cache.key_for_url("GET", "http://127.0.0.1:8000/blog?a=1&b=2"),
            cache.key_for_url("GET", "http://127.0.0.1:8000/blog?b=2&a=1")
        );
    }

    #[test]
    fn cache_key_strips_ignored_tracking_parameters() {
        let cache = cache();
        let tracked = cache.key_for_url(
            "GET",
            "http://127.0.0.1:8000/blog?utm_source=newsletter&page=2",
        );
        let clean = cache.key_for_url("GET", "http://127.0.0.1:8000/blog?page=2");
        let bare = cache.key_for_url("GET", "http://127.0.0.1:8000/blog");
        assert_eq!(tracked, clean);
        assert_ne!(tracked, bare);
        // Only tracking parameters: same entry as the bare URL.
        assert_eq!(
            cache.key_for_url("GET", "http://127.0.0.1:8000/blog?utm_source=x&fbclid=y"),
            bare
        );
    }

    #[test]
    fn authenticated_requests_are_never_cacheable() {
        // SECURITY: the cache key is method+URL only, so an authed
        // response cached under a URL would be served to guests. Any
        // request carrying credentials must bypass the cache.
        assert!(ResponseCache::is_cacheable_request(None, None));
        assert!(ResponseCache::is_cacheable_request(Some(""), Some("")));
        assert!(!ResponseCache::is_cacheable_request(
            Some("Bearer secret-token"),
            None
        ));
        assert!(!ResponseCache::is_cacheable_request(
            None,
            Some("session=abc123")
        ));
        assert!(!ResponseCache::is_cacheable_request(
            Some("Basic dXNlcjpwYXNz"),
            Some("session=abc123")
        ));
    }

    #[test]
    fn private_or_cookie_setting_responses_are_never_stored_or_served() {
        // SECURITY: a response that sets a cookie or is marked private
        // belongs to one user; storing it would leak it to the next
        // visitor of the same URL.
        let with_cookie = make_response(vec![("set-cookie", "session=abc; Path=/")]);
        assert!(with_cookie.is_private());
        let private = make_response(vec![("cache-control", "private, max-age=0")]);
        assert!(private.is_private());
        let public = make_response(vec![("cache-control", "public, max-age=60")]);
        assert!(!public.is_private());
        assert!(!public.is_no_store());
    }

    #[test]
    fn cache_control_max_age_caps_the_ttl() {
        let cache = cache();
        let capped = make_response(vec![("cache-control", "public, max-age=30")]);
        assert_eq!(
            capped.effective_ttl(cache.ttl()),
            Some(Duration::from_secs(30))
        );
        let longer = make_response(vec![("cache-control", "public, max-age=3600")]);
        assert_eq!(
            longer.effective_ttl(cache.ttl()),
            Some(Duration::from_secs(60))
        );
        let shared = make_response(vec![("cache-control", "max-age=3600, s-maxage=10")]);
        assert_eq!(
            shared.effective_ttl(cache.ttl()),
            Some(Duration::from_secs(10))
        );
        let zero = make_response(vec![("cache-control", "max-age=0")]);
        assert_eq!(zero.effective_ttl(cache.ttl()), None);
        let no_store = make_response(vec![("cache-control", "no-store")]);
        assert_eq!(no_store.effective_ttl(cache.ttl()), None);
        let plain = make_response(vec![]);
        assert_eq!(
            plain.effective_ttl(cache.ttl()),
            Some(Duration::from_secs(60))
        );
    }

    #[test]
    fn vary_star_is_never_servable() {
        let star = make_response(vec![("vary", "*")]);
        assert!(star.is_vary_star());
        let lang = make_response(vec![("vary", "Accept-Language")]);
        assert!(!lang.is_vary_star());
    }

    #[test]
    fn enable_and_disable_flip_the_switch() {
        let cache = cache();
        assert!(cache.is_enabled());
        cache.disable();
        assert!(!cache.is_enabled());
        cache.enable();
        assert!(cache.is_enabled());
    }
}
