# Changelog

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in README.md and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io.

## 0.2.0 — 2026-12-09

- Move to laravel-rust 0.3: sqlx removed, unified database API (framework pin only).

## 0.1.3 — 2026-12-08

Docs only, no code changed. README.md and DOCUMENTATION.md examples now use
the facade import paths (`rupirate::response_cache::`), with the import-path note
flipped and the facade recommendation line added. The direct install snippets
now say 0.1.3.

## 0.1.2 — 2026-12-08

Docs only, no code changed. DOCUMENTATION.md now shows the facade install instructions first (`cargo add rupirate --features response_cache`), matching the README. The direct install snippets now say 0.1.2.

## 0.1.1 — 2026-12-08

Docs only, no code changed. README now shows the facade install
instructions (`cargo add rupirate --features response_cache`). The direct
install snippets now say 0.1.1.

## 0.1.0 — 2026-12-08

- Initial release.
- `cache_response` middleware: caches GET/HEAD 200 responses in the app
  cache, serves repeats with `X-Cache: HIT`, never caches authenticated,
  cookie, AJAX, or bypassed requests, never stores responses that set a
  cookie or say `private`, `no-store`, or `no-cache`, and passes
  oversized bodies through whole and uncached.
- `CacheResponse::for_lifetime` struct middleware for per-route TTLs,
  and `do_not_cache_response` to opt a route out.
- Cache keys hash the canonical query string (tracking parameters
  ignored), so distinct queries are distinct entries and secrets never
  appear in the key. `Vary` is honoured: `Vary: *` is never cached and
  other variants are checked on every hit.
- Response `s-maxage` / `max-age` caps the TTL (default one week);
  `max-age=0` is never stored. Minimum requests, bypass header,
  excluded request headers, debug headers (`X-Cache-Time`, `X-Cache-Age`,
  `X-Cache-Key`), named cache store, and events (`ResponseCacheHit`,
  `CacheMissed`, `ClearingResponseCache`, `ClearedResponseCache`,
  `ClearingResponseCacheFailed`).
- `Replacer` trait with a built-in `CsrfTokenReplacer`.
- `ResponseCache` service: `key_for`, `key_for_url`, `get`, `put`,
  `put_with_ttl`, `has`, `forget`, `forget_request`, `flush`, `clear`,
  runtime `enable` / `disable`.
- `response-cache:clear` and `response-cache:forget` commands.
