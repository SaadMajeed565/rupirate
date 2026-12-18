# rupirate-response-cache Phase A quality sweep (2026-12-15)

Crate: `rupirate-response-cache` 0.2.1 to **0.3.0** (local only).
Facade constraint moved `0.2` to `0.3`.

## DX / API

Before: forget needed manual key rebuilding; no entry expiry
stamp; conditional requests got the whole page; half-configured
bypass header silently inactive.

After: `forget_url`, `CachedResponse::is_cacheable`/`header`/
`is_expired`/`strip_hop_by_hop`, `expires_at` stamps, `Age` on
hits, `304` for matching `If-None-Match`, config validation at
boot.

## Defects fixed (hostile pass)

1. **Cache-key spelling variants.** Method case, host case,
   default ports, dot segments, and percent-encoding fragmented
   entries and defeated `forget`; encoded tracking parameters
   (`utm%5Fsource`) evaded stripping. Keys normalize.
2. **Plaintext Vary values.** `Vary: X-Api-Key` persisted the key
   in the cache entry. Values are stored as SHA-256 hashes, all
   values of a multi-value header included.
3. **Hop-by-hop replay.** Stored `Content-Length`,
   `Transfer-Encoding`, `Connection`-named headers, and friends
   were served back, with a stale length after replacers changed
   the body. Stripped at store and at serve.
4. **Cache-Control parsing.** `private="Set-Cookie"` and
   `no-cache="..."` did not count; `max-age=-1` fell back to the
   week-long default. Field forms count; invalid deltas refuse
   storage.
5. **Credential/range bypass gaps.** API-key headers and `Range`
   requests now bypass; content-encoded responses without
   `Vary: Accept-Encoding` are not stored; the CSRF placeholder
   collision is refused.
6. **Invalidation race and leaks.** A stale in-flight miss could
   store over a forget/flush (same process now refused; cross-
   process documented), the minimum-requests counter survived
   forget, and event URLs carried query-string secrets (now
   redacted). Bypass value comparison is constant-time.

## Features added / blocked

Added above. Blocked, documented: stale-while-revalidate (no
background handler re-run in the framework), per-user caching
(user type not resolvable generically), scoped flush without a
dedicated store (no tags/key listing), stampede locking.

## Evidence

59 tests passed (13 unit, 30 package, 7 phase_a, 9 redteam), verified in an isolated copy of the four crates with a private target (`cargo test --offline -j 2`) on the framework test cache store.

## Caveats

Never run in a real app; audit was the author's own. The store is
the framework cache; proofs run on its test store, Redis was not
exercised live for this sweep. Old entries miss once where key
normalization or Vary hashing changed their identity.

## Second pass (sweep F2 verification)

The first pass died before verification; one redteam test encoded
the old silently-inactive bypass and now asserts the boot-time
configuration error. Added: `Cache-Control` whitespace around `=`,
past/unparseable `Expires` handling, length-prefixed `Vary` hashing
with stored-name check, key spelling unification (backslash,
trailing dot, numeric default port) and long-key hashing,
millisecond invalidation stamps with a bounded stamp map, entries
stamped at miss start, full `304` cache headers, stored `Age`
dedup, `identity` encoding, request `max-age=0` bypass, config
validation for zero values, boot-time config validation in the
provider (config only, so custom replacer bindings still win).
Framework overlap: laravel-rust 0.3 `CacheHeaders` only sets
headers; no full-page response store exists.
