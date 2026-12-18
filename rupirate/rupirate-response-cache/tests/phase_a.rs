//! Phase A hostile/DX tests that need no application fixture.
use std::time::Duration;

use rupirate_response_cache::{CachedResponse, ResponseCache, ResponseCacheConfig};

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
        ignored_query_parameters: vec!["utm_source".to_string()],
        minimum_requests: 1,
    })
}

fn response(headers: Vec<(&str, &str)>) -> CachedResponse {
    CachedResponse::new(
        200,
        headers
            .into_iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect(),
        b"body".to_vec(),
    )
}

#[test]
fn key_normalization_unifies_spelling_variants() {
    let cache = cache();
    assert_eq!(
        cache.key_for_url("get", "HTTPS://Example.COM:443/a/../blog"),
        cache.key_for_url("GET", "https://example.com/blog")
    );
    assert_eq!(
        cache.key_for_url("GET", "https://example.com/%7Euser"),
        cache.key_for_url("GET", "https://example.com/~user")
    );
    // Encoded tracking parameters are still tracking parameters.
    assert_eq!(
        cache.key_for_url("GET", "https://example.com/blog?utm%5Fsource=x&page=2"),
        cache.key_for_url("GET", "https://example.com/blog?page=2")
    );
    assert_eq!(
        cache.key_for_url("GET", "https://example.com/blog?a=%31"),
        cache.key_for_url("GET", "https://example.com/blog?a=1")
    );
}

#[test]
fn cache_control_field_forms_and_invalid_deltas() {
    assert!(response(vec![("cache-control", "private=\"Set-Cookie\"")]).is_private());
    assert!(response(vec![("cache-control", "no-cache=\"Set-Cookie\"")]).is_no_store());
    // Invalid max-age must not fall back to the default week.
    assert_eq!(
        response(vec![("cache-control", "max-age=-1")]).effective_ttl(Duration::from_secs(60)),
        None
    );
    assert_eq!(
        response(vec![("cache-control", "s-maxage=soon, max-age=30")])
            .effective_ttl(Duration::from_secs(60)),
        None
    );
}

#[test]
fn hop_by_hop_headers_are_stripped() {
    let mut stored = response(vec![
        ("content-type", "text/html"),
        ("content-length", "999"),
        ("connection", "X-Custom-Hop"),
        ("x-custom-hop", "secret"),
        ("transfer-encoding", "chunked"),
        ("set-cookie", "session=abc"),
    ]);
    stored.strip_hop_by_hop();
    let names: Vec<&str> = stored.headers.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["content-type"]);
}

#[test]
fn config_validation_catches_half_bypass() {
    let mut config = ResponseCacheConfig {
        enabled: true,
        ttl_secs: 60,
        prefix: "x".to_string(),
        add_cache_header: true,
        max_body_bytes: 1024,
        store: None,
        debug_headers: false,
        bypass_header_name: Some("X-Bypass".to_string()),
        bypass_header_value: None,
        excluded_request_headers: vec![],
        ignored_query_parameters: vec![],
        minimum_requests: 1,
    };
    assert!(config.validate().is_err());
    config.bypass_header_value = Some("secret".to_string());
    assert!(config.validate().is_ok());
}

#[test]
fn cache_control_ows_and_expires_are_honoured() {
    use std::time::Duration;
    let spaced = response(vec![("cache-control", "public, max-age = 30")]);
    assert_eq!(
        spaced.effective_ttl(Duration::from_secs(604_800)),
        Some(Duration::from_secs(30))
    );
    let expired = response(vec![("expires", "Thu, 01 Jan 1970 00:00:00 GMT")]);
    assert_eq!(expired.effective_ttl(Duration::from_secs(604_800)), None);
    let garbage = response(vec![("expires", "not a date")]);
    assert_eq!(garbage.effective_ttl(Duration::from_secs(604_800)), None);
    // max-age overrides a stale Expires, per HTTP caching rules.
    let overridden = response(vec![
        ("cache-control", "max-age=60"),
        ("expires", "Thu, 01 Jan 1970 00:00:00 GMT"),
    ]);
    assert_eq!(
        overridden.effective_ttl(Duration::from_secs(604_800)),
        Some(Duration::from_secs(60))
    );
}

#[test]
fn key_spelling_variants_unify() {
    let cache = cache();
    assert_eq!(
        cache.key_for_url("GET", "https://example.com./admin"),
        cache.key_for_url("GET", "https://example.com:0443/admin")
    );
    assert_eq!(
        cache.key_for_url("GET", "https://example.com/a\\..\\admin"),
        cache.key_for_url("GET", "https://example.com/admin")
    );
    let long = format!("https://example.com/{}", "a".repeat(500));
    assert!(cache.key_for_url("GET", &long).len() < 250);
}

#[test]
fn config_validation_rejects_zeroes() {
    use rupirate_response_cache::ResponseCacheConfig;
    let mut config = ResponseCacheConfig::default();
    assert!(config.validate().is_ok());
    config.ttl_secs = 0;
    assert!(config.validate().is_err());
    config = ResponseCacheConfig::default();
    config.minimum_requests = 0;
    assert!(config.validate().is_err());
}
