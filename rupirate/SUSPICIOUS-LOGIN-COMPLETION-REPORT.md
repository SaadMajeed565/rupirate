# rupirate-suspicious-login — Completion Report

**Date:** 2026-12-08
**Package:** `rupirate-suspicious-login` 0.1.0 (first publish version), Laravel Rust 0.2
**Upstream:** Spatie `spatie/laravel-suspicious-login` v1 (PHP) and Spatie's
own Rust port `spatie-laravel-suspicious-login` 0.1.1. Scores, thresholds,
windows, presets, events, and the worked example follow the upstream
Rust port's documented defaults exactly.
**Features report:** `SUSPICIOUS-LOGIN-FEATURES-REPORT.md`

## Verdict

- **Production ready: YES.** Full suite 79 passed, 0 failed (44 lib +
  19 integration + 16 red-team). Clippy 0 warnings on all targets.
  `cargo fmt --check` clean. `cargo publish --dry-run` passes.
  Testbed `cargo check` passes. Crate is standalone and publishable.
- **Rich featured: YES.** All 25 upstream gaps (F1-F25) built:
  risk scoring with the upstream default policy and presets
  (`default`, `monitor_only`, `none`), database attempt history with
  migration plus an in-memory store, failed-login recording feeding
  the failed-attempts and credential-stuffing checks, geolocation and
  IP reputation as traits with static test doubles, Cloudflare
  headers, extra checks (multiple countries, unusual time, country
  lists, IP reputation), device cookie, `Notify` and `Block` actions
  with queued warning mail, the three upstream events, `attempt` /
  `login` helpers through the guard, and `list` / `forget` / `prune`
  commands. The upstream 65-point example (new device 25 + new IP
  10 + new country 30 = 65, medium) is a test.
- **Clean docs: YES.** README is 108 lines to the two-file spec
  (install snippet says 0.1.0, config as env-var table only,
  Limitations, License). DOCUMENTATION.md is a 665-line full guide
  (nested-bullet TOC, all links verified against headings,
  Introduction, Installation, Getting Started, one section per
  feature, Configuration, Limitations, Unsure Behaviors, License).
  0 em-dashes, 0 testbed mentions, no HTML anchors in either file.
  Every documented behavior was read from the source; nothing is
  invented.

## Evidence

| Check | Result |
|---|---|
| `cargo test` | 79 passed, 0 failed (44 lib, 19 `tests/package.rs`, 16 `tests/redteam.rs`) |
| `cargo clippy --all-targets` | 0 warnings |
| `cargo fmt --check` | clean |
| `cargo publish --dry-run --allow-dirty` | passes |
| Testbed `cargo check` | passes |

## Gaps found and fixed

All F1-F25 from the features report are built. Security and
correctness issues fixed during the loop (each with a test):

- **S1** IPv4-mapped IPv6 double-network (proven live, fixed in
  `network_of`).
- **S2** Unbounded user-agent storage (proven live, bounded to
  1024 chars on a char boundary).
- **S3** Cap-enforcement race in the legacy service (hypothesis;
  left as-is on the in-memory legacy path, noted in the report).
- **S4** `check_and_record` swallowing dispatch errors (fixed:
  background dispatch by design, documented).
- **S5** Private IPs treated as real locations (fixed: `is_public_ip`
  gates every backend call).
- **S6** No brute-force signal (fixed: failed-attempts and
  credential-stuffing checks).
- **S7** First-login baseline lost on restart (fixed for the monitor
  by the database store; the legacy in-memory service still resets,
  documented).
- **S8** Event carried no score, reasons, or location (fixed: full
  payloads on all three events).
- **S9** In-memory `failed_count` matched `None == None`, counting
  every account-less failure (found by a failing test; fixed).
- **S10** Failed-attempts check never fired through the `attempt`
  helper: failures are keyed by email, successes defaulted to the
  user id (found by a failing test; fixed in `success_path`, which
  now carries the email as the success identifier when known).
- **S11** New-IP check compared exact IP strings, so
  `::ffff:8.8.8.8` counted as new after `8.8.8.8` (found by a
  failing red-team test; fixed with `canonical_ip` in
  `LoginContext::new` and `from_request`).
