use std::future::Future;
use std::time::Duration;

use axum::body::Body;
use bytes::Bytes;
use futures_util::{stream, StreamExt};
use laravel::container::Inject;
use laravel::http::{middleware, Middleware, Next, Request, Response};

use crate::response_cache::{dispatch_hit, dispatch_missed, CachedResponse, ResponseCache};

/// Marker inserted by [`do_not_cache_response`], on the request when it
/// runs before [`cache_response`], and on the response when it runs
/// inside it.
#[derive(Clone, Copy, Debug)]
pub struct DoNotCache;

/// Cache full GET/HEAD responses in the application cache.
///
/// The cache key is method + URL path + a hash of the query string
/// (tracking parameters removed), so this middleware must never cache a
/// request that carries credentials (`Authorization` or `Cookie`
/// headers), and must never store or serve a response that sets a cookie
/// or is marked `Cache-Control: private` — otherwise a signed-in user's
/// page would be served to the next guest asking for the same URL.
/// Prefer it on public, anonymous route groups; do not append it to a
/// whole `web` group that serves signed-in pages.
///
/// A cache failure never fails the request: a missed lookup runs the
/// handler, and a failed store is ignored.
#[middleware]
pub async fn cache_response(
    cache: Inject<ResponseCache>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    run(&cache, request, next, None).await
}

/// Cache responses with a per-route lifetime, upstream's
/// `CacheResponse::for(...)`: the given lifetime caps the configured
/// TTL for the routes this middleware is applied to, and a response's
/// own `s-maxage` / `max-age` can cap it further.
///
/// ```ignore
/// use std::time::Duration;
/// use rupirate_response_cache::CacheResponse;
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.web(|web| {
///         web.append(CacheResponse::for_lifetime(Duration::from_secs(600)));
///     });
/// })
/// ```
#[derive(Clone, Debug)]
pub struct CacheResponse {
    lifetime: Duration,
}

impl CacheResponse {
    /// Cache with this lifetime instead of the configured one.
    pub fn for_lifetime(lifetime: Duration) -> Self {
        Self { lifetime }
    }

    /// The lifetime this middleware stores entries for.
    pub fn lifetime(&self) -> Duration {
        self.lifetime
    }
}

impl Middleware for CacheResponse {
    fn handle(
        &self,
        request: Request,
        next: Next,
    ) -> impl Future<Output = laravel::Result<Response>> + Send {
        let lifetime = self.lifetime;
        async move {
            let cache = laravel::container::resolve::<ResponseCache>().await?;
            run(&cache, request, next, Some(lifetime)).await
        }
    }
}

/// Opt a route out of the response cache, upstream's
/// `DoNotCacheResponse`.
///
/// Ordered before [`cache_response`] it disables reads and writes for
/// the route. Nested inside it (ordered after `cache_response`) it
/// vetoes writes only, because a hit skips inner middleware entirely.
///
/// ```ignore
/// use rupirate_response_cache::{cache_response, do_not_cache_response};
///
/// Application::configure().with_middleware(|middleware, _| {
///     middleware.web(|web| {
///         web.append(do_not_cache_response);
///         web.append(cache_response);
///     });
/// })
/// ```
#[middleware]
pub async fn do_not_cache_response(mut request: Request, next: Next) -> laravel::Result<Response> {
    request.extensions_mut().insert(DoNotCache);
    let response = next.run(request).await;
    // Mark the response too, so an outer `cache_response` sees the veto
    // when this middleware runs inside it.
    let mut http_response = response.into_http();
    http_response.extensions_mut().insert(DoNotCache);
    Ok(Response::from_http(http_response))
}

/// A buffered response body: within the cap, or over it with the full
/// body reassembled so it can still be sent uncached.
enum BufferedBody {
    WithinLimit(Bytes),
    OverLimit(Body),
}

/// Read a response body up to `limit` bytes. Past the limit the
/// buffered prefix is chained back onto the unread remainder, so the
/// caller can still send the whole body uncached instead of failing
/// the request.
async fn buffer_body(body: Body, limit: usize) -> laravel::Result<BufferedBody> {
    let mut stream = body.into_data_stream();
    let mut buffered: Vec<u8> = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| {
            laravel::Error::msg(format!("failed to read response body: {error}"))
        })?;
        if buffered.len() + chunk.len() > limit {
            buffered.extend_from_slice(&chunk);
            let prefix =
                stream::once(async move { Ok::<Bytes, axum::Error>(Bytes::from(buffered)) });
            return Ok(BufferedBody::OverLimit(Body::from_stream(
                prefix.chain(stream),
            )));
        }
        buffered.extend_from_slice(&chunk);
    }
    Ok(BufferedBody::WithinLimit(Bytes::from(buffered)))
}

