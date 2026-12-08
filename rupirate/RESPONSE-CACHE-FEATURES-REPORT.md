# rupirate-response-cache — Features Report (Phase 2, package #7)

Upstream: `spatie/laravel-responsecache` v8 (PHP). The crate ports it to
Laravel Rust 0.2. This report lists every gap found in the first full
re-read, and whether it is built, deliberately diverged from, or blocked
by the framework.

## What was already there (kept)

- `cache_response` middleware: GET/HEAD, 200 only, `X-Cache: HIT|MISS`.
- Auth/cookie requests bypass the cache; `set-cookie` and
  `Cache-Control: private` responses are never stored or served.
- `ResponseCache` service: `key_for`, `key_for_url`, `get`, `put`,
  `forget`, `forget_request`, `flush`.
- `response-cache:clear` and `response-cache:forget` commands.
- Max body cap (`RESPONSE_CACHE_MAX_BODY_BYTES`, 16 MiB).

## Gaps found in the re-read, and what happened to each

### Correctness / security (proven live or by reading)

1. **Query strings shared one entry (PROVEN).** `?page=2` was served the
   cached `?page=1` response, because the whole query string was stripped
   from the key. Fixed: the key now carries a SHA-256 hex of the canonical
   query string (sorted pairs, ignored tracking parameters removed), so
   distinct queries are distinct entries and secrets still never appear
   literally in a key.
2. **Ignored query parameters missing (upstream feature).** Upstream strips
   `utm_source`, `utm_medium`, `utm_campaign`, `utm_term`, `utm_content`,
   `gclid`, `fbclid` from the key. Added as config
   `ignored_query_parameters` (env `RESPONSE_CACHE_IGNORED_QUERY_PARAMETERS`,
   same seven defaults, comma-separated override).
3. **`Vary` ignored (PROVEN by reading).** A response with `Vary: *` was
   cached and served to everyone; a response varying by language was
   served to the wrong language. Fixed: `Vary: *` is never stored or
   served; other `Vary` names and the request values seen at store time
   are kept on the entry (`vary`, `vary_values`) and checked on every
   hit; a mismatch is a miss and the entry is re-stored.
4. **Cache-Control parsing was a case-sensitive substring match.**
   `No-Store` slipped through; `max-age=0` was cached. Fixed: proper
   directive parsing (split on commas, trim, lowercase, exact match).
   Effective TTL is now `min(config TTL, s-maxage, max-age)`; `max-age=0`
   is never stored.
5. **Oversized body turned a valid 200 into a 500 (PROVEN by reading).**
   `axum::body::to_bytes` errors past the limit and the middleware
   returned that error. Fixed: the body is streamed with a cap; past the
   cap the buffered prefix is chained back onto the unread remainder and
   the response passes through uncached, byte for byte.
6. **`put` stored, and `get` returned, private / no-store entries.**
   Only the middleware checked. Fixed: `put` refuses them, `get` returns
   `None` for them, so a direct caller cannot poison the cache either.
7. **`restore` could panic on a crafted entry (PROVEN by reading).** A
   stored entry with an out-of-range status panicked on
   `.expect("cached response builds")`. Fixed: invalid status or headers
   make the entry unservable, treated as a miss.
8. **Non-UTF8 header values were silently emptied** (`to_str().unwrap_or("")`).
   Fixed: `String::from_utf8_lossy`.
9. **`flush()` wiped the whole default cache store.** Every other
   package's entries went with it. Fixed: `store` config
   (env `RESPONSE_CACHE_DRIVER`, upstream name) selects a named cache
   store; `flush` clears only that store. Without it the old behaviour
   remains and is now documented as a warning.
10. **Request `Cache-Control: no-cache` / `Pragma: no-cache` was served
    from cache.** Fixed: such requests bypass reads and writes.

### Upstream features that were missing (built)

11. **Cache bypass header.** `CACHE_BYPASS_HEADER_NAME` /
    `CACHE_BYPASS_HEADER_VALUE`; both must be set, then a matching
    request bypasses reads and writes.
12. **Excluded request headers.** Config `excluded_request_headers`
    (env `RESPONSE_CACHE_EXCLUDED_REQUEST_HEADERS`, defaults
    `X-Livewire`, `X-Livewire-Navigate`, `X-Inertia`); any present header
    bypasses. AJAX requests (`X-Requested-With: XMLHttpRequest`) bypass
    too, as upstream's default profile does.
