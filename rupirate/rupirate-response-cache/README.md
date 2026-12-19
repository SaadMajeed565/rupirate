# rupirate-response-cache

[![crates.io](https://img.shields.io/crates/v/rupirate-response-cache.svg)](https://crates.io/crates/rupirate-response-cache)
[![downloads](https://img.shields.io/crates/d/rupirate-response-cache.svg)](https://crates.io/crates/rupirate-response-cache)
[![license](https://img.shields.io/crates/l/rupirate-response-cache.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-response-cache/LICENSE)
[![docs.rs](https://docs.rs/rupirate-response-cache/badge.svg)](https://docs.rs/rupirate-response-cache)

Full-page response caching for Laravel Rust. The middleware stores successful public GET and HEAD responses in your application cache and serves them again on repeat requests, with an `X-Cache: HIT` header, for up to a week by default. Your handler runs once per page per lifetime instead of once per visitor, and the safety rules are built in: credentialed requests, cookie-setting responses, and private responses are never cached or served.

## Features

- Middleware for a route group, plus a per-route lifetime variant and an opt-out middleware.
- Cache keys from method, normalized URL, and a hash of the canonical query string, with tracking parameters stripped.
- Strict safety rules: only `200` responses to anonymous GET and HEAD requests are stored, and `no-store`, `no-cache`, `private`, `Vary: *`, and cookie-setting responses are refused.
- Response `Cache-Control` honored: `s-maxage` and `max-age` cap the configured lifetime, and `Expires` caps it too.
- `Vary` support with hashed header values, ETag conditional requests answered `304`, and an `Age` header on hits.
- A bypass header, excluded request headers, a minimum-requests threshold, and a maximum body size.
- Replacers for dynamic parts of a cached page, including a CSRF token replacer.
- Events for hits, misses, and clearing, plus `response-cache:clear` and `response-cache:forget` commands.
- A cache failure never fails the request: a missed lookup runs the handler, and a failed store is ignored.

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

Examples use the facade paths (`rupirate::response_cache::...`). If you installed the crate directly, use `rupirate_response_cache::...` instead.

Register the provider, then append the middleware to the route group you want cached. Providers cannot register middleware themselves, so both steps are yours:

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

There are no migrations. Entries live in your application cache, in the default store unless you name a dedicated one. The provider validates the configuration at boot, so a typo fails startup instead of the first request.

**Warning:** Prefer the middleware on public, anonymous route groups. Do not append it to a whole `web` group that serves signed-in pages unless you have checked what those pages return to anonymous visitors. The safety rules refuse credentialed requests and private responses, but a public page that changes per visitor without cookies or headers to vary on will be shared exactly as cached.

## Quick Start

With the middleware on your public pages, the first anonymous request runs the handler and stores the response. The next one is served from the cache:

```bash
curl -i https://shop.example.com/products/42
# X-Cache: MISS

curl -i https://shop.example.com/products/42
# X-Cache: HIT
# Age: 3
```

Tracking parameters do not split the entry. `https://shop.example.com/products/42?utm_source=newsletter` hits the same cached page.

Forget one page when its content changes, or clear the whole cache on deploy:

```bash
cargo run -- response-cache:forget https://shop.example.com/products/42
cargo run -- response-cache:clear
```

Or forget from code, where the content changes:

```rust
use laravel::container::Inject;
use rupirate::response_cache::ResponseCache;

async fn product_changed(cache: Inject<ResponseCache>) -> laravel::Result<()> {
    cache
        .forget_url("https://shop.example.com/products/42")
        .await?;
    Ok(())
}
```

## Configuration

| Env var | Default | Description |
|---|---|---|
| `RESPONSE_CACHE_ENABLED` | `true` | Master switch. When `false`, the middleware passes everything through. |
| `RESPONSE_CACHE_LIFETIME` | `604800` | How long a cached response lives, in seconds. One week. |
| `RESPONSE_CACHE_PREFIX` | `response-cache` | Prefix for cache keys. |
| `RESPONSE_CACHE_HEADER` | `true` | Add an `X-Cache: HIT` or `MISS` header to responses. |
| `RESPONSE_CACHE_MAX_BODY_BYTES` | `16777216` | Largest response body the middleware buffers and caches, in bytes. Oversized responses pass through uncached. |
| `RESPONSE_CACHE_DRIVER` | _(empty)_ | Named cache store to use. Empty uses the application's default store. |
| `RESPONSE_CACHE_DEBUG_HEADERS` | `false` | Add `X-Cache-Time`, `X-Cache-Age`, and `X-Cache-Key` headers to hits. |
| `CACHE_BYPASS_HEADER_NAME` | _(empty)_ | Bypass header name. Only active together with the value below. |
| `CACHE_BYPASS_HEADER_VALUE` | _(empty)_ | Bypass header value. A request carrying the header with this value bypasses the cache entirely. |
| `RESPONSE_CACHE_EXCLUDED_REQUEST_HEADERS` | `X-Livewire,X-Livewire-Navigate,X-Inertia` | Request headers whose presence bypasses the cache, comma separated. |
| `RESPONSE_CACHE_IGNORED_QUERY_PARAMETERS` | `utm_source,utm_medium,utm_campaign,utm_term,utm_content,gclid,fbclid` | Query parameters stripped from the cache key, comma separated. |
| `RESPONSE_CACHE_MINIMUM_REQUESTS` | `1` | How many cacheable requests must arrive before the first store. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-response-cache/DOCUMENTATION.md) for the full guide: cache keys, what is never cached, `Vary`, per-route lifetimes, bypass rules, replacers, events, invalidation, and the API reference.

## Limitations

- Only `200` responses to GET and HEAD requests are cached. Redirects, errors, and other statuses always run the handler.
- Requests carrying `Authorization` or `Cookie` headers never read or write the cache, so signed-in visitors always get a fresh page.
- `response-cache:clear` flushes the whole cache store the package uses. Point `RESPONSE_CACHE_DRIVER` at a dedicated store when clearing must not wipe the rest of your application's cache.
- One entry per URL. A page that varies by a request header needs a `Vary` header on the response, or the first variant is served to everyone.
- The cache is only as shared as your cache store. A per-process memory store caches per process, not across your fleet.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-response-cache/LICENSE).
