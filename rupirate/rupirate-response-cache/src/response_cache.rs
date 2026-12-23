use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::Mutex;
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
    /// SHA-256 hashes of the request header values seen at store time,
    /// one per [`Self::vary`] name. Values are hashed, never stored in
    /// plain text: a `Vary: X-Api-Key` response must not persist the
    /// key in the cache. Entries stored before 0.3.0 hold plain values
    /// and simply miss once.
    #[serde(default)]
    pub vary_values: Vec<(String, String)>,
    /// Unix seconds after which this entry must not be served, even if
    /// the store kept it past its TTL. `0` for older entries.
    #[serde(default)]
    pub expires_at: u64,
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
            expires_at: 0,
        }
    }

    /// Seconds since this entry was stored.
    pub fn age_secs(&self) -> u64 {
        unix_now().saturating_sub(self.cached_at)
    }

    /// First value of a header, case-insensitive.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Whether this response may be stored and served from the shared
    /// cache at all.
    pub fn is_cacheable(&self) -> bool {
        self.status == 200 && !self.is_no_store() && !self.is_private() && !self.is_vary_star()
    }

    /// Whether the entry is past its expiry stamp.
    pub fn is_expired(&self) -> bool {
        self.expires_at > 0 && unix_now() >= self.expires_at
    }

    /// Remove hop-by-hop and framing headers that must never be
    /// replayed from a cache: `Connection` and the headers it names,
    /// `Transfer-Encoding`, `Content-Length` (a replacer may change
    /// the body length), `Keep-Alive`, `Proxy-*`, `TE`, `Trailer`,
    /// `Upgrade`, and `Set-Cookie`.
    pub fn strip_hop_by_hop(&mut self) {
        let connection_named: Vec<String> = self
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("connection"))
            .flat_map(|(_, value)| value.split(','))
            .map(|name| name.trim().to_ascii_lowercase())
            .collect();
        self.headers.retain(|(name, _)| {
            let lower = name.to_ascii_lowercase();
            !matches!(
                lower.as_str(),
                "connection"
                    | "transfer-encoding"
                    | "content-length"
                    | "keep-alive"
                    | "proxy-connection"
                    | "proxy-authenticate"
                    | "proxy-authorization"
                    | "te"
                    | "trailer"
                    | "upgrade"
                    | "set-cookie"
            ) && !connection_named.contains(&lower)
        });
    }

    /// The response's `Cache-Control` directives, lowercased and split,
    /// with whitespace around `=` removed (`max-age = 60` is legal and
    /// must not fall back to the default TTL).
    fn directives(&self) -> Vec<String> {
        self.headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("cache-control"))
            .flat_map(|(_, value)| value.split(','))
            .map(|directive| {
                let directive = directive.trim().to_ascii_lowercase();
                match directive.split_once('=') {
                    Some((name, value)) => {
                        format!("{}={}", name.trim(), value.trim())
                    }
                    None => directive,
                }
            })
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
        // `no-cache="Set-Cookie"` still names the directive.
        self.directives().iter().any(|directive| {
            let name = directive.split('=').next().unwrap_or(directive);
            name == "no-store" || name == "no-cache"
        })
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
                .any(|directive| directive.split('=').next().unwrap_or(directive) == "private")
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
        // An invalid delta-seconds (`max-age=-1`, `max-age=soon`) must
        // not fall back to the week-long default: refuse to store.
        let raw = self
            .directive_value("s-maxage")
            .or_else(|| self.directive_value("max-age"));
        let ttl = match raw {
            None => Some(default_ttl),
            Some(raw) => match raw.parse::<u64>() {
                Ok(0) | Err(_) => None,
                Ok(seconds) => Some(default_ttl.min(Duration::from_secs(seconds))),
            },
        }?;
        // `Expires` in the past (with no max-age to override it) means
        // already stale: never store it for the week-long default.
        // A future Expires caps the TTL the same way.
        if raw_is_absent(self) {
            if let Some(expires) = self.header("expires").and_then(parse_http_date) {
                let remaining = expires.saturating_sub(unix_now());
                if remaining == 0 {
                    return None;
                }
                return Some(ttl.min(Duration::from_secs(remaining)));
            }
            if self.header("expires").is_some() {
                // An unparseable Expires is treated as already expired
                // by HTTP caches.
                return None;
            }
        }
        Some(ttl)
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
            .map(|name| (name.clone(), hash_header_values(request_headers, name)))
            .collect();
        (names, values)
    }

    /// `true` when the request carries the same values for every varied
    /// header as the request that stored this entry. A mismatch means
    /// the stored variant is not this request's variant.
    /// The `Vary` names the stored headers declare, normalized
    /// the way [`Self::capture_vary`] normalizes them.
    pub fn declared_vary_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .headers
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
        names
    }

    pub fn vary_matches(&self, request_headers: &http::HeaderMap) -> bool {
        // An entry whose headers declare `Vary` but whose captured
        // vary set does not cover it (stored directly, bypassing
        // the middleware's capture) matches nobody: serving it
        // would hand one variant to every request.
        if self.declared_vary_names() != self.vary {
            return false;
        }
        if self.vary.len() != self.vary_values.len() {
            return false;
        }
        self.vary
            .iter()
            .zip(self.vary_values.iter())
            .all(|(name, (stored_name, expected))| {
                stored_name == name && hash_header_values(request_headers, name) == *expected
            })
    }
}

