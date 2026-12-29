# Changelog

## 0.5.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.4.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.3.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.3.0 — 2026-12-15

- Phase A quality sweep. `forget_url`, `CachedResponse::is_cacheable`/`header`/`is_expired`/`strip_hop_by_hop`, entry expiry stamps, `Age` on hits, `304` answers to matching `If-None-Match`, and config validation at boot.
- Hostile fixes: cache keys normalize method/host/port/dot-segments and percent-decoding so spelling variants share one entry and one forget; `Vary` values are stored hashed, never in plain text; hop-by-hop/framing headers are stripped at store and serve; `private="..."`/`no-cache="..."` field forms count and invalid `max-age` refuses storage; API-key and range requests bypass; content-encoded responses without `Vary: Accept-Encoding` are not stored; event URLs drop the query string; a stale in-flight miss cannot store over a same-process forget/flush.
- Follow-up hardening in the same sweep: `Cache-Control` whitespace around `=` is honoured, a past or unparseable `Expires` is never stored for the default TTL, `Vary` value hashing is length-prefixed, cache keys unify backslash/trailing-dot/default-port spellings and hash very long paths, invalidation stamps are millisecond-granular and bounded, entries are stamped at miss start so a forget during the handler wins, `304` answers carry the stored cache headers, and config validation rejects zero lifetime/body/minimum-requests.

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
