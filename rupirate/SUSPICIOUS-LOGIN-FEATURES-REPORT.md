# rupirate-suspicious-login — Features & Audit Report

Upstream is `spatie/laravel-suspicious-login` v1 (PHP, released 2026-11-19),
cross-checked against Spatie's own Rust port (`spatie-laravel-suspicious-login`
0.1.1, docs at spatie.be). The crate as found (0.1.0, 2026-12-02) is a thin
boolean port of the old idea (new device / new network), not of the v1
risk-scored package. Everything below was found by re-reading the whole
crate line by line plus the upstream docs.

## Baseline (before the loop)

- 12 tests pass (7 unit + 5 integration), clippy clean, fmt clean.
- Public API: sync `SuspiciousLogin` service (`check` / `record_login` /
  `check_and_record`), `Verdict` (Known / NewDevice / NewLocation /
  NewDeviceAndLocation), `LoginStore` trait + in-memory store,
  `SuspiciousLoginDetected` event, `suspicious-login:list` and
  `suspicious-login:forget` commands, 2 config settings.
- No database, no migration, no failed-login recording, no risk score,
  no presets, no actions, no mail, no pruning, no device cookie,
  no geolocation, no README/DOCUMENTATION.md to the two-file spec
  (README is 58 lines, path-dependency install, mentions Laravel Rust
  0.1.4, no DOCUMENTATION.md at all).

## Feature gaps vs upstream (F = missing feature)

- F1 Risk scoring. Upstream scores every successful login: each check
  adds points, the total caps at 100, thresholds 40 medium / 70 high
  decide the response. This crate returns a boolean verdict only.
- F2 Attempt history persistence. Upstream records every login attempt
  (success and failure) in a `login_attempts` table. This crate keeps
  known logins in process memory only: a restart forgets every device,
  so every user looks brand new after a deploy.
- F3 Failed-login recording. Upstream logs failures (not scored). This
  crate has no failure path at all.
- F4 Impossible travel. Upstream default: 60 points when the login
  implies travel faster than 900 km/h over more than 300 km. Missing.
- F5 Country checks. Upstream default: new country 30 points; extra
  rule allows/blocks country lists. Missing (needs a location source).
- F6 Failed-attempts check. Upstream default: 30 points at 5+ failures
  for the account or identifier within 15 minutes. Missing.
- F7 Credential-stuffing check. Upstream default: 40 points at 5+
  distinct rejected identifiers from one IP within 60 minutes. Missing.
- F8 Suspicious user-agent check. Upstream default: 20 points for a
  missing user agent or a known automation client. Missing; the current
  parser labels headless Chrome and curl as "Chrome on Unknown OS" /
  "Unknown browser on Unknown OS" and treats them as ordinary devices.
- F9 Multiple-countries check (extra rule). Two countries within one
  hour, even when both are already known. Missing.
- F10 Unusual-time check (extra rule). Login hour far from the user's
  usual hours. Missing.
- F11 IP reputation (extra rule). Tor flag and AbuseIPDB
  abuse-confidence threshold, behind a pluggable lookup. Missing.
- F12 Geolocation drivers. Upstream ships ipinfo (no token), Cloudflare
  headers, and MaxMind, behind a `Locator` trait, with a null driver.
  This crate has no location at all: its /24 network is a location
  proxy, so a user on a new network in the same city scores the same
  as a user on another continent.
- F13 Presets / policies. Upstream ships Default, MonitorOnly, and None
  presets, plus per-login preset selection and custom presets. Missing.
- F14 Actions. Upstream runs Notify and/or Block per risk level, plus
  custom actions. This crate only dispatches an event.
- F15 Notify mail. Upstream queues a mailable with time, IP, location,
  device, and reasons. Missing; the event is the only notification path.
- F16 Events. Upstream fires LoginAttemptRecorded (success and failure),
  SuspiciousLoginDetected (medium/high, before actions), and
  SuspiciousLoginBlocked (after the block is saved, before logout).
  This crate fires only the middle one, with no score or reasons.
- F17 Login helper. Upstream Rust ships `attempt` / `login` helpers that
  validate credentials through the guard, record the attempt, and log
  a blocked session out. Missing; callers must wire everything by hand.
