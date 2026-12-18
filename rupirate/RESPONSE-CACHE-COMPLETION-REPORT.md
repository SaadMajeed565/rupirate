# rupirate-response-cache — Completion Report (Phase 2, package #7)

Upstream: `spatie/laravel-responsecache` v8 (PHP), ported to Laravel Rust 0.2.
Version shipped: **0.1.0** (first publish; not yet published to crates.io,
not pushed to GitHub — publishing and the end-of-program snapshot push are
separate steps).

## Verdict

- **Production ready: YES.** Full suite passes with zero failures,
  clippy reports 0 warnings, `cargo fmt --check` is clean,
  `cargo publish --dry-run` passes, the testbed still builds with
  `cargo check`.
- **Rich featured: YES.** Every upstream feature that can be built on
  this framework is built; the four that cannot are documented as
  framework-blocked below, not hidden.
- **Clean docs: YES.** README is 98 lines (spec: 80-150),
  DOCUMENTATION.md is the full Laravel-docs-style guide, both with
  0 em-dashes, 0 testbed mentions, install snippets saying 0.1.0,
  and nothing documented that the code does not do.

## Evidence

| Check | Result |
|---|---|
| Unit tests (`cargo test --lib`) | 13 passed, 0 failed |
| Integration tests (`tests/package.rs`) | 30 passed, 0 failed |
| Red-team tests (`tests/redteam.rs`) | 9 passed, 0 failed |
| Clippy (`cargo clippy --all-targets`) | 0 warnings |
| `cargo fmt --check` | clean |
| `cargo publish --dry-run` | passes (15 files packaged, verifies) |
| Testbed `cargo check` | passes |
| Laravel Rust pin | 0.2 (kept) |

## What the first re-read found, and what was fixed

All 20 gaps are in `RESPONSE-CACHE-FEATURES-REPORT.md`. The security
and correctness fixes, each proven live by a test:

1. **Query strings shared one entry (proven).** `?page=2` was served the
   cached `?page=1` response. Fixed: the key carries a SHA-256 hex of
   the canonical query string, so distinct queries are distinct entries
   and secrets never appear literally in a key. Found an extra root
   cause while fixing it: `Request::url()` drops the query string, so
   `key_for` now uses `full_url()`.
2. **`Vary` ignored (proven by reading).** `Vary: *` was cached and
   variants were served to the wrong request. Fixed: `Vary: *` is never
   stored or served; other `Vary` names and the request values seen at
   store time are kept on the entry and checked on every hit.
3. **Cache-Control parsing was a case-sensitive substring match.**
   Fixed with proper directive parsing; `s-maxage`/`max-age` now cap
   the TTL and `max-age=0` is never stored.
4. **Oversized body turned a valid 200 into a 500 (proven by reading).**
   Fixed: the body is streamed with a cap and the buffered prefix is
   chained back onto the unread remainder, so the response passes
   through whole and uncached.
5. **`put` stored, and `get` returned, private/no-store entries.**
   Fixed: both refuse them, so a direct caller cannot poison the cache.
6. **Responses that set a cookie were stored** (the cookie was stripped
   first, then the privacy check ran on the stripped headers). Fixed to
   upstream's rule: a response that sets a cookie is never stored, judged
   on its raw headers.
7. **`restore` could panic on a crafted entry (proven by reading).**
   A stored status of 9999 panicked on `.expect`. Fixed: a malformed
   entry is treated as a miss.
8. **Non-UTF8 header values were silently emptied.** Fixed with
   `String::from_utf8_lossy`.
9. **`flush()` wiped the whole default cache store.** Fixed with the
   named-store config (`RESPONSE_CACHE_DRIVER`); without it the old
   behaviour remains and is documented as a warning.
10. **Request `Cache-Control: no-cache`/`no-store` was served from
    cache.** Fixed: such requests bypass reads and writes.
11. **A stored origin `X-Cache` header survived next to the cache's
    own.** Fixed: `restore` drops stored cache headers and adds exactly
    one `HIT` (and one of each debug header).