13. **Minimum requests before caching.** `RESPONSE_CACHE_MINIMUM_REQUESTS`
    (default 1); a per-key counter in the same store gates the first
    store until the count is reached.
14. **Debug headers.** `cached_at` (unix seconds) is stored on every
    entry; `debug_headers` config (env `RESPONSE_CACHE_DEBUG_HEADERS`,
    default false) adds `X-Cache-Time` and `X-Cache-Age` on hits and
    `X-Cache-Key` on hits.
15. **DoNotCacheResponse middleware.** `do_not_cache_response` marks the
    request (extension) and the response (extension). Ordered before
    `cache_response` it disables reads and writes; nested inside it
    vetoes writes only, matching upstream's documented ordering rule.
16. **Per-route lifetime.** `CacheResponse::for_lifetime(Duration)` struct
    middleware, upstream's `CacheResponse::for(...)`, overriding the
    configured TTL for its routes.
17. **Events.** `ResponseCacheHit`, `CacheMissed`,
    `ClearingResponseCache`, `ClearedResponseCache`,
    `ClearingResponseCacheFailed`, dispatched with
    `laravel::event::dispatch` and never allowed to fail a request
    (dispatch is wrapped so a missing scope or a listener failure cannot
    panic or error the request).
18. **Replacers.** `Replacer` trait (`prepare` before store, `replace` on
    hit) plus a built-in `CsrfTokenReplacer` that swaps the session CSRF
    token for a placeholder at store time and back at serve time.
    Registered with `ResponseCache::with_replacer`; apps bind a custom
    `ResponseCache` with `app.instance(...)` in `with_services` (verified
    to win over the provider singleton).
19. **Service API.** `has`, `clear` (upstream name for `flush`), runtime
    `enable` / `disable`, `store_name`, `prefix`, `ttl` honouring the
    effective TTL, `is_cacheable_request` kept for compatibility.
20. **`response-cache:forget` only forgot GET.** It now forgets the GET
    and HEAD keys for the URL.

### Defaults aligned with upstream

21. TTL default is now 604800 seconds (one week), upstream's default;
    the env var is renamed `RESPONSE_CACHE_LIFETIME` (upstream name).
    The crate is unpublished (0.1.0, first publish), so no released
    behaviour changes for any user.

## Deliberate divergences from upstream

- **Authenticated requests bypass entirely** instead of getting a
  per-user cache: upstream gives logged-in users each their own cache
  via a profile suffix, but this crate cannot resolve the application's
  user type generically, so the safe default is bypass. See blocked B2.
- **All 200 responses are cached**, not only text-based content:
  upstream's default profile restricts to text (HTML/JSON). A binary
  200 is safe to share under the same key rules, so the crate caches it.
- **No `Vary` key partitioning:** two variants of one URL overwrite
  each other in the single key slot; a mismatch is a miss and the entry
  is re-stored. Correct, but thrashy under heavy variation; documented.

## Framework-blocked gaps (documented, not faked)

- **B1 Flexible caching (stale-while-revalidate).** Upstream serves the
  stale entry after lifetime expiry while refreshing in the background
  under a per-entry lock. The framework gives the middleware no way to
  re-run the handler pipeline outside a request (`Next` is consumed),
  so background refresh cannot be built. Not implemented.
- **B2 Per-user cache suffix.** Needs the authenticated user's id; the
  crate cannot know the application's `User` type. Authenticated
  requests bypass instead.
- **B3 Scoped flush without a dedicated store.** The framework has no
  cache tags and no key listing, so entries cannot be enumerated for a
  scoped flush. Mitigated by the named-store config (gap 9).
- **B4 No per-model invalidation hooks.** Upstream's model-observer
  clearing is application code calling `ResponseCache::clear()`; the API
  exists, nothing package-side to build.

## New dependencies (justified)

- `sha2 0.10` — SHA-256 of the canonical query string for the cache
  key, so secrets never appear literally in a key. Already in the
  workspace lock as a transitive dependency.
- `futures-util 0.3` — streaming the response body with a cap and
  re-chaining the remainder (`StreamExt`, `stream::once`); medialibrary
  already depends on it the same way.
- `bytes 1` — `Bytes` chunks for the reassembled body stream.