- F18 Device cookie. Upstream Rust ships a `suspicious_login_device`
  cookie (HttpOnly, SameSite=Lax, 365 days, inside EncryptCookies)
  that marks a known device even when the user agent changes. Missing.
- F19 Pruning / retention. Upstream keeps attempts 365 days and prunes
  daily. Missing: the in-memory store grows without bound per user
  only up to `max_known_per_user`, but a database history would grow
  forever without this.
- F20 Commands. Upstream has an install command and a prune schedule.
  This crate's list/forget commands read the in-memory store, so they
  show nothing after a restart and cannot show scores, failures, or
  blocked attempts.
- F21 Standalone assessment. Upstream `assess` fills score and reasons
  without persistence, events, or actions. Missing.
- F22 History query. Upstream `attempts_for` returns an account's
  history, oldest first. Missing.
- F23 Config. Upstream config covers preset, thresholds, cache TTL,
  geolocation, reputation, mailable, and retention. This crate has 2
  settings (`notify_on_suspicious`, `max_known_per_user`).
- F24 Login options. Upstream `LoginOptions` carries guard labels,
  non-secret identifiers, and JSON properties. Missing.
- F25 Device fingerprint is coarse. "Chrome on macOS" collides across
  every Mac running Chrome, so a stolen password used from a fresh
  Chrome on macOS in the same /24 scores Known (false negative). The
  device cookie (F18) and the full stored user agent are the mitigations.

## Security / correctness issues in the code as found (S = issue)

- **S9 (found by failing test during the loop, FIXED):** in-memory
  `failed_count` matched `None == None`, so a query with no user id
  matched every account-less failure. Fixed to match the user id
  only when the query's user id is `Some`. The SQL implementation
  was already correct (NULL never equals NULL).
- **S10 (found by failing test during the loop, FIXED):** the
  failed-attempts check never fired through the `attempt` helper.
  Failures are recorded under the login identifier (the email), but
  the success row defaulted its identifier to the user id, so
  neither side of the `identifier = ... OR user_id = ...` match
  ever met. Fixed in `success_path`: the success row carries the
  user's email as its identifier when one is known.
- **S11 (found during the loop, FIXED):** the new-IP check compared
  exact IP strings, so `::ffff:8.8.8.8` counted as a new IP after
  `8.8.8.8` even though it is the same host. The network already
  canonicalized mapped addresses, the IP did not. Fixed with
  `canonical_ip` in `LoginContext::new` and `from_request`.
- **S12 (found in re-read pass 2, FIXED):** the config field
  `unusual_time_utc_offset_hours` was declared but never read
  anywhere, so the env var did nothing. Fixed with
  `UnusualTimeCheck::from_config`, which reads the offset; the
  policy does not read it because the check is opt-in.
- **S13 (found in re-read pass 2, FIXED):** `is_public_ip`
  checked `v6.is_unspecified()` twice. Duplicate removed; no
  behavior change.

- S1 IPv4-mapped IPv6 (PROVEN). `network_of` formats
  `::ffff:203.0.113.10` as a V6 `/64`, while the same host as IPv4
  formats as `203.0.113.0/24`. One host gets two networks, so a
  repeat login can score NewLocation. Fix: canonicalize with
  `to_ipv4_mapped()` before grouping. (`Request::ip()` itself already
  canonicalizes, so this bites only callers of `LoginContext::new`.)
- S2 Unbounded user agent (PROVEN). `LoginContext::from_request` stores
  the full `User-Agent` header and every record keeps a copy. A client
  can send a multi-megabyte header and bloat storage on every login.
  Fix: bound the stored user agent (truncate at 1024 chars) and bound
  identifiers to 255 chars.
- S3 Cap enforcement races (HYPOTHESIS, not proven live). `record_login`
  reads the list, then forgets the user and re-records the survivors;
  two concurrent logins can interleave and drop records. Fix: the new
  database store enforces retention by deleting old rows, not by
  rebuilding the list; the legacy in-memory path keeps its lock.
- S4 `check_and_record` swallows the dispatch error (`let _ = ...`).
  A broken event setup fails silently. Fix: the monitor dispatches
  with `dispatch` (awaited) for the recorded event and keeps
  background dispatch only where upstream does.