fn raw_is_absent(response: &CachedResponse) -> bool {
    response.directive_value("s-maxage").is_none() && response.directive_value("max-age").is_none()
}

/// Parse an HTTP date (IMF-fixdate, the format servers must send;
/// RFC 850 and asctime forms are accepted too) to Unix seconds.
fn parse_http_date(value: &str) -> Option<u64> {
    let value = value.trim();
    // IMF-fixdate: Sun, 06 Nov 1994 08:49:37 GMT
    // RFC 850:     Sunday, 06-Nov-94 08:49:37 GMT
    // asctime:     Sun Nov  6 08:49:37 1994
    let months = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let lower = value.to_ascii_lowercase();
    let month = months
        .iter()
        .position(|name| lower.contains(name))
        .map(|at| at as i64 + 1)?;
    let numbers: Vec<i64> = lower
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect();
    // Numbers in order: day, year (or 2-digit year), hh, mm, ss for
    // the first two forms; day, hh, mm, ss, year for asctime.
    let (day, mut year, hour, minute, second) = if lower.contains(',') {
        if numbers.len() < 5 {
            return None;
        }
        (numbers[0], numbers[1], numbers[2], numbers[3], numbers[4])
    } else {
        if numbers.len() < 5 {
            return None;
        }
        (numbers[0], numbers[4], numbers[1], numbers[2], numbers[3])
    };
    if year < 100 {
        year += if year < 70 { 2000 } else { 1900 };
    }
    if !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    // Days from civil (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    u64::try_from(seconds).ok()
}

/// Unix seconds now, `0` when the clock is before the epoch.
fn unix_now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Hash of all values of a request header, length-prefixed, so a
/// multi-value header varies on the whole set and `["a, b"]` cannot
/// collide with `["a", "b"]`.
fn hash_header_values(headers: &http::HeaderMap, name: &str) -> String {
    let mut hasher = Sha256::new();
    if let Ok(header_name) = http::header::HeaderName::from_bytes(name.as_bytes()) {
        for value in headers.get_all(header_name).iter() {
            hasher.update(value.as_bytes().len().to_le_bytes());
            hasher.update(value.as_bytes());
        }
    }
    format!("{:x}", hasher.finalize())
}

fn hash_value(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    format!("{:x}", hasher.finalize())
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
fn percent_decode(value: &str) -> Vec<u8> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

fn canonical_query_hash(query: &str, ignored: &[String]) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    // Names and values are percent-decoded before comparison, so
    // `utm%5Fsource=x` is still a tracking parameter and `a=%31` keys
    // with `a=1`. Pairs are length-prefixed in the hash input so
    // `a=b=c` cannot collide with `a=b&c=`.
    // Decoded bytes, not lossy text: `?a=%ff` and `?a=%fe` are
    // different requests and must not share an entry, and a bare
    // `?a` differs from `?a=`.
    let mut pairs: Vec<(Vec<u8>, Option<Vec<u8>>)> = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((name, value)) => (percent_decode(name), Some(percent_decode(value))),
            None => (percent_decode(pair), None),
        })
        .filter(|(name, _)| {
            !ignored
                .iter()
                .any(|ignored| ignored.as_bytes().eq_ignore_ascii_case(name))
        })
        .collect();
    if pairs.is_empty() {
        return None;
    }
    pairs.sort();
    let mut hasher = Sha256::new();
    for (name, value) in &pairs {
        hasher.update(name.len().to_le_bytes());
        hasher.update(name);
        match value {
            Some(value) => {
                hasher.update([1_u8]);
                hasher.update(value.len().to_le_bytes());
                hasher.update(value);
            }
            None => hasher.update([0_u8]),
        }
    }
    Some(format!("{:x}", hasher.finalize()))
}

