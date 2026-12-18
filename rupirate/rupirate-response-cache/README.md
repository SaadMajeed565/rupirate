# rupirate-response-cache

Full-page response caching for Laravel Rust: cache GET and HEAD responses in the application cache and serve repeats without running the handler.

The middleware stores successful public responses and serves them again with an `X-Cache: HIT` header, for up to a week by default. It is inspired by Spatie `spatie/laravel-responsecache` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- Caches GET and HEAD `200` responses; repeat requests get `X-Cache: HIT`.
- Query strings are hashed into the key, with tracking parameters ignored, so secrets never land in the key.
- Authenticated, cookie, API-key, AJAX, range, and bypass-header requests never read or write the cache.
- Responses that set a cookie, or say `private`, `no-store`, or `no-cache`, are never stored or served.
- `Vary` aware: `Vary: *` is never cached, variant values are stored hashed, and hits answer conditional requests with `304`.
- Per-route lifetimes, a `DoNotCacheResponse` opt-out, minimum requests, debug headers, and events.
- `response-cache:clear` and `response-cache:forget` commands, plus a direct `ResponseCache` service.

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

Register the provider in `src/app.rs`:

```rust
Application::configure()
    .with_providers(|providers| {
        providers.add(rupirate::response_cache::ResponseCacheServiceProvider);
    })
    .with_middleware(|middleware, _| {
        middleware.web(|web| {
            web.append(rupirate::response_cache::cache_response);
        });
    });
```

**Note:** providers cannot register middleware themselves, so the middleware step is explicit, exactly like adding middleware to the kernel in PHP Laravel. Apply it to public, anonymous route groups, not to a whole `web` group that serves signed-in pages.

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use laravel::container::Inject;
use rupirate::response_cache::ResponseCache;

// In src/app.rs, add the provider and the middleware (see Installation).
// A public page then caches itself on first request:
async fn pricing() -> &'static str {
    "Pricing page, rendered once and served from cache for a week."
}

// Forget one page from a handler or a job when its content changes:
async fn refresh_pricing(cache: Inject<ResponseCache>) -> laravel::Result<()> {
    cache
        .forget(&cache.key_for_url("GET", "https://example.com/pricing"))
        .await?;
    Ok(())
}
```

## Configuration

| Setting | Env | Default |
|---|---|---|
| `enabled` | `RESPONSE_CACHE_ENABLED` | `true` |
| `ttl_secs` | `RESPONSE_CACHE_LIFETIME` | `604800` |
| `prefix` | `RESPONSE_CACHE_PREFIX` | `response-cache` |
| `add_cache_header` | `RESPONSE_CACHE_HEADER` | `true` |
| `max_body_bytes` | `RESPONSE_CACHE_MAX_BODY_BYTES` | `16777216` |
| `store` | `RESPONSE_CACHE_DRIVER` | default store |
| `debug_headers` | `RESPONSE_CACHE_DEBUG_HEADERS` | `false` |
| `bypass_header_name` | `CACHE_BYPASS_HEADER_NAME` | unset |
| `bypass_header_value` | `CACHE_BYPASS_HEADER_VALUE` | unset |
| `excluded_request_headers` | `RESPONSE_CACHE_EXCLUDED_REQUEST_HEADERS` | `X-Livewire`, `X-Livewire-Navigate`, `X-Inertia` |
| `ignored_query_parameters` | `RESPONSE_CACHE_IGNORED_QUERY_PARAMETERS` | `utm_source`, `utm_medium`, `utm_campaign`, `utm_term`, `utm_content`, `gclid`, `fbclid` |
| `minimum_requests` | `RESPONSE_CACHE_MINIMUM_REQUESTS` | `1` |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-response-cache/DOCUMENTATION.md) for the full guide: cache keys, `Vary`, per-route lifetimes, opt-outs, replacers, events, and invalidation.

## Limitations

- Authenticated requests bypass the cache entirely: the crate cannot resolve your application's user type, so there is no per-user cache.
- `response-cache:clear` flushes the configured store; without a dedicated store it flushes the whole default cache store.
- Flexible (stale-while-revalidate) caching is not supported: the framework gives the middleware no way to re-run a handler in the background.
- Two variants of one URL overwrite each other in the single key slot, so heavy `Vary` use can thrash the entry.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-response-cache/LICENSE).