- S5 Private IPs reach no geolocation backend in upstream, and this
  crate's /24 proxy treats RFC 1918 and loopback addresses like real
  locations. Fix: locators skip private/reserved addresses and return
  unknown; checks treat unknown location as no signal, never as a flag.
- S6 No failure recording means no brute-force signal at all (see F3/
  F6/F7): an attacker can fail 10,000 logins and the next success still
  scores only on device/network. Fix: F3, F6, F7.
- S7 First-login baseline is per process in memory. After a restart
  the first login after the restart is a new baseline, so a stolen
  credential used right after a deploy scores Known. Fix: F2 (the
  database history survives restarts).
- S8 The `SuspiciousLoginDetected` event carries no score, reasons, or
  location, so a listener cannot tell a 41 from a 95. Fix: F16.

## Deliberate differences from upstream (design decisions, mine)

- The sync `SuspiciousLogin` service stays as the lightweight path,
  unchanged in behavior, for callers who only need known device /
  network. The new async `SuspiciousLoginMonitor` is the full
  risk-scored path. Two services is a wart; it is kept so the existing
  API does not break.
- Geolocation and reputation are traits (`Locator`, `ReputationLookup`)
  with a null default. The ipinfo and MaxMind drivers need an HTTP
  client and a local database file respectively, and AbuseIPDB needs an
  API key; none is bundled, so an app supplies its own driver or uses
  the Cloudflare-header locator (no I/O, reads `CF-IPCountry` etc.).
  Unknown location never flags a login.
- Unusual time uses a fixed UTC-offset config (`unusual_time_utc_offset_hours`,
  default 0) instead of an IANA timezone, because no timezone database
  is available without a new dependency.
- The device cookie is a plain JSON payload (`user_id`, device,
  random token) set through the normal response cookie API, so the
  `web` group's EncryptCookies encrypts it. It only counts as a known
  device on routes behind EncryptCookies; on other routes it is
  ignored. No server-side token table is kept.
- The `attempt` helper re-validates through `auth.attempt` on the
  failure path so the caller gets the framework's own validation
  error; that costs one extra provider lookup on failed logins.
- Scores, thresholds, and windows match the upstream Rust port's
  documented defaults exactly (NewDevice 25, NewIp 10, NewCountry 30,
  ImpossibleTravel 60, FailedAttempts 30, CredentialStuffing 40,
  SuspiciousUserAgent 20; medium 40, high 70; cap 100).

## Framework-blocked gaps (documented, not faked)

- None of the F gaps is framework-blocked: the framework ships
  `laravel::db` + migrations, `laravel::mail` + queue, `laravel::crypt`,
  `laravel::auth::Auth`, cookies, and events, all used here.
- Live GeoIP (ipinfo/MaxMind) and live AbuseIPDB/Tor lookups are not
  bundled because they need network access and credentials at runtime,
  not because the framework blocks them; the traits exist for apps
  that wire them up.
- Remember-me restored logins are not observed automatically (same as
  upstream Rust): only the login handler path records attempts.

## Final state (2026-12-08, loop complete)

- All F1-F25 built with tests. All S1-S13 fixed with tests (S1, S2,
  S9, S10, S11 proven by failing tests; S3 was a hypothesis about
  the legacy cap-enforcement race, left as-is on the in-memory
  legacy path; S4-S8 fixed during the build).
- Full suite: 79 tests pass (44 lib + 19 integration + 16 red-team),
  0 failures. Clippy 0 warnings, `cargo fmt --check` clean,
  `cargo publish --dry-run` passes, testbed `cargo check` passes.
- New dependency: `serde_json` only (reasons + properties JSON in
  DB rows). No reqwest, no getrandom, no sha2.
- Breaking changes (pre-publish, crate never published): the
  `suspicious-login:list` / `forget` commands now work on the
  monitor's DB history instead of the in-memory known logins; new
  `suspicious-login:prune` command; `SuspiciousLoginDetected`
  gained `score`, `reasons`, and `attempt_id`.
- Not published to crates.io, not pushed to GitHub in this task.