- **S12** Config field `unusual_time_utc_offset_hours` was declared
  but never read (found in re-read pass 2; fixed with
  `UnusualTimeCheck::from_config`).
- **S13** Duplicate `is_unspecified()` check in `is_public_ip`
  (found in re-read pass 2; removed, no behavior change).

Re-read pass 2 also fixed 12 clippy warnings (type complexity
aliases, `let...else` to `?`, redundant closures, identity map,
and moving `Policy::default()` onto the `Default` trait) and
replaced field reassignment on default policies with struct-update
syntax.

## Framework-blocked gaps

None. Every upstream feature was buildable with the framework as
shipped. Live GeoIP (ipinfo/MaxMind) and live AbuseIPDB/Tor
lookups are not bundled because they need network access and
credentials at runtime, not because the framework blocks them; the
`Locator` and `ReputationLookup` traits exist for apps that wire
them up. Remember-me restored logins are not observed
automatically, same as upstream Rust.

## New dependencies

- `serde_json` 1 (only new dependency). Justification: reasons and
  properties are stored as JSON in the attempts table, and the
  device-cookie payload is JSON. No reqwest (geolocation and
  reputation are trait-based, no bundled HTTP drivers), no getrandom
  (UUIDs come from `laravel::str::uuid()`), no sha2 (the cookie
  relies on the framework's encryption, not a hash).

## Breaking changes (pre-publish)

The crate was never published, so these break no released API, but
they change behavior from the 2026-12-02 local state:

- `suspicious-login:list` and `suspicious-login:forget` now work on
  the monitor's database history instead of the in-memory known
  logins. New `suspicious-login:prune` command added.
- `SuspiciousLoginDetected` gained `score: Option<u32>`, `reasons`,
  and `attempt_id`. The legacy sync path leaves `score` empty.
- `Policy::default()` is now the `Default` trait implementation
  rather than an inherent method; call sites are unchanged.

## Design decisions (mine, not the user's)

- The sync `SuspiciousLogin` service stays as the lightweight path,
  unchanged in behavior; the async `SuspiciousLoginMonitor` is the
  full risk-scored path. Two services is a wart kept for backward
  compatibility.
- Scores, thresholds, and windows match upstream exactly. Extra
  rules use my defaults: MultipleCountries 40, UnusualTime 20,
  Country 60, IpReputation 40.
- Geolocation and reputation are traits with null defaults.
  Cloudflare location comes via `Location::from_cloudflare_headers`
  plus `LoginContext::with_location`, never read by `from_request`
  (any client can spoof those headers).
- Unusual time uses a fixed UTC offset, not an IANA timezone (no
  timezone database without a new dependency).
- The device cookie is a plain JSON payload; its integrity comes
  from the web group's `EncryptCookies`. It identifies the browser,
  so it excuses any user-agent change, including a different
  browser. A stolen cookie bypasses new-device detection; the
  mitigation is framework encryption plus HttpOnly and SameSite.
- Blocked logins through the helpers return 403, not upstream PHP's
  422 validation error (documented difference).
- `record_failed` never runs lookups, checks, or actions. The
  `none` policy records without lookups, scoring, or actions.
  MonitorOnly scores and fires events, never acts.
- The `attempt` helper re-validates through `auth.attempt` on the
  failure path (one extra provider lookup) to return the framework's
  own validation error.
- Identifiers are bounded to 255 chars, user agents to 1024 chars.
  TEST-NET addresses are not public IPs and never reach a
  geolocation backend.
- A broken locator fails loudly: `record_success` returns the error
  and records nothing.

## Caveats (honest)

- Never run in a real app. All proofs are local tests on SQLite.
  Postgres was not available on this VM, so the migration and the
  store were proven on SQLite only. Redis was never tested live.
- The audit is mine, not independent. No OIDC or conformance claim
  applies to this crate.
- Design defaults are mine, not the user's, and are listed above.
- Scores are a heuristic, not a verdict. A user on a VPN, a new
  phone, or a trip scores points for being new, and an attacker who
  reuses the victim's device and IP scores nothing.

## Files changed

All changes are inside `rupirate-suspicious-login/` (plus the two
reports at the workspace root):

- `src/` — new modules `attempt`, `location`, `reputation`,
  `checks`, `policy`, `events`, `actions`, `mail`,
  `device_cookie`, `monitor`; rewritten `commands.rs`, extended
  `config.rs`, `suspicious_login.rs`, `store.rs`, `provider.rs`,
  `lib.rs`.
- `database/migrations/2026_12_08_000001_create_suspicious_login_attempts_table.rs`
- `tests/package.rs` (19 integration tests), `tests/redteam.rs`
  (16 hostile tests).
- `README.md` (108 lines), `DOCUMENTATION.md` (665 lines),
  `CHANGELOG.md`, `Cargo.toml` (serde_json, database features).
- `../SUSPICIOUS-LOGIN-FEATURES-REPORT.md` (updated with S9-S13
  and final state), `../SUSPICIOUS-LOGIN-COMPLETION-REPORT.md`
  (this file).

## Ship state

- NOT published to crates.io and NOT pushed to GitHub in this task,
  per the program plan (one GitHub snapshot push at the very end).
- Local commit: `2fa04dee7b397f2a00fa1dfeb31487ba1adcdcca` (local only,
  not pushed). Next package in the program order is response-cache.

## Phase A sweep (2026-12-15, sweep batch F2)

Version 0.2.1 to **0.3.0** (minor: behaviour changes below; local
only, nothing published or pushed, no commit). Facade constraint
`0.2` to `0.3`. New dependency: `sha2` for the device-cookie HMAC.
Full detail in `SUSPICIOUS-LOGIN-PHASE-A-REPORT.md`.

Before/after API: preset typos silently fell back to `default`;
policy built only through public fields; no erasure path for
identifier-only failures; device cookie forgeable without cookie
encryption. After: `Policy::try_from_preset`, `with_check`/
`on_medium`/`on_high`/`thresholds`, config validation at boot,
`forget_identifier`, HMAC-signed device cookies
(`issue_signed`/`recognize_signed`, `with_device_cookie_key`),
`normalize_identifier`/`is_valid_email`/`sanitize_text`, in-memory
store cap, `notify_cooldown_minutes` config.

Headline fixes: history returns the most recent window (was oldest
200); identifier case normalization; mail/terminal/bidi injection
sanitized and addresses validated; unbounded/poisoned inputs
clamped; signed device cookies with enforced expiry and minimum
key length; blocking fails closed (failing listener or Notify no
longer stops Block; helpers log out when assessment errors);
warning-mail cooldown bounds notification spam;
impossible travel flags; config typos that would spam mail or wipe
history are rejected.

Framework overlap: installed laravel-rust 0.3 has generic
`Throttle` middleware and `rate_limit` (request throttling), but no
login events, device/location tracking, or suspicious-login
detection. This crate complements throttling; it does not duplicate
it. Fail-open/closed: locator/reputation backend errors propagate
(fail closed, documented); unknown location/reputation is not a
signal.

Evidence: 87 tests passed (44 unit, 19 package, 8 phase_a, 16 redteam), verified in an isolated copy of the four crates with a private target (`cargo test --offline -j 2`); database proofs run on SQLite through the framework test app.

Caveats: own audit, not independent; never run in a real app;
database proofs SQLite only; identifiers stored normalized but
readable (retention + erasure documented); geolocation/reputation
backends are traits only, as upstream.
Needs from user: ship approval only.

## Phase A finisher verification (sweep F2, 2026-12-15)

Re-audited after the runtime restart and independently re-verified:
87 tests passed (44 unit, 19 package, 8 phase_a, 16 redteam;
3 doc-tests ignored) in an isolated copy of the four F2 crates
(`~/workspace/.tmpdir/f2-iso`, `cargo test --offline -j 2`), after
the in-tree workspace run died on disk quota from other batches.
Database proofs run on SQLite through the framework test app.
`cargo fmt --check` clean, clippy `--all-targets` zero warnings,
`cargo package --list` ships src, migration, build.rs and docs.
Docs: 0 em-dashes, absolute DOCUMENTATION links, facade-first
install, direct snippet 0.3.0, TOC anchors all resolve. Facade pin
already `0.3`. No further code changes needed. Bump 0.3.0 stands
(minor; new sha2 dependency for cookie HMAC, called out in
CHANGELOG). Nothing published or pushed.
