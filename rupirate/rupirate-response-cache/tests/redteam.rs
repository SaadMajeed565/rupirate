//! Hostile red-team pass: attacks against the response cache, run
//! against local code and local test data only.
//!
//! Threat model: an attacker who can make requests (and, for the
//! stored-entry attacks, write entries through the public service API)
//! must not be able to poison another visitor's response, leak one
//! user's page to another, crash the worker, or smuggle headers into a
//! served response.

use std::sync::atomic::{AtomicU64, Ordering};

use laravel::container::Inject;
use laravel::event::{self, Event};
use laravel::http::{Method, Request, Response};
use laravel::testing::MakesHttpRequests;
use laravel::time::ToSpan;
use laravel::Application;
use rupirate_response_cache::{
    cache_response, CachedResponse, ResponseCache, ResponseCacheHit, ResponseCacheServiceProvider,
};

#[derive(Default)]
struct Counter(AtomicU64);

async fn counted(counter: Inject<Counter>) -> String {
    format!("{}", counter.0.fetch_add(1, Ordering::SeqCst) + 1)
}

/// Returns a personalized body when the request carries credentials.
async fn personalized(request: Request) -> String {
    if request.header("authorization").is_some() {
        "secret-dashboard".to_string()
    } else {
        "public".to_string()
    }
}

/// Returns `n` bytes, with `n` from the query string.
async fn sized(request: Request) -> String {
    let n = request
        .uri()
        .query()
        .and_then(|query| query.strip_prefix("n="))
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    "x".repeat(n)
}

async fn short_lived(counter: Inject<Counter>) -> Response {
    Response::new(format!(
        "brief-{}",
        counter.0.fetch_add(1, Ordering::SeqCst) + 1
    ))
    .with_header("cache-control", "max-age=1")
}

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
                route.get("/personalized", personalized);
                route.get("/sized", sized);
                route.get("/short-lived", short_lived);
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
                route.get("/sized", sized);
            });
        })
        .create()
}

fn create_bypass_name_only() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("CACHE_BYPASS_HEADER_NAME", "X-Cache-Bypass")])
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

static HITS_SEEN: AtomicU64 = AtomicU64::new(0);

async fn count_hit(_event: Event<ResponseCacheHit>) {
    HITS_SEEN.fetch_add(1, Ordering::SeqCst);
}

