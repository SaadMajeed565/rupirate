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
