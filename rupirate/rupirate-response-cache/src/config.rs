use laravel::config::Section;

/// Configuration for the response-cache package.
#[derive(Clone, Section)]
pub struct ResponseCacheConfig {
    /// Master switch: when false, the middleware passes everything through.
    #[env("RESPONSE_CACHE_ENABLED", default = true)]
    pub enabled: bool,
    /// How long a cached response lives, in seconds. Upstream's default
    /// is one week.
    #[env("RESPONSE_CACHE_LIFETIME", default = 604800)]
    pub ttl_secs: u64,
    /// Prefix for cache keys.
    #[env("RESPONSE_CACHE_PREFIX", default = "response-cache")]
    pub prefix: String,
    /// Add an `X-Cache: HIT|MISS` header to responses.
    #[env("RESPONSE_CACHE_HEADER", default = true)]
    pub add_cache_header: bool,
    /// Maximum response body size (bytes) the middleware will buffer and
    /// cache. Oversized responses pass through uncached instead of
    /// unbounded RAM use.
    #[env("RESPONSE_CACHE_MAX_BODY_BYTES", default = 16_777_216)]
    pub max_body_bytes: usize,
    /// Named cache store to use (upstream's `RESPONSE_CACHE_DRIVER`).
    /// `None` uses the application's default store. Point this at a
    /// dedicated store when `response-cache:clear` must not wipe the
    /// rest of the application's cache.
    #[env("RESPONSE_CACHE_DRIVER")]
    pub store: Option<String>,
    /// Add debug headers to cached responses: `X-Cache-Time` (when the
    /// entry was stored, unix seconds), `X-Cache-Age` (seconds since,
    /// hits only), `X-Cache-Key` (hits only).
    #[env("RESPONSE_CACHE_DEBUG_HEADERS", default = false)]
    pub debug_headers: bool,
    /// Bypass header name. Only active together with
    /// `bypass_header_value`: a request carrying that header with that
    /// value bypasses the cache entirely.
    #[env("CACHE_BYPASS_HEADER_NAME")]
    pub bypass_header_name: Option<String>,
    /// Bypass header value. Only active together with
    /// `bypass_header_name`.
    #[env("CACHE_BYPASS_HEADER_VALUE")]
    pub bypass_header_value: Option<String>,
    /// Request headers whose presence bypasses the cache (reads and
    /// writes). Upstream's defaults keep Livewire and Inertia requests
    /// out of the full-page cache.
    #[env("RESPONSE_CACHE_EXCLUDED_REQUEST_HEADERS", separator = ",", default = vec!["X-Livewire".to_owned(), "X-Livewire-Navigate".to_owned(), "X-Inertia".to_owned()])]
    pub excluded_request_headers: Vec<String>,
    /// Query parameters stripped from the cache key before it is built
    /// (tracking parameters). Upstream's defaults.
    #[env("RESPONSE_CACHE_IGNORED_QUERY_PARAMETERS", separator = ",", default = vec!["utm_source".to_owned(), "utm_medium".to_owned(), "utm_campaign".to_owned(), "utm_term".to_owned(), "utm_content".to_owned(), "gclid".to_owned(), "fbclid".to_owned()])]
    pub ignored_query_parameters: Vec<String>,
    /// How many cacheable requests must arrive before the first store.
    /// `1` stores on the first request, upstream's default.
    #[env("RESPONSE_CACHE_MINIMUM_REQUESTS", default = 1)]
    pub minimum_requests: u64,
}

impl ResponseCacheConfig {
    /// Check the configuration makes sense. The provider runs this
    /// at boot: a half-configured bypass header (name without
    /// value, or the reverse) is silently inactive otherwise, which
    /// reads as "the bypass does not work" in production.
    pub fn validate(&self) -> Result<(), String> {
        if self.prefix.trim().is_empty()
            || self
                .prefix
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
        {
            return Err("response cache prefix must be non-empty without whitespace".to_string());
        }
        if self.ttl_secs == 0 {
            return Err("response cache lifetime must be at least 1 second".to_string());
        }
        if self.max_body_bytes == 0 {
            return Err("response cache max body bytes must be at least 1".to_string());
        }
        if self.minimum_requests == 0 {
            return Err("response cache minimum requests must be at least 1".to_string());
        }
        if self
            .store
            .as_deref()
            .is_some_and(|name| name.trim().is_empty())
        {
            return Err("response cache store name must not be empty".to_string());
        }
        for name in &self.excluded_request_headers {
            if http::header::HeaderName::from_bytes(name.trim().as_bytes()).is_err() {
                return Err(format!(
                    "excluded request header {name:?} is not a valid header name"
                ));
            }
        }
        match (&self.bypass_header_name, &self.bypass_header_value) {
            (Some(name), Some(value)) => {
                if name.trim().is_empty() || value.trim().is_empty() {
                    return Err(
                        "cache bypass header name and value must both be non-empty".to_string()
                    );
                }
                if http::header::HeaderName::from_bytes(name.trim().as_bytes()).is_err() {
                    return Err("cache bypass header name is not a valid header name".to_string());
                }
                if value.chars().any(|c| c.is_control()) {
                    return Err("cache bypass header value must not contain controls".to_string());
                }
            }
            (None, None) => {}
            _ => {
                return Err(
                    "CACHE_BYPASS_HEADER_NAME and CACHE_BYPASS_HEADER_VALUE must be set together"
                        .to_string(),
                );
            }
        }
        Ok(())
    }
}
