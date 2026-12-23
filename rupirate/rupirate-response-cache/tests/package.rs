use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use laravel::container::Inject;
use laravel::event;
use laravel::http::{Request, Response};
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::time::ToSpan;
use laravel::Application;
use rupirate_response_cache::{
    cache_response, do_not_cache_response, CacheMissed, CacheResponse, CachedResponse,
    ClearedResponseCache, ClearingResponseCache, ResponseCache, ResponseCacheConfig,
    ResponseCacheHit, ResponseCacheServiceProvider,
};

#[derive(Default)]
struct Counter(AtomicU64);

async fn counted(counter: Inject<Counter>) -> String {
    format!("{}", counter.0.fetch_add(1, Ordering::SeqCst) + 1)
}

async fn missing(counter: Inject<Counter>) -> Response {
    Response::new(format!(
        "404-{}",
        counter.0.fetch_add(1, Ordering::SeqCst) + 1
    ))
    .with_status(404)
}

async fn varying(request: Request) -> Response {
    let language = request
        .header("accept-language")
        .unwrap_or("en")
        .to_string();
    Response::new(language).with_header("vary", "Accept-Language")
}

async fn vary_star() -> Response {
    Response::new("star").with_header("vary", "*")
}

async fn sets_cookie(counter: Inject<Counter>) -> Response {
    Response::new(format!(
        "cookie-{}",
        counter.0.fetch_add(1, Ordering::SeqCst) + 1
    ))
    .with_header("set-cookie", "session=abc123; Path=/")
}

async fn no_store() -> Response {
    Response::new("no-store").with_header("cache-control", "no-store")
}

async fn max_age_zero() -> Response {
    Response::new("zero").with_header("cache-control", "max-age=0")
}

async fn with_cache_header() -> Response {
    Response::new("headed").with_header("x-cache", "origin")
}

async fn big() -> String {
    "x".repeat(200)
}

async fn small() -> &'static str {
    "small"
}

/// Minimal test application: testing env + the response-cache provider,
/// the middleware on the `web` group, and routes for each behaviour.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(cache_response);
            });
        })
        .with_services(|app| {
            app.instance(Counter::default());
            app.routing().web(|route| {
                route.get("/counted", counted);
                route.get("/missing", missing);
                route.get("/varying", varying);
                route.get("/vary-star", vary_star);
                route.get("/sets-cookie", sets_cookie);
                route.get("/no-store", no_store);
                route.get("/max-age-zero", max_age_zero);
                route.get("/big", big);
                route.get("/small", small);
                route.get("/with-cache-header", with_cache_header);
            });
        })
        .create()
}

fn create_small_limit() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("RESPONSE_CACHE_MAX_BODY_BYTES", "100")])
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(cache_response);
            });
        })
        .with_services(|app| {
            app.routing().web(|route| {
                route.get("/big", big);
                route.get("/small", small);
            });
        })
        .create()
}

fn create_minimum_two() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("RESPONSE_CACHE_MINIMUM_REQUESTS", "2")])
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(cache_response);
            });
        })
        .with_services(|app| {
            app.instance(Counter::default());
            app.routing().web(|route| {
                route.get("/counted", counted);
            });
        })
        .create()
}

fn create_bypass() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("CACHE_BYPASS_HEADER_NAME", "X-Cache-Bypass"),
            ("CACHE_BYPASS_HEADER_VALUE", "yes"),
        ])
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(cache_response);
            });
        })
        .with_services(|app| {
            app.instance(Counter::default());
            app.routing().web(|route| {
                route.get("/counted", counted);
            });
        })
        .create()
}

fn create_debug() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("RESPONSE_CACHE_DEBUG_HEADERS", "true")])
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(cache_response);
            });
        })
        .with_services(|app| {
            app.instance(Counter::default());
            app.routing().web(|route| {
                route.get("/counted", counted);
            });
        })
        .create()
}

fn create_do_not_cache_outer() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(do_not_cache_response);
                web.append(cache_response);
            });
        })
        .with_services(|app| {
            app.instance(Counter::default());
            app.routing().web(|route| {
                route.get("/counted", counted);
            });
        })
        .create()
}

fn create_do_not_cache_inner() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(cache_response);
                web.append(do_not_cache_response);
            });
        })
        .with_services(|app| {
            app.instance(Counter::default());
            app.routing().web(|route| {
                route.get("/counted", counted);
            });
        })
        .create()
}