fn create_with_listener() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_events(|events, _| {
            events.listen(count_hit);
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

fn full_url(app: &Application, path: &str) -> String {
    format!("{}{path}", app.config().app.url)
}

fn entry(body: &[u8]) -> CachedResponse {
    CachedResponse {
        status: 200,
        headers: vec![],
        body: body.to_vec(),
        cached_at: 0,
        vary: vec![],
        vary_values: vec![],
        expires_at: 0,
    }
}

#[laravel::test(app = create)]
async fn authed_personalized_page_never_leaks_to_guests(app: Application) {
    app.get("/personalized")
        .header("authorization", "Bearer secret-token")
        .await
        .assert_ok()
        .assert_see("secret-dashboard");
    // A guest must see the public page, never the authed one.
    app.get("/personalized")
        .await
        .assert_ok()
        .assert_see("public")
        .assert_header("x-cache", "MISS");
    app.get("/personalized")
        .await
        .assert_ok()
        .assert_see("public")
        .assert_header("x-cache", "HIT");
    // And the authed visitor still gets their own page.
    app.get("/personalized")
        .header("authorization", "Bearer secret-token")
        .await
        .assert_ok()
        .assert_see("secret-dashboard");
}

#[laravel::test(app = create)]
async fn crafted_stored_entry_is_a_miss_not_a_panic(app: Application) {
    let cache = app.resolve::<ResponseCache>().await;
    let key = cache.key_for_url("GET", &full_url(&app, "/counted"));
    // A hostile caller stored an entry with an impossible status and a
    // header value carrying a CRLF injection.
    cache
        .put(
            &key,
            &CachedResponse {
                status: 9999,
                headers: vec![("x-evil".to_string(), "x\r\ninjected: yes".to_string())],
                body: b"poisoned".to_vec(),
                cached_at: 0,
                vary: vec![],
                vary_values: vec![],
                expires_at: 0,
            },
        )
        .await
        .unwrap();
    // Serving it must run the handler instead of panicking or serving
    // the poisoned body, and must not smuggle the injected header out.
    let response = app.get("/counted").await;
    response.assert_ok().assert_see("1");
    assert_eq!(response.header("x-evil"), None);
    assert_eq!(response.header("injected"), None);
}

#[laravel::test(app = create)]
async fn no_store_and_vary_star_entries_are_never_served(app: Application) {
    let cache = app.resolve::<ResponseCache>().await;
    let key = cache.key_for_url("GET", &full_url(&app, "/counted"));
    let mut no_store = entry(b"no-store-body");
    no_store.headers = vec![("cache-control".to_string(), "no-store".to_string())];
    cache.put(&key, &no_store).await.unwrap();
    assert!(!cache.has(&key).await.unwrap());
    let mut star = entry(b"star-body");
    star.headers = vec![("vary".to_string(), "*".to_string())];
    cache.put(&key, &star).await.unwrap();
    assert!(!cache.has(&key).await.unwrap());
}

#[laravel::test(app = create_small_limit)]
async fn body_size_cap_is_exact(app: Application) {
    // Exactly at the 100-byte cap: cached.
    app.get("/sized?n=100")
        .await
        .assert_ok()
        .assert_header("x-cache", "MISS");
    app.get("/sized?n=100")
        .await
        .assert_ok()
        .assert_header("x-cache", "HIT");
    // One byte over: passed through whole and never cached.
    let first = app.get("/sized?n=101").await;
    first.assert_ok();
    assert_eq!(first.text().len(), 101);
    assert_eq!(first.header("x-cache"), Some("MISS"));
    let second = app.get("/sized?n=101").await;
    second.assert_ok();
    assert_eq!(second.text().len(), 101);
    assert_eq!(second.header("x-cache"), Some("MISS"));
}

#[laravel::test(app = create)]
async fn response_max_age_is_honoured_despite_the_long_config_ttl(app: Application) {
    app.get("/short-lived")
        .await
        .assert_ok()
        .assert_see("brief-1")
        .assert_header("x-cache", "MISS");
    app.get("/short-lived")
        .await
        .assert_ok()
        .assert_see("brief-1")
        .assert_header("x-cache", "HIT");
    app.travel(2.seconds());
    // The 1-second max-age expired even though the configured TTL is a week.
    app.get("/short-lived")
        .await
        .assert_ok()
        .assert_see("brief-2")
        .assert_header("x-cache", "MISS");
}

#[laravel::test(app = create_bypass_name_only)]
#[should_panic(expected = "must be set together")]
async fn bypass_header_needs_both_name_and_value(app: Application) {
    // Only the name is configured: since 0.3.0 that is a boot-time
    // configuration error, not a silently inactive bypass.
    app.get("/counted").header("x-cache-bypass", "yes").await;
}

#[laravel::test(app = create)]
async fn head_requests_cache_separately_from_get(app: Application) {
    let head = app.request(Method::HEAD, "/counted").await;
    head.assert_ok().assert_header("x-cache", "MISS");
    let head_again = app.request(Method::HEAD, "/counted").await;
    head_again.assert_ok().assert_header("x-cache", "HIT");
    // The GET entry is a different key: still a miss, and the handler
    // runs again (once for the HEAD miss, once now).
    app.get("/counted")
        .await
        .assert_ok()
        .assert_see("2")
        .assert_header("x-cache", "MISS");
}

#[laravel::test(app = create_with_listener)]
async fn hit_events_reach_a_registered_listener(app: Application) {
    HITS_SEEN.store(0, Ordering::SeqCst);
    app.get("/counted").await.assert_ok();
    app.get("/counted").await.assert_ok();
    assert_eq!(HITS_SEEN.load(Ordering::SeqCst), 1);
}

#[laravel::test(app = create)]
async fn events_still_work_with_a_fake(app: Application) {
    // Dispatching must not fail when the dispatcher is faked and no
    // listener is registered.
    let events = event::fake();
    app.get("/counted").await.assert_ok();
    app.get("/counted").await.assert_ok();
    events.assert_dispatched_times::<ResponseCacheHit>(1);
}

// --- Security audit 2026-12-23 (group G) ---

#[test]
fn audit_cache_key_distinguishes_lossy_utf8_and_bare_params() {
    let cache = ResponseCache::new(&rupirate_response_cache::ResponseCacheConfig::default());
    // Distinct invalid-UTF8 query values must not share an entry.
    assert_ne!(
        cache.key_for_url("GET", "https://example.com/p?a=%ff"),
        cache.key_for_url("GET", "https://example.com/p?a=%fe")
    );
    // `?a` and `?a=` are different requests to many frameworks.
    assert_ne!(
        cache.key_for_url("GET", "https://example.com/p?a"),
        cache.key_for_url("GET", "https://example.com/p?a=")
    );
    // Canonicalization that must keep working.
    assert_eq!(
        cache.key_for_url("GET", "https://example.com/p?b=2&a=1"),
        cache.key_for_url("GET", "https://example.com/p?a=1&b=2")
    );
}
