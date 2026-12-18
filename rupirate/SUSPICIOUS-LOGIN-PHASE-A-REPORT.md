# rupirate-suspicious-login Phase A quality sweep (2026-12-15)

Crate: `rupirate-suspicious-login` 0.2.1 to **0.3.0** (local
only). Facade constraint moved `0.2` to `0.3`. New dependency:
`sha2` for the device-cookie HMAC.

## DX / API

Before: preset typos silently fell back to `default`; policy
built only through public fields; no erasure path for
identifier-only failures; device cookie forgeable wherever cookie
encryption was absent.

After: `Policy::try_from_preset`, `with_check`/`on_medium`/
`on_high`/`thresholds`, config validation at boot,
`forget_identifier`, HMAC-signed device cookies
(`issue_signed`/`recognize_signed`, `with_device_cookie_key`),
`normalize_identifier`/`is_valid_email`/`sanitize_text` helpers,
in-memory store cap. `DOCUMENTATION.md` now ships in the crate.

## Defects fixed (hostile pass)

1. **History returned the oldest 200 attempts**, so checks
   compared against ancient history once an account passed the
   cap. Both stores now return the most recent window.
2. **Identifier case evasion.** Failures typed `USER@example.com`
   never matched the success recorded as `user@example.com`.
   Email-like identifiers normalize before storage.
3. **Mail/terminal injection.** Malformed or CRLF-carrying
   addresses reached the mailer; attacker fields could forge mail
   body and console lines. Addresses validate, fields sanitize.
4. **Unbounded/poisoned inputs.** Future timestamps, unbounded
   user agents and JSON properties, invalid emails, out-of-range
   coordinates, and zero check thresholds are clamped, dropped,
   or floored; score totals saturate instead of overflowing.
5. **Device cookie.** Expiry is enforced from the payload, short
   forged tokens no longer count, and the signed form cannot be
   forged without the application key. The sync service now
   honours the cookie too.

## Features added / blocked

Added above. Blocked, documented: geolocation/reputation
backends (traits only, as upstream), identifier hashing at rest
(retention + erasure instead; hashing would break correlation
with the success identifier), IANA timezones for unusual-time.

## Evidence

87 tests passed (44 unit, 19 package, 8 phase_a, 16 redteam), verified in an isolated copy of the four crates with a private target (`cargo test --offline -j 2`); database proofs run on SQLite through the framework test app.

## Caveats

Never run in a real app; audit was the author's own. Database
proofs are SQLite; Postgres was not exercised for this crate.
Identifiers are stored normalized but readable, documented.

## Second pass (sweep F2 verification)

The first pass died before verification; several existing tests
encoded pre-sweep behaviour and were updated to the new contract
(medium threshold 0 invalid; a future-dated test base that the
timestamp clamp now catches). Added: fail-closed blocking (failing
listener/Notify cannot stop Block; helpers log out on assessment
error), notify cooldown (`SUSPICIOUS_LOGIN_NOTIFY_COOLDOWN_MINUTES`,
default 60), config validation for zero windows/prune/max-known,
boot-time config validation in the provider (config only, so custom
monitor bindings still win), minimum device-cookie key length,
bidi/format sanitizing, stricter email labels, Cloudflare header
validation, `is_public_ip` transition-address handling, canonical
IP storage, guard property on failures, bounded forget/attempts
lookups, sync-store user cap, more device parsing. Framework
overlap: laravel-rust 0.3 has generic `Throttle`/`rate_limit`, no
suspicious-login detection; this complements it.