fn create_per_route() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(CacheResponse::for_lifetime(Duration::from_secs(1)));
            });
        })
        .with_services(|app| {
            app.instance(Counter::default());
            app.routing().web(|route| {
                route.get("/counted", counted);
            });
        })
        .create()
}

/// The full URL the test client uses for a path, from the app's own
/// `APP_URL`, so command and service tests key the same entry the
/// middleware sees.
fn full_url(app: &Application, path: &str) -> String {
    format!("{}{path}", app.config().app.url)
}

#[laravel::test(app = create)]
async fn response_cache_service_is_registered(app: Application) {
    let cache = app.resolve::<ResponseCache>().await;
    assert!(cache.is_enabled());
    assert_eq!(cache.ttl(), std::time::Duration::from_secs(604_800));
    assert!(cache.adds_cache_header());
    assert_eq!(cache.store_name(), None);
    assert_eq!(cache.minimum_requests(), 1);
}

#[laravel::test(app = create)]
async fn config_defaults_come_from_the_section(app: Application) {
    let config = app.config().section::<ResponseCacheConfig>();
    assert!(config.enabled);
    assert_eq!(config.ttl_secs, 604_800);
    assert_eq!(config.prefix, "response-cache");
    assert_eq!(config.max_body_bytes, 16_777_216);
    assert_eq!(config.store, None);
    assert!(!config.debug_headers);
    assert_eq!(config.minimum_requests, 1);
    assert_eq!(
        config.ignored_query_parameters,
        [
            "utm_source",
            "utm_medium",
            "utm_campaign",
            "utm_term",
            "utm_content",
            "gclid",
            "fbclid"
        ]
    );
    assert_eq!(
        config.excluded_request_headers,
        ["X-Livewire", "X-Livewire-Navigate", "X-Inertia"]
    );
}

#[laravel::test(app = create)]
async fn second_request_is_served_from_cache(app: Application) {
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("1")
        .assert_header("x-cache", "MISS");
    // The handler does not run again: still "1", now a HIT.
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("1")
        .assert_header("x-cache", "HIT");
}

#[laravel::test(app = create)]
async fn query_strings_are_different_entries(app: Application) {
    // A URL that differs only in its query string is a DIFFERENT entry:
    // page 2 must never be served page 1.
    app.get("/counted?page=1")
        .await
        .assert_ok()
        .assert_see("1")
        .assert_header("x-cache", "MISS");
    app.get("/counted?page=2")
        .await
        .assert_ok()
        .assert_see("2")
        .assert_header("x-cache", "MISS");
    app.get("/counted?page=1")
        .await
        .assert_ok()
        .assert_see("1")
        .assert_header("x-cache", "HIT");
    app.get("/counted?page=2")
        .await
        .assert_ok()
        .assert_see("2")
        .assert_header("x-cache", "HIT");
}

#[laravel::test(app = create)]
async fn tracking_parameters_share_the_clean_entry(app: Application) {
    app.get("/counted?utm_source=newsletter")
        .await
        .assert_ok()
        .assert_see("1")
        .assert_header("x-cache", "MISS");
    // The same URL without the tracking parameter is the same entry.
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("1")
        .assert_header("x-cache", "HIT");
    // A tracking parameter on a different page does not merge the pages.
    app.get("/counted?page=2&utm_source=newsletter")
        .await
        .assert_ok()
        .assert_see("2")
        .assert_header("x-cache", "MISS");
}

#[laravel::test(app = create)]
async fn clear_command_empties_the_cache(app: Application) {
    app.get("/counted").await.assert_ok().assert_see("1");
    app.get("/counted").await.assert_ok().assert_see("1");
    app.command("response-cache:clear")
        .await
        .assert_successful()
        .assert_error_output_contains("cleared");
    // The handler runs again after the clear.
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("2")
        .assert_header("x-cache", "MISS");
}

#[laravel::test(app = create)]
async fn forget_command_forgets_one_url(app: Application) {
    let url = full_url(&app, "/counted");
    app.get("/counted").await.assert_ok().assert_see("1");
    app.get("/counted").await.assert_ok().assert_see("1");
    app.command(&format!("response-cache:forget {url}"))
        .await
        .assert_successful()
        .assert_error_output_contains("Forgot cached response");
    // Forgetting again reports nothing cached.
    app.command(&format!("response-cache:forget {url}"))
        .await
        .assert_successful()
        .assert_output_contains("No cached response");
    // The handler runs again after the forget.
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("2")
        .assert_header("x-cache", "MISS");
}

