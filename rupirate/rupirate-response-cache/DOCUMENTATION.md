# rupirate-response-cache

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Caching a response](#caching-a-response)
- [Cache keys](#cache-keys)
- [What is never cached](#what-is-never-cached)
- [Vary](#vary)
- [Per-route lifetimes](#per-route-lifetimes)
- [Opting out](#opting-out)
- [Bypass header and excluded headers](#bypass-header-and-excluded-headers)
- [Minimum requests](#minimum-requests)
- [Debug headers](#debug-headers)
- [Events](#events)
- [Replacers](#replacers)
- [The ResponseCache service](#the-responsecache-service)
- [Commands](#commands)
- [Invalidation](#invalidation)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You add one middleware to a public route group, and the first visitor renders the page while every later visitor gets the stored copy. The package has four parts you work with: the middleware, the cache key, the stored entry, and the cache store.

- The middleware (`src/middleware.rs`) decides what to cache, serves hits, and stores misses.
- The cache key (`src/response_cache.rs`) names one entry: method, path, and a hash of the query string.
- The stored entry (`CachedResponse`) holds the status, headers, and body bytes of one response.
- The cache store holds the entries. It is the application's default store unless you name another one.

The running example in this guide is your public pricing page at `https://example.com/pricing`. It is a plain GET page with no signed-in content, so it is exactly the kind of page this package is for. You cache it, vary it by language, forget it when the prices change, and clear it when you deploy.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["response_cache"] }
```

```bash
# Or with cargo:
cargo add rupirate --features response_cache
```

Examples use the facade paths (`rupirate::response_cache::`). If you installed the crate directly, use `rupirate_response_cache::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-response-cache = "0.3.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-response-cache = { path = "../rupirate-response-cache" }
```

Register the provider in `src/app.rs` (`src/provider.rs`):

```rust
Application::configure()
    .with_providers(|providers| {
        providers.add(rupirate::response_cache::ResponseCacheServiceProvider);
    });
```

No migration is needed. The package stores entries in the application cache, not in the database.

## Getting Started
The examples below use the rupirate facade, the recommended way to use this package.

Add the middleware to the route group that serves your public pages (`src/middleware.rs`):

```rust
Application::configure()
    .with_middleware(|middleware, _| {
        middleware.web(|web| {
            web.append(rupirate::response_cache::cache_response);
        });
    });
```

Providers cannot register middleware themselves, so this step is explicit. Apply the middleware to public, anonymous route groups. Do not append it to a whole `web` group that serves signed-in pages: the cache key has no user in it, so a cached page is served to everyone who asks for the URL.

Hit your pricing page twice. The first response carries `X-Cache: MISS` and renders the page. The second carries `X-Cache: HIT` and never runs your handler.

## Caching a response

`src/middleware.rs` runs the cache around your handler. The flow is the same for every request:

```rust
// First request: your handler runs, the response is stored.
GET /pricing -> 200, X-Cache: MISS

// Second request: the stored response is served, the handler never runs.
GET /pricing -> 200, X-Cache: HIT
```

A cache failure never fails the request. A lookup that errors is a miss, and a store that errors is ignored, so your page still renders. An oversized body is passed through whole and uncached instead of failing the request.

## Cache keys

`src/response_cache.rs` builds the key from the method, the path, and a hash of the query string:

```rust
use laravel::container::Inject;
use rupirate::response_cache::ResponseCache;

async fn key(cache: Inject<ResponseCache>) -> String {
    // "response-cache:GET:https://example.com/pricing"
    cache.key_for_url("GET", "https://example.com/pricing")
}
```

Two URLs that differ only in their query string are different entries. Your pricing page with `?currency=eur` does not serve the `?currency=usd` copy, and a password-reset link or signed URL never appears literally in the key: only the SHA-256 hex of the canonical query string is stored.

Tracking parameters are stripped before the key is built, so a visitor who arrives from a newsletter reads the same entry as a direct visitor:

```rust
// These two URLs share one entry: utm_source is ignored.
"https://example.com/pricing?utm_source=newsletter"
"https://example.com/pricing"
```

The ignored list defaults to `utm_source`, `utm_medium`, `utm_campaign`, `utm_term`, `utm_content`, `gclid`, and `fbclid`. You change it with `RESPONSE_CACHE_IGNORED_QUERY_PARAMETERS` (comma separated). Set it empty to key on every parameter.

Keys are normalized before use: the method is uppercased, scheme and host are lowercased, default ports are dropped, dot segments resolve, and query names and values are percent-decoded for comparison. Spelling variants of one page share one entry, and one `forget` reaches it.

## What is never cached

`src/middleware.rs` and `src/response_cache.rs` refuse a request or a response in these cases. Each rule exists so one visitor's page is never served to another.

| Rule | What happens |
|---|---|
| Method is not GET or HEAD | The request passes through, nothing is stored. |
| Status is not 200 | The response passes through, nothing is stored. |
| `Authorization` or `Cookie` header is present | The request bypasses the cache entirely. |
| `X-Api-Key`, `Api-Key`, `X-Auth-Token`, or `X-Access-Token` is present | The request bypasses the cache entirely. |
| `Range` header is present | The request bypasses the cache; a slice is not the whole page. |
| Request is AJAX (`X-Requested-With: XMLHttpRequest`) | The request bypasses the cache entirely. |
| Request says `Cache-Control: no-cache` or `no-store`, or `Pragma: no-cache` | The request bypasses the cache entirely. |
| Response sets a cookie | The response is never stored. |
| Response says `Cache-Control: private` | The response is never stored or served. |
| Response says `Cache-Control: no-store` or `no-cache` | The response is never stored or served. |
| Response says `Cache-Control: max-age=0` | The response is never stored. |
| Response says `Vary: *` | The response is never stored or served. |
| Body is over `RESPONSE_CACHE_MAX_BODY_BYTES` | The response passes through whole, uncached. |
| Response is content-encoded without `Vary: Accept-Encoding` | The response is never stored; it would be served to clients that cannot decode it. |

A response's own `s-maxage` or `max-age` caps the configured TTL. Field forms such as `private="Set-Cookie"` count as their directive, and an invalid delta such as `max-age=-1` refuses storage instead of falling back to the default week. Hop-by-hop and framing headers (`Connection`, `Transfer-Encoding`, `Content-Length`, and friends) are stripped before storage and again before serving, hits carry an `Age` header, and a conditional request whose `If-None-Match` matches the stored ETag gets a `304`. A shared cache honours `s-maxage` first. Without `max-age`, an `Expires` header caps the TTL too, and a past or unparseable `Expires` is never stored. Your pricing page with `Cache-Control: max-age=60` is stored for at most 60 seconds even though the configured TTL is a week.

> [!WARNING]
> In the `web` group, the cookie middleware runs before this middleware and drops cookie values that fail to decrypt, as if the browser had not sent them. A request that carries only an undecryptable cookie is treated as a guest request. Real browsers send encrypted cookies, which survive and bypass the cache as expected.

The direct `put` and `get` methods enforce the same rules. `put` refuses private, no-store, and oversized responses silently, and `get` never returns one, even when the entry was stored before those checks existed.

## Vary

`src/response_cache.rs` records the `Vary` names of a stored response and SHA-256 hashes of the request values seen at store time, never the values themselves: a `Vary: X-Api-Key` response must not persist the key. Entries stored before 0.3.0 hold plain values and miss once. On a hit it compares the current request's values with the stored ones:

```rust
// The pricing page varies by language.
GET /pricing, Accept-Language: en -> 200, X-Cache: MISS (stores the English copy)
GET /pricing, Accept-Language: fr -> 200, X-Cache: MISS (a different variant)
GET /pricing, Accept-Language: en -> 200, X-Cache: HIT (the English copy again)
```

A mismatch is a miss, and the new variant overwrites the stored one. Two variants of one URL therefore share a single key slot: correct, but thrashy when variants alternate on every request. If a page varies by language, currency, or tenant, expect the entry to be re-stored often. `Vary: *` is never stored, because no request can prove it matches.

## Per-route lifetimes

`src/middleware.rs` also ships a struct middleware with its own lifetime, upstream's `CacheResponse::for(...)`. Use it when one group of pages needs a shorter or longer TTL than the configured one:

```rust
use std::time::Duration;
use rupirate::response_cache::CacheResponse;

Application::configure()
    .with_middleware(|middleware, _| {
        middleware.web(|web| {
            web.append(CacheResponse::for_lifetime(Duration::from_secs(600)));
        });
    });
```

The given lifetime caps the configured TTL for those routes, and a response's own `s-maxage` or `max-age` can cap it further. Your pricing page keeps the configured week when you use `cache_response`, and 10 minutes when you use the struct above.

## Opting out

`src/middleware.rs` ships `do_not_cache_response`, upstream's `DoNotCacheResponse`. Put it on a route that must never be cached:

```rust
use rupirate::response_cache::{cache_response, do_not_cache_response};

Application::configure()
    .with_middleware(|middleware, _| {
        middleware.web(|web| {
            web.append(do_not_cache_response);
            web.append(cache_response);
        });
    });
```

Order decides what it disables. Ordered before `cache_response`, it disables reads and writes: a stored entry is not served and nothing is stored. Nested inside `cache_response` (ordered after it), it vetoes writes only: a stored entry is still served, because a hit skips inner middleware entirely, but a miss is never stored.

## Bypass header and excluded headers

`src/response_cache.rs` checks two more ways to keep a request out of the cache. Both bypass reads and writes.

### Bypass header

Set both variables, and a request carrying that header with that value bypasses the cache:

```sh
CACHE_BYPASS_HEADER_NAME=X-Cache-Bypass
CACHE_BYPASS_HEADER_VALUE=yes
```

```sh
curl -H "X-Cache-Bypass: yes" https://example.com/pricing
```

The header only works when both the name and the value are set, and the provider rejects a half-configured pair at boot. A different value does not bypass, and the comparison is constant-time. Use it to measure uncached performance or to force a fresh render while debugging.

### Excluded headers

Requests carrying any configured header bypass the cache. The default list keeps Livewire and Inertia requests out of the full-page cache:

```sh
RESPONSE_CACHE_EXCLUDED_REQUEST_HEADERS=X-Livewire,X-Livewire-Navigate,X-Inertia
```

Only the header's presence matters, not its value. Set the list empty to disable the check, but only when you know those requests are safe to cache. AJAX requests bypass separately, as upstream's default profile does.

## Minimum requests

`src/response_cache.rs` counts cacheable requests per key before the first store. The default of 1 stores on the first request:

```sh
RESPONSE_CACHE_MINIMUM_REQUESTS=2
```

With a minimum of 2, your pricing page renders from the handler twice and is stored on the second request. The third request is a hit. The counter lives in the same store as the entries, under a hashed key, and expires with the configured TTL. Use a minimum above 1 to keep one-off pages out of the cache.

## Debug headers

`src/response_cache.rs` stamps every stored entry with the time it was stored. Turn on debug headers to see it:

```sh
RESPONSE_CACHE_DEBUG_HEADERS=true
```

```sh
# A hit carries all three headers; a miss carries none of them.
GET /pricing -> 200, X-Cache: HIT
  X-Cache-Time: 1796220000
  X-Cache-Age: 42
  X-Cache-Key: response-cache:GET:https://example.com/pricing
```

`X-Cache-Time` is the unix time the entry was stored. `X-Cache-Age` is the seconds since then, on hits only. `X-Cache-Key` is the key that hit, on hits only, and it is skipped when the URL is not a valid header value. The `X-Cache: HIT|MISS` header is separate and is controlled by `RESPONSE_CACHE_HEADER`.

## Events

`src/events.rs` dispatches four events you can listen for, upstream's `ResponseCacheHit`, `CacheMissed`, `ClearingResponseCache`, and `ClearedResponseCache`, plus `ClearingResponseCacheFailed` when a clear fails:

```rust
use laravel::event::Event;
use rupirate::response_cache::{CacheMissed, ResponseCacheHit};

async fn on_hit(event: Event<ResponseCacheHit>) {
    // event.key, event.url, event.age_secs
}

async fn on_miss(event: Event<CacheMissed>) {
    // event.key, event.url
}
```

Register listeners with `with_events` in `src/app.rs`:

```rust
Application::configure()
    .with_events(|events, _| {
        events.listen(on_hit);
        events.listen(on_miss);
    });
```

The miss event fires for every cacheable request that runs its handler. The hit event fires when a stored response is served. Dispatching never fails a request: a listener failure, or dispatching outside an application scope, is swallowed on purpose.

## Replacers

`src/replacer.rs` rewrites dynamic parts of a cached response around storage, upstream's `Replacer` interface. A replacer runs twice: `prepare` swaps a per-request value for a placeholder before the response is stored, and `replace` swaps the placeholder for the current request's value when the stored copy is served. The stored entry itself is never mutated on a hit.

The built-in replacer handles CSRF tokens:

```rust
use rupirate::response_cache::{CsrfTokenReplacer, ResponseCache, ResponseCacheConfig};

let cache = ResponseCache::new(app.config().section::<ResponseCacheConfig>())
    .with_replacer(CsrfTokenReplacer);
app.instance(cache);
```

`CsrfTokenReplacer` swaps the session CSRF token for the placeholder `__RUPIRATE_RESPONSE_CACHE_CSRF_TOKEN__` at store time and back at serve time, so one visitor's token is never served to another. It is a no-op when the request has no session. It rarely fires in practice: responses that set a cookie are never cached, and requests carrying a cookie never read the cache, so a page that carries a token usually never reaches the store.

Write your own replacer by implementing the trait:

```rust
use rupirate::response_cache::{CachedResponse, Replacer};

#[derive(Debug)]
struct VersionReplacer;

impl Replacer for VersionReplacer {
    fn prepare(&self, response: &mut CachedResponse) {
        // Swap a per-request value for a placeholder in response.body.
    }

    fn replace(&self, response: &mut CachedResponse) {
        // Swap the placeholder back in the served copy.
    }
}
```

Replacers read per-request values from the current context, for example `laravel::session::csrf_token()`, because the middleware has already passed the request on by the time the response comes back. Register them with `ResponseCache::with_replacer` and bind the customised service with `app.instance(...)` in `with_services`, as above.

## The ResponseCache service

`src/response_cache.rs` holds the service the middleware uses. Resolve it anywhere to warm, inspect, forget, or flush entries:

```rust
use laravel::container::Inject;
use rupirate::response_cache::ResponseCache;

async fn warm(cache: Inject<ResponseCache>) -> laravel::Result<()> {
    let key = cache.key_for_url("GET", "https://example.com/pricing");
    let cached = cache.get(&key).await?;
    Ok(())
}
```

| Method | What it does |
|---|---|
| `key_for(&request)` | The key for a request: method, full URL, hashed query string. |
| `key_for_url(method, url)` | The key for a method and URL string. |
| `get(&key)` | The stored response, or `None`. Never returns a private, no-store, or `Vary: *` entry. |
| `has(&key)` | `true` when a usable stored response exists. |
| `put(&key, &response)` | Stores the response for its effective TTL. Refuses private, no-store, and oversized responses. |
| `put_with_ttl(&key, &response, ttl)` | Stores with `ttl` as the default instead of the configured TTL. |
| `forget(&key)` | Removes one entry. Returns `true` when something was removed. |
| `forget_request(&request)` | Removes the entry for a request's URL. |
| `forget_url(url)` | Removes the GET and HEAD entries for a URL. |
| `flush()` | Clears every cached response. Dispatches the clearing events. |
| `clear()` | The same as `flush`, upstream's name. |
| `is_enabled()` / `enable()` / `disable()` | Reads or flips the runtime switch. Disabling stops serving and storing. |
| `ttl()` | The configured TTL, before a response's own `max-age` caps it. |
| `store_name()` | The named store, or `None` for the default store. |
| `prefix()` | The key prefix. |
| `minimum_requests()` | The minimum-requests gate. |
| `adds_cache_header()` / `debug_headers()` | Whether the `X-Cache` and debug headers are added. |
| `max_body_bytes()` | The body size cap. |
| `with_replacer(replacer)` | Returns the service with one more replacer registered. |
| `is_cacheable_method(&request)` | `true` for GET and HEAD only. |
| `is_cacheable_request(auth, cookie)` | `true` when the request carries no credentials. |
| `is_cacheable_status(status)` | `true` for 200 only. |
| `is_bypassed(&request)` | `true` for bypass header, excluded headers, AJAX, or request `no-cache`. |

A stored entry that cannot be rebuilt is treated as a miss: a bad status or a bad header name in a directly stored entry never panics the worker.

## Commands

`src/commands.rs` registers two commands:

| Command | What it does |
|---|---|
| `laravel response-cache:clear` | Flushes the response cache. |
| `laravel response-cache:forget <url>` | Forgets the GET and HEAD entries for one URL. |

```sh
laravel response-cache:clear
laravel response-cache:forget https://example.com/pricing
```

The forget command rebuilds the key from the URL you pass, with the same query hashing as the middleware, so forget the URL exactly as visitors request it. A URL with tracking parameters forgets the clean entry, because those parameters are ignored in the key.

## Invalidation

You invalidate in three ways. Forget one page when its content changes, flush everything when you deploy, and scope the flush when you share the store.

```rust
// One page changed: forget it, and the next visitor renders it fresh.
cache.forget_url("https://example.com/pricing").await?;

// A deploy changed every page: clear the whole response cache.
cache.clear().await?;
```

`clear` flushes the configured store when one is set. Without a configured store it flushes the whole default cache store, including entries other packages wrote, because the framework has no cache tags and no key listing to scope the flush with. Point `RESPONSE_CACHE_DRIVER` at a dedicated store when the clear must touch response entries only:

```sh
RESPONSE_CACHE_DRIVER=response-cache
```

The store must exist in your cache configuration. An unknown store name makes cache operations fail, and the middleware treats those failures as misses.

A slow miss that started before a `forget` or `flush` in the same process cannot store its stale response over the invalidation: entries carry an expiry stamp, and a store whose response predates the invalidation is refused. The same race across processes cannot be closed without a shared generation counter, so a multi-process deployment can still see one stale store land after a forget.

## Configuration

`src/config.rs` holds every setting. Each one reads one environment variable:

| Setting | Env | Default |
|---|---|---|
| `enabled` | `RESPONSE_CACHE_ENABLED` | `true` |
| `ttl_secs` | `RESPONSE_CACHE_LIFETIME` | `604800` (one week) |
| `prefix` | `RESPONSE_CACHE_PREFIX` | `response-cache` |
| `add_cache_header` | `RESPONSE_CACHE_HEADER` | `true` |
| `max_body_bytes` | `RESPONSE_CACHE_MAX_BODY_BYTES` | `16777216` (16 MiB) |
| `store` | `RESPONSE_CACHE_DRIVER` | unset (the default store) |
| `debug_headers` | `RESPONSE_CACHE_DEBUG_HEADERS` | `false` |
| `bypass_header_name` | `CACHE_BYPASS_HEADER_NAME` | unset |
| `bypass_header_value` | `CACHE_BYPASS_HEADER_VALUE` | unset |
| `excluded_request_headers` | `RESPONSE_CACHE_EXCLUDED_REQUEST_HEADERS` | `X-Livewire`, `X-Livewire-Navigate`, `X-Inertia` |
| `ignored_query_parameters` | `RESPONSE_CACHE_IGNORED_QUERY_PARAMETERS` | `utm_source`, `utm_medium`, `utm_campaign`, `utm_term`, `utm_content`, `gclid`, `fbclid` |
| `minimum_requests` | `RESPONSE_CACHE_MINIMUM_REQUESTS` | `1` |

The defaults for the TTL, the ignored parameters, and the excluded headers follow upstream. The bypass header only activates when both its name and its value are set.

## Limitations

- Authenticated requests bypass the cache entirely. Upstream gives logged-in users each their own cache through a profile suffix, but this crate cannot resolve your application's user type generically, so the safe default is to bypass.
- `clear` flushes the configured store, or the whole default store when no store is configured. The framework has no cache tags and no key listing, so a scoped flush without a dedicated store cannot be built.
- Flexible (stale-while-revalidate) caching is not supported. Upstream serves the stale entry after the lifetime expires while refreshing in the background, but the framework gives the middleware no way to re-run a handler outside a request.
- Two variants of one URL overwrite each other in the single key slot. A page that varies by language, currency, or tenant stays correct, but the entry is re-stored whenever the variant changes.
- All `200` responses are cached, not only text-based content as upstream's default profile does. A binary `200` is safe to share under the same key rules, so the crate caches it.
- Concurrent misses each run the handler. There is no stampede protection around a cold entry.
- Event URLs carry no query string, so signed-URL tokens never reach listeners or logs through an event.
- Database proofs are SQLite only. Redis is never tested live.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-response-cache/LICENSE).