Upstream features built: ignored query parameters (upstream's seven
defaults), bypass header, excluded request headers plus AJAX exclusion,
minimum requests, debug headers (`X-Cache-Time`, `X-Cache-Age`,
`X-Cache-Key`), `DoNotCacheResponse` middleware (both orderings, matching
upstream's rule), per-route lifetimes (`CacheResponse::for_lifetime`),
events (`ResponseCacheHit`, `CacheMissed`, `ClearingResponseCache`,
`ClearedResponseCache`, `ClearingResponseCacheFailed`), the `Replacer`
trait with a built-in `CsrfTokenReplacer`, and the service API
(`has`, `clear`, runtime `enable`/`disable`, `put_with_ttl`,
`store_name`, `prefix`). Defaults aligned with upstream: TTL 604800
(one week) and env `RESPONSE_CACHE_LIFETIME` (the crate is unpublished,
so no released behaviour changes for any user). `response-cache:forget`
now forgets the GET and HEAD entries.

## Framework-blocked gaps (documented in the docs, not faked)

- **B1 Flexible caching (stale-while-revalidate).** Upstream serves the
  stale entry after lifetime expiry while refreshing in the background.
  The framework gives the middleware no way to re-run the handler
  pipeline outside a request (`Next` is consumed).
- **B2 Per-user cache suffix.** Upstream gives logged-in users each
  their own cache; this crate cannot resolve the application's user
  type generically. Authenticated requests bypass entirely instead.
- **B3 Scoped flush without a dedicated store.** The framework has no
  cache tags and no key listing. Mitigated by the named-store config.
- **B4 Per-model invalidation hooks.** Application code calling
  `ResponseCache::clear()`; the API exists, nothing package-side to build.

## Deliberate divergences from upstream

- All `200` responses are cached, not only text-based content.
- Two variants of one URL overwrite each other in the single key slot
  (correct, but thrashy under heavy variation).
- Event dispatch never fails a request: listener failures and dispatching
  outside an application scope are swallowed (upstream's Rust port
  propagates listener failures).

## New dependencies (justified)

- `sha2 0.10` — SHA-256 of the canonical query string for the cache key.
  Already in the workspace lock as a transitive dependency.
- `futures-util 0.3` — streaming the response body with a cap and
  re-chaining the remainder (`StreamExt`, `stream::once`); medialibrary
  already depends on it the same way.
- `bytes 1` — `Bytes` chunks for the reassembled body stream.

## Design decisions (mine, not the user's)

- Query secrets are hashed, never stripped: distinct queries are
  distinct entries, unlike the old strip-everything behaviour.
- Effective TTL is `min(configured TTL, s-maxage, max-age)`; `max-age=0`
  is never stored.
- `put` refuses private/no-store/oversized/disabled stores silently
  rather than erroring, so a cache can never hold a response it may
  not share.
- Debug headers default off; the bypass header needs both name and
  value set; the minimum-requests counter key is a hash of the response
  key so it can never collide with a response entry.
- `CsrfTokenReplacer` reads the token from the current session context;
  it rarely fires, because cookie-setting responses are never cached.
  This is stated in the docs.
- In the `web` group, the framework's cookie middleware drops
  undecryptable cookie values before this middleware runs. A request
  carrying only such a cookie is treated as a guest request. Real
  browsers send encrypted cookies, which survive and bypass as
  expected. Verified live during testing (the first cookie-bypass test
  failed exactly on this, and passes with `.cookie()`).

## Caveats (honest)

- The crate has never run in a real app.
- The audit was my own, not independent.
- The design decisions above were mine, not the user's.
- Database proofs are SQLite only (Postgres is gone from this VM);
  Redis was never tested live.
- The `Cargo.lock` in the workspace shows pre-existing drift (it was
  already modified before this task); it is intentionally not committed
  here.

## Files

- Crate: `~/workspace/rupirate/rupirate-response-cache/`
- Features report: `~/workspace/rupirate/RESPONSE-CACHE-FEATURES-REPORT.md`
- This report: `~/workspace/rupirate/RESPONSE-CACHE-COMPLETION-REPORT.md`
- Local commit: `67f1476` (code + reports; this SHA is recorded in a
  follow-up commit)

## Phase A sweep (2026-12-15, sweep batch F2)

Version 0.2.1 to **0.3.0** (minor: key/Vary identity changes make
old entries miss once; local only, nothing published or pushed, no
commit). Facade constraint `0.2` to `0.3`. Full detail in
`RESPONSE-CACHE-PHASE-A-REPORT.md`.

Before/after API: forget needed manual key rebuilding; no entry
expiry stamp; conditional requests got the whole page;
half-configured bypass header silently inactive. After:
`forget_url`, `CachedResponse::is_cacheable`/`header`/`is_expired`/
`strip_hop_by_hop`, `expires_at` stamps, `Age` on hits, `304` for
matching `If-None-Match` with stored cache headers, config
validation at boot.

Headline fixes: cache-key spelling variants normalize (method/host
case, default ports, trailing dot, dot segments, backslashes,
percent-encoding, encoded tracking parameters); `Vary` values stored
as length-prefixed SHA-256 hashes, never plaintext; hop-by-hop
headers stripped at store and serve; `Cache-Control` field forms,
whitespace around `=`, invalid deltas, and past/unparseable
`Expires` never fall back to the week-long default; API-key/range/
credential requests bypass; content-encoded responses without
`Vary: Accept-Encoding` are not stored; Set-Cookie/private/no-store
responses are never stored or served (proven by existing redteam
tests); invalidation stamps are millisecond-granular and bounded,
entries stamped at miss start so a forget during the handler wins;
event URLs redacted; bypass comparison constant-time.

Framework overlap: installed laravel-rust 0.3 has cache stores and
a `CacheHeaders` middleware that only sets Cache-Control/ETag
headers; no middleware stores and serves full-page responses. This
crate fills a real gap and complements `CacheHeaders`.

Evidence: 59 tests passed (13 unit, 30 package, 7 phase_a, 9 redteam), verified in an isolated copy of the four crates with a private target (`cargo test --offline -j 2`) on the framework test cache store.

Caveats: own audit, not independent; never run in a real app; store
is the framework cache (proofs on its test store, Redis not
exercised live); no stale-while-revalidate, per-user caching, or
stampede locking (documented); two `Vary` variants of one URL share
one key slot and can thrash.
Needs from user: ship approval only.

## Phase A finisher verification (sweep F2, 2026-12-15)

Re-audited after the runtime restart and independently re-verified:
59 tests passed (13 unit, 30 package, 7 phase_a, 9 redteam;
6 doc-tests ignored) in an isolated copy of the four F2 crates
(`~/workspace/.tmpdir/f2-iso`, `cargo test --offline -j 2`), after
the in-tree workspace run died on disk quota from other batches.
Proofs run on the framework test cache store; Redis not exercised
live. `cargo fmt --check` clean, clippy `--all-targets` zero
warnings, `cargo package --list` clean. Docs: 0 em-dashes, absolute
DOCUMENTATION links, facade-first install, direct snippet 0.3.0,
TOC anchors all resolve. Facade pin already `0.3`. No further code
changes needed. Bump 0.3.0 stands (minor; key/Vary identity changes
called out in CHANGELOG). Nothing published or pushed.