#[laravel::test(app = create)]
async fn authenticated_requests_bypass_the_cache(app: Application) {
    app.get("/counted")
        .header("authorization", "Bearer secret-token")
        .await
        .assert_ok()
        .assert_see("1");
    app.get("/counted")
        .header("authorization", "Bearer secret-token")
        .await
        .assert_ok()
        .assert_see("2");
    // A plaintext cookie sent with `.cookie()` survives the web group's
    // cookie decryption (a raw `Cookie` header with an undecryptable
    // value is dropped by `EncryptCookies` before this middleware runs,
    // as if the browser had not sent it).
    app.get("/counted")
        .cookie("session", "abc123")
        .await
        .assert_ok()
        .assert_see("3");
    // And the authed responses did not poison the guest entry.
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("4")
        .assert_header("x-cache", "MISS");
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("4")
        .assert_header("x-cache", "HIT");
}

#[laravel::test(app = create)]
async fn ajax_requests_bypass_the_cache(app: Application) {
    app.get("/counted")
        .header("x-requested-with", "XMLHttpRequest")
        .await
        .assert_ok()
        .assert_see("1");
    app.get("/counted")
        .header("x-requested-with", "XMLHttpRequest")
        .await
        .assert_ok()
        .assert_see("2");
}

#[laravel::test(app = create)]
async fn stored_origin_cache_header_is_replaced_on_a_hit(app: Application) {
    // The origin sets its own X-Cache header; the served response must
    // carry exactly the cache's HIT, not the origin's value.
    app.get("/with-cache-header")
        .await
        .assert_ok()
        .assert_see("headed")
        .assert_header("x-cache", "MISS");
    app.get("/with-cache-header")
        .await
        .assert_ok()
        .assert_see("headed")
        .assert_header("x-cache", "HIT");
}

#[laravel::test(app = create)]
async fn request_no_cache_bypasses_the_cache(app: Application) {
    app.get("/counted").await.assert_ok().assert_see("1");
    app.get("/counted")
        .header("cache-control", "no-cache")
        .await
        .assert_ok()
        .assert_see("2");
    app.get("/counted")
        .header("cache-control", "no-store")
        .await
        .assert_ok()
        .assert_see("3");
    // Neither request overwrote the stored entry.
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("1")
        .assert_header("x-cache", "HIT");
}

#[laravel::test(app = create)]
async fn excluded_headers_bypass_the_cache(app: Application) {
    app.get("/counted")
        .header("x-inertia", "true")
        .await
        .assert_ok()
        .assert_see("1");
    app.get("/counted")
        .header("x-inertia", "true")
        .await
        .assert_ok()
        .assert_see("2");
    app.get("/counted")
        .header("x-livewire", "true")
        .await
        .assert_ok()
        .assert_see("3");
}

#[laravel::test(app = create_bypass)]
async fn bypass_header_bypasses_the_cache(app: Application) {
    app.get("/counted")
        .header("x-cache-bypass", "yes")
        .await
        .assert_ok()
        .assert_see("1");
    app.get("/counted")
        .header("x-cache-bypass", "yes")
        .await
        .assert_ok()
        .assert_see("2");
    // A different value does not bypass.
    app.get("/counted")
        .header("x-cache-bypass", "no")
        .await
        .assert_ok()
        .assert_see("3")
        .assert_header("x-cache", "MISS");
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("3")
        .assert_header("x-cache", "HIT");
}

#[laravel::test(app = create)]
async fn cookie_setting_responses_are_not_cached(app: Application) {
    // A response that sets a cookie is never stored, upstream's rule:
    // the handler runs every time.
    app.get("/sets-cookie")
        .await
        .assert_ok()
        .assert_see("cookie-1");
    app.get("/sets-cookie")
        .await
        .assert_ok()
        .assert_see("cookie-2");
}

#[laravel::test(app = create)]
async fn no_store_and_max_age_zero_responses_are_not_cached(app: Application) {
    app.get("/no-store")
        .await
        .assert_ok()
        .assert_see("no-store");
    app.get("/no-store")
        .await
        .assert_ok()
        .assert_header("x-cache", "MISS");
    app.get("/max-age-zero")
        .await
        .assert_ok()
        .assert_see("zero");
    app.get("/max-age-zero")
        .await
        .assert_ok()
        .assert_header("x-cache", "MISS");
}