/// Normalize the URL part of a cache key: lowercase scheme and host,
/// drop default ports, resolve dot segments, and decode percent
/// escapes of unreserved characters, so spelling variants of one page
/// share one entry (and one `forget`).
fn normalize_key_url(url: &str) -> String {
    let (before_query, _) = split_path_and_query(url);
    let (origin, path) = match before_query.split_once("://") {
        Some((scheme, rest)) => {
            let (authority, path) = match rest.find('/') {
                Some(at) => (&rest[..at], &rest[at..]),
                None => (rest, "/"),
            };
            let authority = authority.rsplit('@').next().unwrap_or(authority);
            let scheme = scheme.to_ascii_lowercase();
            let mut host = authority.to_ascii_lowercase();
            // Drop a default port in any spelling (`:443`, `:0443`)
            // and a trailing root dot on the host name.
            if let Some((name, port)) = host.rsplit_once(':') {
                if let Ok(port) = port.parse::<u16>() {
                    if (scheme == "http" && port == 80) || (scheme == "https" && port == 443) {
                        host = name.to_string();
                    }
                }
            }
            if !host.starts_with('[') {
                host = host.trim_end_matches('.').to_string();
            }
            (format!("{scheme}://{host}"), path)
        }
        None => (String::new(), before_query),
    };
    // Backslash separators resolve like slashes in browsers and many
    // servers; key them the same way.
    let path = &path.replace('\\', "/");
    let mut segments: Vec<String> = Vec::new();
    for segment in path.split('/') {
        let decoded = percent_decode(segment);
        match decoded.as_slice() {
            b"" | b"." => {}
            b".." => {
                segments.pop();
            }
            _ => segments.push(decode_unreserved(segment)),
        }
    }
    let mut normalized = format!("{origin}/{}", segments.join("/"));
    if path.ends_with('/') && !normalized.ends_with('/') {
        normalized.push('/');
    }
    normalized
}

