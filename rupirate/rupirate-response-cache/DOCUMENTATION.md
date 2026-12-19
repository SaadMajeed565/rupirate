# rupirate-response-cache

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Caching a Response](#caching-a-response)
- [Cache Keys](#cache-keys)
- [What Is Never Cached](#what-is-never-cached)
  - [Requests that bypass](#requests-that-bypass)
  - [Responses that are refused](#responses-that-are-refused)
- [Lifetimes](#lifetimes)
  - [Per-route lifetimes](#per-route-lifetimes)
  - [Response cache headers](#response-cache-headers)
- [Vary](#vary)
- [Opting Out](#opting-out)
- [Bypass Header and Excluded Headers](#bypass-header-and-excluded-headers)
  - [Bypass header](#bypass-header)
  - [Excluded headers](#excluded-headers)
- [Minimum Requests](#minimum-requests)
- [Debug Headers](#debug-headers)
- [Events](#events)
- [Replacers](#replacers)
  - [The CSRF token replacer](#the-csrf-token-replacer)
  - [Your own replacer](#your-own-replacer)
- [The ResponseCache Service](#the-responsecache-service)
- [Commands](#commands)
- [Invalidation](#invalidation)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Middleware](#middleware)
  - [ResponseCache](#responsecache)
  - [CachedResponse](#cachedresponse)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-response-cache` is full-page response caching for your Laravel Rust application. The middleware stores successful public GET and HEAD responses in your application cache and serves them again on repeat requests. Your handler runs once per page per lifetime instead of once per visitor.

The core pieces are:

- **`cache_response`**, the middleware. Append it to a route group and public pages cache themselves.
- **`CacheResponse`**, the same middleware as a struct with a per-route lifetime.
- **`do_not_cache_response`**, the opt-out middleware for routes that must never be cached.
- **`ResponseCache`**, the service behind the middleware: keys, storage, forgetting, and clearing, for your own code.
- **`CachedResponse`**, one stored response: status, headers, body, and its `Vary` state.
- **`Replacer`** and **`CsrfTokenReplacer`**, for dynamic parts of a cached page that must change per request.
- **Events** for hits, misses, and clearing, and two console commands.

The safety rules are the point. The cache key is method, URL, and query hash, with nothing about the visitor in it, so the package is strict about what may enter or leave the shared cache. Credentialed requests never read or write it. Responses that set a cookie, or are marked private or no-store, are never stored or served. A signed-in user's page cannot be served to the next guest asking for the same URL.

A cache failure never fails the request. A missed lookup runs the handler, and a failed store is ignored.

This guide uses one example throughout: a shop with public product pages. `GET /products/42` is the same page for every anonymous visitor, so it caches well. The account pages are signed-in and never cache. Swap in your own pages. The flow stays the same.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["response_cache"] }
```

```bash
# Or with cargo:
cargo add rupirate --features response_cache
```

Or install the crate directly:

```toml
[dependencies]
rupirate-response-cache = "0.3.1"
```

Examples in this guide use the facade paths (`rupirate::response_cache::...`). If you installed the crate directly, use `rupirate_response_cache::...` instead. Everything else is identical.

Register the provider, then append the middleware to the route group you want cached. The provider lives in `src/provider.rs`. Providers cannot register middleware themselves, so both steps are yours:

```rust
use laravel::Application;
use rupirate::response_cache::{cache_response, ResponseCacheServiceProvider};

fn app() {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(cache_response);
            });
        });
}
```

The provider discovers the `RESPONSE_CACHE_*` configuration, registers the `ResponseCache` service and the console commands, and validates the configuration at boot. A typo, such as a bypass header name without its value, fails startup instead of the first request. There are no migrations. Entries live in your application cache, in the default store unless `RESPONSE_CACHE_DRIVER` names a dedicated one.

**Warning:** Prefer the middleware on public, anonymous route groups. Do not append it to a whole `web` group that serves signed-in pages unless you have checked what those pages return to anonymous visitors. The safety rules refuse credentialed requests and private responses, but a public page that changes per visitor without cookies or headers to vary on will be shared exactly as cached.

## Getting Started

With the middleware on the shop's public pages, the first anonymous request for a product page runs the handler and stores the response. The next one is served from the cache:

```bash
curl -i https://shop.example.com/products/42
# X-Cache: MISS

curl -i https://shop.example.com/products/42
# X-Cache: HIT
# Age: 3
```

The `X-Cache` header marks misses and hits, and a hit carries an `Age` header with the seconds since the entry was stored. Turn the header off with `RESPONSE_CACHE_HEADER=false` if you do not want visitors to see it.

Entries live for `RESPONSE_CACHE_LIFETIME` seconds, one week by default, unless the response's own cache headers cap the lifetime sooner. When a product changes, forget its page:

```bash
cargo run -- response-cache:forget https://shop.example.com/products/42
```

Or clear the whole cache on deploy:

```bash
cargo run -- response-cache:clear
```

The rest of this guide takes each rule in turn, using the same shop.

## Caching a Response

The middleware in `src/middleware.rs` runs in this order:

1. If the cache is disabled, the route opted out, the method is not GET or HEAD, the request carries credentials, or the request bypasses for another reason below, the request passes straight to the handler. Nothing is read or stored, and no `X-Cache` header is added.
2. Otherwise the middleware builds the cache key and looks the entry up. A usable entry whose `Vary` values match the request is served as a hit, with replacers applied to a copy. The handler and the inner middleware do not run.
3. On a miss, the handler runs. The response body is buffered up to `RESPONSE_CACHE_MAX_BODY_BYTES`. A cacheable response is stored, and the response goes out with `X-Cache: MISS`.

```mermaid
flowchart LR
    R[Anonymous GET] --> K[Build cache key]
    K --> L{Entry stored?}
    L -->|yes, Vary matches| H[Serve hit, X-Cache: HIT]
    L -->|no| M[Run handler]
    M --> S{Response cacheable?}
    S -->|yes| T[Store entry]
    S -->|no| P[Pass through]
    T --> P
```

A stored entry that cannot be rebuilt into a response, because it was stored by hand or by an older version, is treated as a miss instead of failing the request. Entries also carry an expiry stamp, so an entry the store kept past its TTL is never served.

Conditional requests work on hits. When the stored response carries an `ETag` and the request's `If-None-Match` matches it, the middleware answers `304` with the cache headers the `200` would have carried, instead of serving the whole page.

## Cache Keys

A key is the configured prefix, the method, the normalized URL, and, when the query string has anything left after ignored parameters are stripped, a SHA-256 hash of the canonical query string:

```text
response-cache:GET:https://shop.example.com/products/42
response-cache:GET:https://shop.example.com/products?page=2   (query hashed)
```

GET and HEAD are different keys, so the two methods cache separately. `forget_url` forgets both.

Normalization makes spelling variants of one page share one entry, and one `forget`:

- Scheme and host lowercase. Default ports and a trailing root dot on the host drop.
- Dot segments resolve, backslash separators key like slashes, and percent escapes of unreserved characters decode, so `%7E` and `~` are one page.
- The fragment never keys. Fragments do not reach a server anyway.
- Query pairs percent-decode, sort, and hash, so `?b=2&a=1` and `?a=1&b=2` are one entry, and `a=%31` keys with `a=1`. Secrets in the query never appear in the key, only their hash does.
- Tracking parameters strip before hashing. The defaults are `utm_source`, `utm_medium`, `utm_campaign`, `utm_term`, `utm_content`, `gclid`, and `fbclid`, matched case-insensitively after decoding, so `utm%5Fsource=x` is still a tracking parameter. A request carrying only tracking parameters keys with the bare URL.
- A path longer than 160 characters hashes, so keys stay bounded.

Read a key yourself through the service, for debugging or for storing an entry by hand:

```rust
use rupirate::response_cache::ResponseCache;

fn product_key(cache: &ResponseCache) -> String {
    cache.key_for_url("GET", "https://shop.example.com/products/42?utm_source=newsletter")
}
```

The tracking parameter strips, so this is the same key the middleware builds for the bare product URL. `cache.key_for(&request)` builds the key for a live request.

## What Is Never Cached

### Requests that bypass

A bypassing request reads nothing, stores nothing, and gets no `X-Cache` header. The handler always runs. These requests bypass:

| Request | Why |
|---|---|
| Any method but GET and HEAD | Only safe, bodyless reads cache. |
| Carrying an `Authorization` or `Cookie` header | The key has nothing about the visitor in it. A credentialed request must never read a shared entry or write one. Blank header values do not count. |
| Carrying an API key header: `X-Api-Key`, `Api-Key`, `X-Auth-Token`, or `X-Access-Token` | The same credential rule, for header-based auth. |
| AJAX requests | Partial responses are not full pages. |
| Carrying a `Range` header | A partial response must not become the whole cached page. |
| `Cache-Control: no-cache`, `no-store`, or `max-age=0`, or `Pragma: no-cache` | The client asked for a fresh response. |
| Carrying an excluded header, by default `X-Livewire`, `X-Livewire-Navigate`, or `X-Inertia` | Framework partial-navigation requests are not full pages. See the bypass section below. |
| Carrying the configured bypass header with its value | Your own escape hatch, for health checks and cache warming. |
| On a route with `do_not_cache_response` before the cache middleware | The route opted out. |

### Responses that are refused

A refused response goes to the visitor as normal. It is simply not stored, and the response carries `X-Cache: MISS`:

| Response | Why |
|---|---|
| Any status but `200` | Redirects, errors, and partial content always run the handler. |
| Setting a cookie | It belongs to one visitor. The response is judged on its raw headers, before anything is stripped. |
| `Cache-Control: private` | Marked for one user. Never shared. |
| `Cache-Control: no-store` or `no-cache` | The response forbids storage, including the field-name form `no-cache="Set-Cookie"`. |
| `Vary: *` | It varies by everything. No request can prove it matches. |
| `s-maxage=0` or `max-age=0`, or an invalid value such as `max-age=soon` | Zero means do not store. An invalid value refuses storage instead of falling back to the week-long default. |
| `Expires` in the past, or unparseable, with no `max-age` to override it | Already stale. |
| A content-encoded body without `Vary: Accept-Encoding` | It would be served to clients that cannot decode it. |
| A body over `RESPONSE_CACHE_MAX_BODY_BYTES`, 16 MiB by default | Oversized responses pass through whole and uncached, instead of using unbounded memory. |
| A body already containing the CSRF placeholder | A token would be injected into it on every hit. See Replacers. |

Stored entries never replay hop-by-hop or framing headers. `Connection` and the headers it names, `Transfer-Encoding`, `Content-Length`, `Keep-Alive`, `Proxy-*`, `TE`, `Trailer`, `Upgrade`, and `Set-Cookie` strip at store time and again at serve time, so an entry stored by hand or by an older version cannot replay them.

## Lifetimes

The configured lifetime is `RESPONSE_CACHE_LIFETIME` seconds, 604800 (one week) by default. Two things cap it: a per-route lifetime, and the response's own cache headers. The shortest cap wins.

### Per-route lifetimes

`CacheResponse::for_lifetime` is the middleware as a struct with its own lifetime. Use it when one group of pages needs a shorter or longer TTL than the configured one. The shop's product pages change prices during the day, so they cache for ten minutes:

```rust
use std::time::Duration;

use laravel::Application;
use rupirate::response_cache::{CacheResponse, ResponseCacheServiceProvider};

fn app() {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(CacheResponse::for_lifetime(Duration::from_secs(600)));
            });
        });
}
```

The per-route lifetime caps the configured TTL for the routes the middleware is applied to. A response's own `s-maxage` or `max-age` can cap it further. `middleware.lifetime()` returns the lifetime a `CacheResponse` stores entries for.

### Response cache headers

A shared cache honors `s-maxage` over `max-age`. Either one caps the configured lifetime, so a product page that answers `Cache-Control: public, s-maxage=300` stores for five minutes even when the configured lifetime is a week. Whitespace around the `=` is legal and handled: `max-age = 60` caps at a minute.

With neither directive, a future `Expires` caps the lifetime the same way. An `Expires` in the past refuses storage, as the table above says.

Check what a response would store for, through `CachedResponse`:

```rust
use std::time::Duration;

use rupirate::response_cache::CachedResponse;

fn stored_for() -> Option<Duration> {
    let response = CachedResponse::new(
        200,
        vec![("cache-control".to_string(), "public, s-maxage=300".to_string())],
        b"<html>product 42</html>".to_vec(),
    );
    response.effective_ttl(Duration::from_secs(604_800))
}
```

This returns five minutes: the response's `s-maxage` caps the week-long default. It returns `None` when the response must not be stored at all.

## Vary

When a response carries a `Vary` header, the entry records the varied header names and hashes of the values the storing request carried. A later request hits only when it carries the same values for every varied header. A mismatch is a miss, and the handler runs.

Values are hashed, never stored in plain text. A `Vary: X-Api-Key` response must not persist the key in the cache. Multi-value headers vary on the whole set of values.

One entry exists per URL, so a varying page holds one variant at a time. When a request with different varied values misses and its response stores, it replaces the entry. Pages that vary by a few stable values, such as `Accept-Language` with two languages, still cache. Pages that vary by something unique per visitor thrash the entry and gain nothing. Refuse those with `Cache-Control: private` or the opt-out middleware.

`Vary: *` is refused outright, as the table above says.

## Opting Out

`do_not_cache_response` opts a route out. Ordered before `cache_response`, it disables reads and writes for the route:

```rust
use laravel::Application;
use rupirate::response_cache::{
    cache_response, do_not_cache_response, ResponseCacheServiceProvider,
};

fn app() {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(do_not_cache_response);
                web.append(cache_response);
            });
        });
}
```

Order matters. Nested inside the cache middleware, ordered after it, the opt-out vetoes writes only, because a hit skips inner middleware entirely. Put it first when the route must never be served from the cache either.

## Bypass Header and Excluded Headers

### Bypass header

Configure a header name and value, and a request carrying that header with that value bypasses the cache entirely, reads and writes:

```bash
CACHE_BYPASS_HEADER_NAME=X-Cache-Bypass
CACHE_BYPASS_HEADER_VALUE=replace-with-a-secret-value
```

```bash
curl -H "X-Cache-Bypass: replace-with-a-secret-value" https://shop.example.com/products/42
```

Use it for health checks that must reach the handler, and for warming or inspecting the origin. The value compares in constant time. Treat it as a secret: anyone holding it can force origin traffic.

Both settings must be set together. A name without a value, or the reverse, fails the boot, because a half-configured bypass is silently inactive otherwise and reads as "the bypass does not work" in production.

### Excluded headers

`RESPONSE_CACHE_EXCLUDED_REQUEST_HEADERS` lists request headers whose presence bypasses the cache. The defaults keep Livewire and Inertia partial-navigation requests out of the full-page cache:

```bash
RESPONSE_CACHE_EXCLUDED_REQUEST_HEADERS=X-Livewire,X-Livewire-Navigate,X-Inertia
```

Only the header's presence matters, not its value. Add your own partial-response headers to the list. Set the list empty to disable the check, but only when you know those requests are safe to cache. AJAX requests bypass separately, whatever this list says.

## Minimum Requests

`RESPONSE_CACHE_MINIMUM_REQUESTS` is how many cacheable requests must arrive before the first store. The default, `1`, stores on the first request.

Raise it when your cache fills with one-off URLs, such as crawler traffic over a long product catalog. With a minimum of 3, a page stores only on its third cacheable request. The first two run the handler and store nothing:

```bash
RESPONSE_CACHE_MINIMUM_REQUESTS=3
```

The counter lives in the cache store beside the entries, keyed by a hash of the entry key, and expires with the configured lifetime. Forgetting a URL removes its counter too. Admission is checked at store time, after the handler runs, so a page below the threshold still answers normally with `X-Cache: MISS`.

## Debug Headers

`RESPONSE_CACHE_DEBUG_HEADERS=true` adds three headers to hits:

| Header | Value |
|---|---|
| `X-Cache-Time` | When the entry was stored, Unix seconds. |
| `X-Cache-Age` | Seconds since the entry was stored. |
| `X-Cache-Key` | The cache key that hit. |

A miss carries none of them. The key header is skipped when the key cannot be a header value, rather than turning a hit into a miss. Debug headers expose your key structure and page ages. Turn them on while diagnosing, and off again after.

## Events

The package dispatches framework events you can listen for, in `src/events.rs`:

| Event | Fields | When |
|---|---|---|
| `ResponseCacheHit` | `key`, `url`, `age_secs` | A cached response was served, including a `304` answer. |
| `CacheMissed` | `key`, `url` | A cacheable request found no usable cached response. |
| `ClearingResponseCache` | none | The cache is about to be cleared. |
| `ClearedResponseCache` | none | The cache was cleared. |
| `ClearingResponseCacheFailed` | `error` | Clearing failed. |

Listen with `with_events`:

```rust
use laravel::event::Event;
use laravel::Application;
use rupirate::response_cache::ResponseCacheHit;

async fn count_hit(event: Event<ResponseCacheHit>) {
    println!("hit {} aged {}s", event.key, event.age_secs);
}

fn app() {
    Application::configure().with_events(|events, _| {
        events.listen(count_hit);
    });
}
```

Event URLs have credentials and query strings removed before dispatch, so a listener cannot log a secret from a URL. Dispatching never fails a request or a command. A listener failure, or dispatching outside an application scope, is swallowed. Cache observability must never break the request that triggered it.

## Replacers

Replacers rewrite dynamic parts of a cached response, in `src/replacer.rs`. A replacer runs twice. `prepare` runs on the response just before it is stored, swapping a per-request value for a placeholder. `replace` runs on a copy of the stored response when it is served, swapping the placeholder for the current request's value. The stored entry itself is never mutated on a hit.

Replacers read per-request values from the current context, because the middleware has already passed the request on by the time the response comes back.

### The CSRF token replacer

A cached page that carries the session's CSRF token must not serve one visitor's token to another. `CsrfTokenReplacer` swaps the token for a placeholder at store time and swaps the current request's token back in at serve time.

This only fires when a page carries a token without setting a cookie. Responses that set a cookie are never cached, and requests carrying a cookie never read the cache. When the request has no session, the replacer is a no-op. A page already containing the placeholder is refused at store time, so a token is never injected into a page that merely mentions the placeholder text.

Register replacers on a customized `ResponseCache` service and bind it in the application. The provider does not resolve the service at boot, so your binding wins:

```rust
use laravel::Application;
use rupirate::response_cache::{
    CsrfTokenReplacer, ResponseCache, ResponseCacheConfig, ResponseCacheServiceProvider,
};

fn app() {
    Application::configure()
        .with_providers(|providers| {
            providers.add(ResponseCacheServiceProvider);
        })
        .with_services(|app| {
            let cache = ResponseCache::new(app.config().section::<ResponseCacheConfig>())
                .with_replacer(CsrfTokenReplacer);
            app.instance(cache);
        });
}
```

### Your own replacer

Implement `Replacer` for any per-request value in a cached page, such as a greeting name read from the session. The trait requires `Debug`, `Send`, and `Sync`:

```rust
use rupirate::response_cache::{CachedResponse, Replacer};

const NAME_PLACEHOLDER: &str = "__SHOP_VISITOR_NAME__";

#[derive(Debug)]
struct VisitorNameReplacer {
    current_name: String,
}

impl Replacer for VisitorNameReplacer {
    fn prepare(&self, response: &mut CachedResponse) {
        let body = String::from_utf8_lossy(&response.body).replace(&self.current_name, NAME_PLACEHOLDER);
        response.body = body.into_bytes();
    }

    fn replace(&self, response: &mut CachedResponse) {
        let body = String::from_utf8_lossy(&response.body).replace(NAME_PLACEHOLDER, &self.current_name);
        response.body = body.into_bytes();
    }
}
```

In a real replacer, read the current value from the request context inside each method, the way `CsrfTokenReplacer` reads the session token, rather than capturing one visitor's value at construction. Make the placeholder long and namespaced so it does not occur in a normal page.

## The ResponseCache Service

`ResponseCache` in `src/response_cache.rs` is the service behind the middleware. Resolve it from the container, or build it from a `ResponseCacheConfig` value with `ResponseCache::new(&config)`.

Forget one page where its content changes:

```rust
use laravel::container::Inject;
use rupirate::response_cache::ResponseCache;

async fn product_changed(cache: Inject<ResponseCache>) -> laravel::Result<()> {
    let forgotten = cache
        .forget_url("https://shop.example.com/products/42")
        .await?;
    println!("forgotten: {forgotten}");
    Ok(())
}
```

`forget_url` forgets both the GET and HEAD entries and returns whether either existed. `forget(key)` forgets one key, and `forget_request(&request)` forgets the entry for a live request.

Store and read entries by hand when you render a page outside a request, such as warming the cache after a deploy:

```rust
use rupirate::response_cache::{CachedResponse, ResponseCache};

async fn warm_product(cache: &ResponseCache, html: Vec<u8>) -> laravel::Result<()> {
    let key = cache.key_for_url("GET", "https://shop.example.com/products/42");
    let response = CachedResponse::new(
        200,
        vec![("content-type".to_string(), "text/html".to_string())],
        html,
    );
    cache.put(&key, &response).await?;
    println!("stored: {}", cache.has(&key).await?);
    Ok(())
}
```

`put` stores for the configured lifetime and `put_with_ttl` for a lifetime you pass. Both refuse silently, storing nothing, when the cache is disabled, the response is not cacheable, the body is oversized, or the response's own headers forbid storage. `get(key)` returns the entry only when it is cacheable, unexpired, and within the body cap. A hand-stored entry goes through the same checks as a middleware-stored one.

Turn the cache off and on at runtime with `disable()` and `enable()`. The switch is shared across clones of the service, so disabling takes effect for the middleware immediately. `is_enabled()` reports it. This is the emergency lever when a bad page is cached everywhere and clearing is not fast enough.

Read the settings back with `ttl()`, `prefix()`, `store_name()`, `adds_cache_header()`, `debug_headers()`, `max_body_bytes()`, and `minimum_requests()`.

## Commands

| Command | What it does |
|---|---|
| `cargo run -- response-cache:clear` | Clear the whole response cache. Prints `Response cache cleared.` |
| `cargo run -- response-cache:forget <url>` | Forget the cached response for one URL, both GET and HEAD entries. |

```bash
cargo run -- response-cache:forget https://shop.example.com/products/42
cargo run -- response-cache:clear
```

**Warning:** Clearing flushes the whole cache store the package uses, not only response-cache keys. Point `RESPONSE_CACHE_DRIVER` at a dedicated store when `response-cache:clear` must not wipe the rest of your application's cache. The same applies to `cache.flush()` and `cache.clear()` in code.

## Invalidation

Forgetting is race-safe within one process. A store that started before a forget, because its handler was still running when you forgot the page, is refused instead of overwriting the forget. The same guard covers a flush: entries stamped before the flush do not store after it.

The guard is in-process state. In a fleet, a forget on one instance does not stop a slow handler on another instance from storing the page it rendered before the forget. The entry then lives until its lifetime ends or the next forget. Short per-route lifetimes on pages that change often keep that window small.

Expiry is enforced twice: the store TTL, and the expiry stamp on the entry itself. An entry a store kept past its TTL, or one restored from a backup, is never served past its stamp.

## Configuration

Configuration lives in `src/config.rs`, read from the environment into `ResponseCacheConfig`. The provider validates it at boot: a blank prefix, a zero lifetime, a zero body cap, a zero minimum, an empty store name, an invalid excluded header name, or a half-configured bypass header fails startup with the problem named.

| Env var | Default | Effect |
|---|---|---|
| `RESPONSE_CACHE_ENABLED` | `true` | Master switch. When `false`, the middleware passes everything through and stores nothing. |
| `RESPONSE_CACHE_LIFETIME` | `604800` | How long a cached response lives, in seconds. At least 1. |
| `RESPONSE_CACHE_PREFIX` | `response-cache` | Prefix for cache keys. Non-empty, without whitespace or control characters. |
| `RESPONSE_CACHE_HEADER` | `true` | Add an `X-Cache: HIT` or `MISS` header to responses. |
| `RESPONSE_CACHE_MAX_BODY_BYTES` | `16777216` | Largest response body the middleware buffers and caches, in bytes. Oversized responses pass through uncached. At least 1. |
| `RESPONSE_CACHE_DRIVER` | _(empty)_ | Named cache store to use. Empty uses the application's default store. |
| `RESPONSE_CACHE_DEBUG_HEADERS` | `false` | Add `X-Cache-Time`, `X-Cache-Age`, and `X-Cache-Key` headers to hits. |
| `CACHE_BYPASS_HEADER_NAME` | _(empty)_ | Bypass header name. Only active together with the value. |
| `CACHE_BYPASS_HEADER_VALUE` | _(empty)_ | Bypass header value. A request carrying the header with this value bypasses the cache entirely. |
| `RESPONSE_CACHE_EXCLUDED_REQUEST_HEADERS` | `X-Livewire,X-Livewire-Navigate,X-Inertia` | Request headers whose presence bypasses the cache, comma separated. |
| `RESPONSE_CACHE_IGNORED_QUERY_PARAMETERS` | `utm_source,utm_medium,utm_campaign,utm_term,utm_content,gclid,fbclid` | Query parameters stripped from the cache key, comma separated. |
| `RESPONSE_CACHE_MINIMUM_REQUESTS` | `1` | How many cacheable requests must arrive before the first store. At least 1. |

A shop tuning example: product pages for an hour, a dedicated store so clearing is safe, and a minimum of 3 requests before a long-tail product page earns an entry:

```bash
RESPONSE_CACHE_LIFETIME=3600
RESPONSE_CACHE_DRIVER=response-cache
RESPONSE_CACHE_MINIMUM_REQUESTS=3
```

The named store must exist in your application's cache configuration. An unknown store name fails when the cache is first used, and the middleware treats that as a miss rather than failing the request. Check the name when hits never arrive.

## API Reference

### Middleware

| Item | What it is |
|---|---|
| `cache_response` | The middleware function. Append it to a route group. |
| `CacheResponse::for_lifetime(duration)` | The middleware with a per-route lifetime cap. `lifetime()` reads it back. |
| `do_not_cache_response` | The opt-out middleware. Order it before `cache_response` to disable reads and writes. |
| `DoNotCache` | The marker the opt-out inserts on the request and response. |

### ResponseCache

`ResponseCache` lives in `src/response_cache.rs`.

| Method | What it does |
|---|---|
| `new(&config)` | Build from a `ResponseCacheConfig`. |
| `with_replacer(replacer)` | Add a replacer. Call more than once for several. |
| `is_enabled()`, `enable()`, `disable()` | The runtime master switch. |
| `key_for_url(method, url)` / `key_for(&request)` | Build a cache key. |
| `is_cacheable_method(&request)` | Whether the method is GET or HEAD. |
| `is_cacheable_request(authorization, cookie)` | Whether the request carries no credentials. |
| `is_bypassed(&request)` | Whether the request bypasses for a header or cache-control reason. |
| `is_cacheable_status(status)` | Whether the status is `200`. |
| `get(key)` / `has(key)` | Read an entry, when usable. |
| `put(key, &response)` / `put_with_ttl(key, &response, ttl)` | Store an entry, when cacheable. |
| `admit(key)` | Count one cacheable request toward the minimum. True when storing is allowed. |
| `forget(key)` / `forget_url(url)` / `forget_request(&request)` | Forget entries. Returns whether one existed. |
| `flush()` / `clear()` | Clear the whole store, with events. The same operation under two names. |
| `ttl()`, `prefix()`, `store_name()`, `adds_cache_header()`, `debug_headers()`, `max_body_bytes()`, `minimum_requests()` | Read the settings back. |

### CachedResponse

`CachedResponse` lives in `src/response_cache.rs`. Fields: `status`, `headers`, `body`, `cached_at`, `vary`, `vary_values`, and `expires_at`. It serializes with serde, which is how entries live in the cache store.

| Method | What it does |
|---|---|
| `new(status, headers, body)` | Build an entry, stamped with the current time. |
| `header(name)` | First value of a header, case-insensitive. |
| `age_secs()` | Seconds since the entry was stored. |
| `is_cacheable()` | Whether it may be stored and served: `200`, not no-store, not private, not `Vary: *`. |
| `is_no_store()` / `is_private()` / `is_vary_star()` | The individual refusals. |
| `is_expired()` | Whether the entry is past its expiry stamp. |
| `effective_ttl(default)` | The lifetime it may store for, or `None` when it must not store. |
| `strip_hop_by_hop()` | Remove framing and hop-by-hop headers, including `Set-Cookie`. |
| `capture_vary(request_headers, response_headers)` | The `Vary` names and hashed values to store. |
| `vary_matches(request_headers)` | Whether a request carries the stored variant's values. |

## Limitations

- Only `200` responses to GET and HEAD requests are cached. Redirects, errors, and other statuses always run the handler.
- Requests carrying credentials never read or write the cache, so signed-in visitors always get a fresh page. There is no per-user response caching.
- One entry per URL. A varying page holds one variant at a time, and a page that varies per visitor gains nothing.
- Clearing flushes the whole cache store the package uses. Use a dedicated store to keep clearing safe.
- The forget race guard is in-process. Across a fleet, a slow handler on another instance can store a page rendered before a forget, until its lifetime ends or the next forget.
- The cache is only as shared as your cache store. A per-process memory store caches per process, not across your fleet, and entries die with the process.
- Bodies are buffered in memory up to the cap on a miss. A page near the 16 MiB default costs that memory per concurrent miss. Lower `RESPONSE_CACHE_MAX_BODY_BYTES` for large pages.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-response-cache/LICENSE).