#[laravel::test(app = create)]
async fn non_200_responses_are_not_cached(app: Application) {
    app.get("/missing")
        .await
        .assert_status(404)
        .assert_see("404-1");
    app.get("/missing")
        .await
        .assert_status(404)
        .assert_see("404-2");
}

#[laravel::test(app = create)]
async fn varying_responses_are_not_served_to_the_wrong_variant(app: Application) {
    app.get("/varying")
        .header("accept-language", "en")
        .await
        .assert_ok()
        .assert_see("en")
        .assert_header("x-cache", "MISS");
    // A different variant is a miss, and must never see the stored one.
    app.get("/varying")
        .header("accept-language", "fr")
        .await
        .assert_ok()
        .assert_see("fr")
        .assert_header("x-cache", "MISS");
    // The French entry overwrote the English one: English misses again.
    app.get("/varying")
        .header("accept-language", "en")
        .await
        .assert_ok()
        .assert_see("en")
        .assert_header("x-cache", "MISS");
    // ... and then hits while the variant stays the same.
    app.get("/varying")
        .header("accept-language", "en")
        .await
        .assert_ok()
        .assert_see("en")
        .assert_header("x-cache", "HIT");
}

#[laravel::test(app = create)]
async fn vary_star_responses_are_not_cached(app: Application) {
    app.get("/vary-star")
        .await
        .assert_ok()
        .assert_see("star")
        .assert_header("x-cache", "MISS");
    app.get("/vary-star")
        .await
        .assert_ok()
        .assert_see("star")
        .assert_header("x-cache", "MISS");
}

#[laravel::test(app = create_debug)]
async fn debug_headers_appear_on_hits(app: Application) {
    // A miss carries no cache-time header: nothing was served from cache.
    let first = app.get("/counted").await;
    first.assert_ok();
    assert!(first.header("x-cache-time").is_none());
    assert!(first.header("x-cache-age").is_none());
    // A hit carries when the entry was stored, its age, and its key.
    let second = app.get("/counted").await;
    second.assert_ok();
    let time = second
        .header("x-cache-time")
        .expect("X-Cache-Time on a hit");
    let age = second.header("x-cache-age").expect("X-Cache-Age on a hit");
    assert!(time.parse::<u64>().is_ok(), "X-Cache-Time is unix seconds");
    assert!(
        age.parse::<u64>().is_ok_and(|a| a <= 2),
        "X-Cache-Age seconds: {age}"
    );
    assert!(second.header("x-cache-key").is_some());
}

#[laravel::test(app = create_minimum_two)]
async fn minimum_requests_gate_the_first_store(app: Application) {
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("1")
        .assert_header("x-cache", "MISS");
    // Second request still runs the handler: not stored yet.
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("2")
        .assert_header("x-cache", "MISS");
    // The second request stored it, so the third is a hit.
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("2")
        .assert_header("x-cache", "HIT");
}

#[laravel::test(app = create_do_not_cache_outer)]
async fn do_not_cache_before_cache_response_disables_both(app: Application) {
    app.get("/counted").await.assert_ok().assert_see("1");
    app.get("/counted").await.assert_ok().assert_see("2");
}

#[laravel::test(app = create_do_not_cache_inner)]
async fn do_not_cache_inside_cache_response_vetoes_writes_only(app: Application) {
    // Writes are vetoed: the handler runs every time.
    app.get("/counted").await.assert_ok().assert_see("1");
    app.get("/counted").await.assert_ok().assert_see("2");
    // But a read still happens first: an entry stored directly through
    // the service IS served, because the hit skips inner middleware.
    let cache = app.resolve::<ResponseCache>().await;
    let key = cache.key_for_url("GET", &full_url(&app, "/counted"));
    cache
        .put(
            &key,
            &CachedResponse {
                status: 200,
                headers: vec![],
                body: b"warmed".to_vec(),
                cached_at: 0,
                vary: vec![],
                vary_values: vec![],
                expires_at: 0,
            },
        )
        .await
        .unwrap();
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("warmed")
        .assert_header("x-cache", "HIT");
}

#[laravel::test(app = create_per_route)]
async fn per_route_lifetime_caches(app: Application) {
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("1")
        .assert_header("x-cache", "MISS");
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("1")
        .assert_header("x-cache", "HIT");
}