/// Decode percent escapes that spell unreserved characters
/// (`%7E` to `~`, `%41` to `A`); leave the rest as written.
fn decode_unreserved(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = String::with_capacity(segment.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) =
                u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16)
            {
                if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                    out.push(byte as char);
                    i += 3;
                    continue;
                }
            }
        }
        // Copy the whole UTF-8 scalar, not one byte of it.
        let rest = &segment[i..];
        let ch = rest.chars().next().unwrap_or('\u{fffd}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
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
    /// In-process invalidation stamps, so a slow miss that started
    /// before a `forget`/`flush` cannot store its stale response over
    /// the invalidation. Cross-process races remain possible and are
    /// documented.
    invalidated: Arc<Mutex<HashMap<String, u64>>>,
    flushed_at: Arc<AtomicU64>,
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
            invalidated: Arc::new(Mutex::new(HashMap::new())),
            flushed_at: Arc::new(AtomicU64::new(0)),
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
        let (_, query) = split_path_and_query(url);
        let path = normalize_key_url(url);
        let method = method.to_ascii_uppercase();
        // Very long URLs would make keys some stores reject
        // (memcached caps keys at 250 bytes): hash the path part.
        let path = if path.len() > 160 {
            format!("sha256:{}", hash_value(&path))
        } else {
            path
        };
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
            let matches =
                http::header::HeaderName::from_bytes(name.as_bytes()).is_ok_and(|header_name| {
                    request
                        .header(header_name)
                        .is_some_and(|sent| constant_time_eq(sent.as_bytes(), value.as_bytes()))
                });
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
        if credential_header_present(request.headers()) {
            return true;
        }
        // A range request wants a slice, not the whole cached page.
        if request.header("range").is_some() {
            return true;
        }
        let control = request.header("cache-control").unwrap_or("");
        if control.split(',').any(|directive| {
            let directive = directive.trim();
            directive.eq_ignore_ascii_case("no-cache")
                || directive.eq_ignore_ascii_case("no-store")
                || directive.replace(' ', "").eq_ignore_ascii_case("max-age=0")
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
            response.is_cacheable()
                && !response.is_expired()
                && response.body.len() <= self.max_body_bytes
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
        if response.body.len() > self.max_body_bytes || !response.is_cacheable() {
            return Ok(());
        }
        // Direct stores get the middleware's guards too: a `Vary`
        // the captured set does not cover, or a content-encoded
        // body that does not vary by `Accept-Encoding`, would be
        // served to requests it was never produced for.
        // (`is_cacheable` already refuses set-cookie/private.)
        if response.declared_vary_names() != response.vary
            || response.vary.len() != response.vary_values.len()
        {
            return Ok(());
        }
        let encoded_without_vary = response
            .header("content-encoding")
            .is_some_and(|value| !value.trim().eq_ignore_ascii_case("identity"))
            && !response
                .declared_vary_names()
                .iter()
                .any(|name| name == "accept-encoding");
        if encoded_without_vary {
            return Ok(());
        }
        // Refuse a response produced before the last invalidation of
        // this key (or of the whole cache): it is the stale write in
        // a forget-during-miss race.
        // Invalidation stamps are milliseconds; `cached_at` is
        // seconds (the middleware stamps it at miss start), so a
        // forget inside the same second still refuses the stale
        // write, at the cost of also refusing a same-second fresh
        // store once.
        let invalidated_at = self
            .invalidated
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .copied()
            .unwrap_or(0)
            .max(self.flushed_at.load(Ordering::SeqCst));
        if invalidated_at > 0
            && response.cached_at > 0
            && response.cached_at.saturating_mul(1000) < invalidated_at
        {
            return Ok(());
        }
        let Some(ttl) = response.effective_ttl(default_ttl) else {
            return Ok(());
        };
        let mut stored = response.clone();
        if stored.cached_at == 0 || stored.cached_at > unix_now() {
            // A future stamp would dodge the invalidation check and
            // report a negative age forever.
            stored.cached_at = unix_now();
        }
        stored.strip_hop_by_hop();
        if stored.expires_at == 0 {
            stored.expires_at = stored.cached_at.saturating_add(ttl.as_secs());
        }
        self.repository()?
            .put(key, &stored, ExactDuration::from(ttl))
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
        let counter_key = self.counter_key(key);
        let count = self
            .repository()?
            .increment_or_add(&counter_key, 1, ExactDuration::from(self.ttl()))
            .await?;
        Ok(count as u64 >= self.minimum_requests)
    }

    /// Forget one entry. Returns `true` when something was removed.
    pub async fn forget(&self, key: &str) -> laravel::Result<bool> {
        {
            let mut invalidated = self.invalidated.lock().unwrap_or_else(|e| e.into_inner());
            // Bound the stamp map: stamps only matter for in-flight
            // misses, so hour-old ones go, and a hard cap clears the
            // rest (the flush stamp below keeps the semantics).
            let now_ms = unix_now_millis();
            invalidated.retain(|_, stamp| now_ms.saturating_sub(*stamp) < 3_600_000);
            if invalidated.len() >= 10_000 {
                invalidated.clear();
                self.flushed_at.store(now_ms, Ordering::SeqCst);
            }
            invalidated.insert(key.to_string(), now_ms);
        }
        let removed = self.repository()?.forget(key).await?;
        // The minimum-requests counter goes too, so the next store
        // must earn its way in again.
        let _ = self.repository()?.forget(&self.counter_key(key)).await;
        Ok(removed)
    }

    /// Forget the GET and HEAD entries for a URL. Returns `true` when
    /// something was removed.
    pub async fn forget_url(&self, url: &str) -> laravel::Result<bool> {
        let mut forgotten = false;
        for method in ["GET", "HEAD"] {
            forgotten |= self.forget(&self.key_for_url(method, url)).await?;
        }
        Ok(forgotten)
    }

    fn counter_key(&self, key: &str) -> String {
        format!("{}:requests:{}", self.prefix, hash_value(key))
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
        self.flushed_at.store(unix_now_millis(), Ordering::SeqCst);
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

/// Whether the headers carry a credential-shaped header with a
/// presented value.
fn credential_header_present(headers: &http::HeaderMap) -> bool {
    // Credential-bearing headers beyond Authorization/Cookie: a
    // response to an API-key request is that caller's data.
    // Matched by name shape, not a fixed list, so proxy and
    // identity-aware-proxy headers (`proxy-authorization`,
    // `cf-access-jwt-assertion`, `x-session-id`, ...) bypass
    // too. A false bypass only costs a cache hit.
    for (name, value) in headers.iter() {
        let name = name.as_str();
        let credential_shaped = [
            "token",
            "secret",
            "session",
            "auth",
            "api-key",
            "apikey",
            "credential",
            "password",
            "jwt",
            "cookie",
            "x-key",
            "access-key",
            "x-signature",
            "x-hmac",
            "x-bearer",
            "x-user-id",
            "x-tenant-id",
            "x-forwarded-user",
            "x-remote-user",
            "x-client-id",
            "assertion",
            "sso",
            "on-behalf-of",
            "impersonate",
            "dpop",
        ]
        .iter()
        .any(|needle| name.contains(needle));
        // A non-UTF8 value is still a presented credential:
        // `to_str` failing must bypass, not fall through.
        let presented = match value.to_str() {
            Ok(value) => !value.trim().is_empty(),
            Err(_) => !value.as_bytes().is_empty(),
        };
        if credential_shaped && presented {
            return true;
        }
    }
    false
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Event URLs carry no query string: it may hold a signed-URL token,
/// and listeners log what they receive.
fn redact_url(url: &str) -> String {
    let before_query = split_path_and_query(url).0;
    match before_query.split_once("://") {
        Some((scheme, rest)) => {
            let authority = rest.split('/').next().unwrap_or(rest);
            let host = authority.rsplit('@').next().unwrap_or(authority);
            format!("{scheme}://{host}{}", &rest[authority.len()..])
        }
        None => before_query.to_string(),
    }
}

/// Dispatch a hit event for a served entry, and a miss event for a
/// cacheable request that ran its handler. Failures are swallowed by
/// [`dispatch_best_effort`]; cache observability never fails a request.
pub(crate) async fn dispatch_hit(key: &str, url: &str, age_secs: u64) {
    dispatch_best_effort(ResponseCacheHit {
        key: key.to_string(),
        url: redact_url(url),
        age_secs,
    })
    .await;
}

/// See [`dispatch_hit`].
pub(crate) async fn dispatch_missed(key: &str, url: &str) {
    dispatch_best_effort(CacheMissed {
        key: key.to_string(),
        url: redact_url(url),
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
            expires_at: 0,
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

    #[test]
    fn credential_header_shapes_bypass_including_non_utf8() {
        for name in [
            "x-key",
            "access-key",
            "x-signature",
            "x-hmac",
            "x-bearer",
            "x-user-id",
            "x-tenant-id",
            "x-forwarded-user",
            "x-remote-user",
            "x-client-id",
            "x-assertion",
            "x-sso-user",
            "on-behalf-of",
            "x-impersonate-user",
            "dpop",
        ] {
            let mut headers = http::HeaderMap::new();
            headers.insert(
                http::header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                http::header::HeaderValue::from_static("presented"),
            );
            assert!(credential_header_present(&headers), "{name}");
        }
        let mut headers = http::HeaderMap::new();
        headers.insert(
            "x-api-key",
            http::header::HeaderValue::from_bytes(&[0xff, 0xfe]).unwrap(),
        );
        assert!(credential_header_present(&headers));
        let mut headers = http::HeaderMap::new();
        headers.insert("x-api-key", http::header::HeaderValue::from_static("  "));
        assert!(!credential_header_present(&headers));
    }

    #[test]
    fn uncaptured_vary_matches_nobody() {
        let lang = make_response(vec![("vary", "Accept-Language")]);
        assert_eq!(lang.declared_vary_names(), vec!["accept-language"]);
        assert!(!lang.vary_matches(&http::HeaderMap::new()));
        let plain = make_response(vec![]);
        assert!(plain.vary_matches(&http::HeaderMap::new()));
    }
}