#[allow(clippy::too_many_lines)]
async fn run(
    cache: &ResponseCache,
    request: Request,
    next: Next,
    lifetime: Option<Duration>,
) -> laravel::Result<Response> {
    if !cache.is_enabled()
        || request.extension::<DoNotCache>().is_some()
        || !ResponseCache::is_cacheable_method(&request)
        || !ResponseCache::is_cacheable_request(
            request.header("authorization"),
            request.header("cookie"),
        )
        || cache.is_bypassed(&request)
    {
        return Ok(next.run(request).await);
    }

    let key = cache.key_for(&request);
    let url = request.full_url();
    let request_headers = request.headers().clone();
    if let Ok(Some(cached)) = cache.get(&key).await {
        if cached.vary_matches(&request_headers) {
            // Conditional request: answer 304 when the stored ETag
            // still matches, instead of serving the whole page.
            if let Some(etag) = cached.header("etag") {
                if let Some(if_none_match) = request_headers
                    .get("if-none-match")
                    .and_then(|value| value.to_str().ok())
                {
                    let matches = if_none_match.split(',').any(|candidate| {
                        let candidate = candidate.trim().trim_start_matches("W/");
                        candidate == "*" || candidate == etag.trim().trim_start_matches("W/")
                    });
                    if matches {
                        let mut builder = http::Response::builder()
                            .status(http::StatusCode::NOT_MODIFIED)
                            .header("etag", etag);
                        // A 304 must carry the cache headers the 200
                        // would have carried.
                        for name in [
                            "cache-control",
                            "expires",
                            "date",
                            "vary",
                            "content-location",
                        ] {
                            if let Some(value) = cached.header(name) {
                                builder = builder.header(name, value);
                            }
                        }
                        builder = builder.header("age", cached.age_secs().to_string());
                        if cache.adds_cache_header() {
                            builder = builder.header("x-cache", "HIT");
                        }
                        if let Ok(response) = builder.body(Body::empty()) {
                            dispatch_hit(&key, &url, cached.age_secs()).await;
                            return Ok(Response::from_http(response));
                        }
                    }
                }
            }
            let age = cached.age_secs();
            let mut served = cached.clone();
            cache.apply_replace(&mut served);
            if let Some(response) = restore(served, cache, &key) {
                dispatch_hit(&key, &url, age).await;
                return Ok(response);
            }
            // A stored entry that cannot be rebuilt is treated as a miss.
        }
    }

    dispatch_missed(&key, &url).await;
    // Stamp the entry at miss start, so a forget/flush during the
    // handler refuses this store instead of being overwritten by it.
    let miss_started_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let response = next.run(request).await;
    let status = response.status().as_u16();
    let http_response = response.into_http();
    let (mut parts, body) = http_response.into_parts();
    // A veto from an inner `do_not_cache_response` travels on the response.
    let vetoed = parts.extensions.get::<DoNotCache>().is_some();

    let buffered = buffer_body(body, cache.max_body_bytes()).await?;
    let bytes = match buffered {
        BufferedBody::OverLimit(body) => {
            // Too big to cache: send it whole, uncached, with a MISS.
            if cache.adds_cache_header() {
                parts
                    .headers
                    .insert("x-cache", http::header::HeaderValue::from_static("MISS"));
            }
            return Ok(Response::from_http(http::Response::from_parts(parts, body)));
        }
        BufferedBody::WithinLimit(bytes) => bytes,
    };

    if !vetoed && ResponseCache::is_cacheable_status(status) {
        let mut cached = CachedResponse::new(
            status,
            parts
                .headers
                .iter()
                .map(|(name, value)| {
                    (
                        name.to_string(),
                        String::from_utf8_lossy(value.as_bytes()).into_owned(),
                    )
                })
                .collect(),
            bytes.to_vec(),
        );
        cached.cached_at = miss_started_at;
        // Judge the response on its RAW headers: a response that sets a
        // cookie is never stored, upstream's rule, even though the cookie
        // itself is stripped from the stored copy below.
        // A content-encoded body without `Vary: Accept-Encoding`
        // would be served to clients that cannot decode it.
        let encoded_without_vary = cached
            .header("content-encoding")
            .is_some_and(|value| !value.trim().eq_ignore_ascii_case("identity"))
            && !cached
                .headers
                .iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case("vary"))
                .any(|(_, value)| {
                    value
                        .split(',')
                        .any(|name| name.trim().eq_ignore_ascii_case("accept-encoding"))
                });
        // A page already containing the CSRF placeholder would have a
        // token injected into it on every hit.
        let placeholder_collision = crate::replacer::contains_bytes(
            &cached.body,
            crate::replacer::CSRF_TOKEN_PLACEHOLDER.as_bytes(),
        );
        if cached.is_cacheable() && !encoded_without_vary && !placeholder_collision {
            cached.strip_hop_by_hop();
            let (vary, vary_values) =
                CachedResponse::capture_vary(&request_headers, &cached.headers);
            cached.vary = vary;
            cached.vary_values = vary_values;
            cache.apply_prepare(&mut cached);
            // A cache failure must not fail the request.
            if matches!(cache.admit(&key).await, Ok(true)) {
                match lifetime {
                    Some(lifetime) => {
                        let _ = cache.put_with_ttl(&key, &cached, lifetime).await;
                    }
                    None => {
                        let _ = cache.put(&key, &cached).await;
                    }
                }
            }
        }
    }

    if cache.adds_cache_header() {
        parts
            .headers
            .insert("x-cache", http::header::HeaderValue::from_static("MISS"));
    }
    Ok(Response::from_http(http::Response::from_parts(
        parts,
        Body::from(bytes),
    )))
}