#[laravel::test(app = create)]
async fn per_route_ttl_expires_after_travel(app: Application) {
    // The service honours a per-entry TTL: stored for 1 second, gone
    // after travelling 2 seconds forward.
    let cache = app.resolve::<ResponseCache>().await;
    let key = cache.key_for_url("GET", &full_url(&app, "/counted"));
    cache
        .put_with_ttl(
            &key,
            &CachedResponse {
                status: 200,
                headers: vec![],
                body: b"short-lived".to_vec(),
                cached_at: 0,
                vary: vec![],
                vary_values: vec![],
                expires_at: 0,
            },
            Duration::from_secs(1),
        )
        .await
        .unwrap();
    assert!(cache.has(&key).await.unwrap());
    app.travel(2.seconds());
    assert!(!cache.has(&key).await.unwrap());
}

#[laravel::test(app = create)]
async fn hit_and_miss_events_are_dispatched(app: Application) {
    let events = event::fake();
    app.get("/counted").await.assert_ok();
    app.get("/counted").await.assert_ok();
    events.assert_dispatched_times::<CacheMissed>(1);
    events.assert_dispatched_times::<ResponseCacheHit>(1);
    let hits = events.dispatched::<ResponseCacheHit>();
    assert_eq!(hits[0].url, full_url(&app, "/counted"));
}

#[laravel::test(app = create)]
async fn clear_command_dispatches_clearing_events(app: Application) {
    let events = event::fake();
    app.command("response-cache:clear")
        .await
        .assert_successful();
    events.assert_dispatched_times::<ClearingResponseCache>(1);
    events.assert_dispatched_times::<ClearedResponseCache>(1);
}

#[laravel::test(app = create_small_limit)]
async fn oversized_bodies_pass_through_uncached_and_intact(app: Application) {
    // A 200-byte body over the 100-byte cap is sent whole, not truncated
    // and not turned into a 500: the response is just never cached.
    let first = app.get("/big").await;
    first.assert_ok();
    assert_eq!(first.text().len(), 200);
    let second = app.get("/big").await;
    second.assert_ok();
    assert_eq!(second.text().len(), 200);
    assert_header_is(&second, "x-cache", "MISS");
    // A body under the cap still caches.
    app.get("/small")
        .await
        .assert_ok()
        .assert_see("small")
        .assert_header("x-cache", "MISS");
    app.get("/small")
        .await
        .assert_ok()
        .assert_see("small")
        .assert_header("x-cache", "HIT");
}

fn assert_header_is(response: &laravel::testing::TestResponse, name: &str, expected: &str) {
    assert_eq!(
        response.header(name),
        Some(expected),
        "expected header {name} to be {expected}"
    );
}

#[laravel::test(app = create)]
async fn disable_and_enable_flip_caching_at_runtime(app: Application) {
    let cache = app.resolve::<ResponseCache>().await;
    cache.disable();
    app.get("/counted").await.assert_ok().assert_see("1");
    app.get("/counted").await.assert_ok().assert_see("2");
    cache.enable();
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("3")
        .assert_header("x-cache", "MISS");
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("3")
        .assert_header("x-cache", "HIT");
}

#[laravel::test(app = create)]
async fn service_has_put_and_clear(app: Application) {
    let cache = app.resolve::<ResponseCache>().await;
    let key = cache.key_for_url("GET", &full_url(&app, "/counted"));
    assert!(!cache.has(&key).await.unwrap());
    cache
        .put(
            &key,
            &CachedResponse {
                status: 200,
                headers: vec![],
                body: b"direct".to_vec(),
                cached_at: 0,
                vary: vec![],
                vary_values: vec![],
                expires_at: 0,
            },
        )
        .await
        .unwrap();
    assert!(cache.has(&key).await.unwrap());
    assert_eq!(
        cache.get(&key).await.unwrap().unwrap().body,
        b"direct".to_vec()
    );
    cache.clear().await.unwrap();
    assert!(!cache.has(&key).await.unwrap());
}

#[laravel::test(app = create)]
async fn service_refuses_private_entries(app: Application) {
    let cache = app.resolve::<ResponseCache>().await;
    let key = cache.key_for_url("GET", &full_url(&app, "/counted"));
    cache
        .put(
            &key,
            &CachedResponse {
                status: 200,
                headers: vec![("set-cookie".to_string(), "session=abc; Path=/".to_string())],
                body: b"private".to_vec(),
                cached_at: 0,
                vary: vec![],
                vary_values: vec![],
                expires_at: 0,
            },
        )
        .await
        .unwrap();
    assert!(!cache.has(&key).await.unwrap());
}