/// Rebuild a stored response for serving. `None` when the stored entry
/// is malformed (a status or header a real response could never have
/// produced, or one a hostile caller stored directly): the caller
/// treats that as a miss instead of panicking.
fn restore(mut cached: CachedResponse, cache: &ResponseCache, key: &str) -> Option<Response> {
    // Entries stored before hop-by-hop stripping, or by a hostile
    // caller, must not replay framing headers.
    cached.strip_hop_by_hop();
    let status = http::StatusCode::from_u16(cached.status).ok()?;
    let mut builder = http::Response::builder().status(status);
    for (name, value) in &cached.headers {
        // A stored X-Cache header from the origin must not survive next
        // to the one this cache adds: the served response carries exactly
        // one of each cache header.
        let lower = name.to_ascii_lowercase();
        if lower == "age" {
            // Recomputed below; a stored Age would duplicate it.
            continue;
        }
        if cache.adds_cache_header() && lower == "x-cache" {
            continue;
        }
        if cache.debug_headers()
            && matches!(
                lower.as_str(),
                "x-cache-time" | "x-cache-age" | "x-cache-key"
            )
        {
            continue;
        }
        if let (Ok(name), Ok(value)) = (
            http::header::HeaderName::from_bytes(name.as_bytes()),
            http::header::HeaderValue::from_str(value),
        ) {
            builder = builder.header(name, value);
        }
    }
    builder = builder.header("age", cached.age_secs().to_string());
    if cache.adds_cache_header() {
        builder = builder.header("x-cache", "HIT");
    }
    if cache.debug_headers() {
        builder = builder.header("x-cache-time", cached.cached_at.to_string());
        builder = builder.header("x-cache-age", cached.age_secs().to_string());
        // A non-ASCII URL cannot be a header value: skip the key
        // header rather than turning a hit into a miss.
        if let Ok(key_value) = http::header::HeaderValue::from_str(key) {
            builder = builder.header("x-cache-key", key_value);
        }
    }
    let response = builder.body(Body::from(cached.body)).ok()?;
    Some(Response::from_http(response))
}
