# Changelog

## 0.5.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- Framework login throttling is now on by default (five attempts per minute); check this package's own limits do not double-throttle legitimate logins.

## 0.4.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.3.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.3.0 — 2026-12-15

- Phase A quality sweep. HMAC-signed device cookies (`issue_signed`/`recognize_signed`, `with_device_cookie_key`), `forget_identifier` for full erasure, `Policy::try_from_preset` plus policy builders, config validation at boot, and `normalize_identifier`/`is_valid_email`/`sanitize_text` helpers. `DOCUMENTATION.md` now ships in the crate.
- Hostile fixes: history returns the most recent window instead of the oldest 200 attempts; email identifiers normalize case so failures cannot evade matching; future timestamps, unbounded user agents/properties, and invalid emails are clamped or dropped; warning mail and console output strip control characters and malformed addresses never reach the mailer; score totals saturate; zero thresholds cannot flag everything; cookie expiry is enforced from the payload. New dependency: `sha2` for the cookie HMAC.
- Follow-up hardening in the same sweep: blocking fails closed (a failing listener or `Notify` action no longer stops `Block`; the login helpers log out when assessment errors), warning mail has a per-user cooldown (`SUSPICIOUS_LOGIN_NOTIFY_COOLDOWN_MINUTES`, default 60), config validation rejects medium threshold 0, zero windows, and `prune_after_days` 0, device-cookie keys under 16 bytes are refused, same-second impossible travel flags, and Cloudflare location headers are validated and bounded.

## 0.2.1 — 2026-12-09

- Docs only: fixed the DOCUMENTATION.md and LICENSE links to absolute GitHub URLs so they work from crates.io. No code changes.

## 0.2.0 — 2026-12-09

- Move to laravel-rust 0.3: sqlx removed, unified database API, `AnyTransaction` renamed to `Transaction`.

## 0.1.3 — 2026-12-08

- Docs only: all code examples now use the facade paths (`rupirate::suspicious_login::`); the import-path note now says direct installs use `rupirate_suspicious_login::`.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, with the direct install as the alternative.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions.

## 0.1.0 — 2026-12-08

- Initial release.
- `SuspiciousLogin` service: `check` / `record_login` /
  `check_and_record` with `Verdict` (Known, NewDevice, NewLocation,
  NewDeviceAndLocation); first login is the baseline.
- Device parsing (browser + OS) and /24 (IPv4) / /64-prefix (IPv6)
  location proxy; `LoginStore` trait with an in-memory implementation.
- `SuspiciousLoginDetected` event on suspicious logins.
- `suspicious-login:list` and `suspicious-login:forget` commands.
- Full risk-scored path: `SuspiciousLoginMonitor` with the upstream
  default policy (new device 25, new IP 10, new country 30,
  impossible travel 60, failed attempts 30, credential stuffing 40,
  suspicious user agent 20; medium 40, high 70, scores capped at
  100), presets (`default`, `monitor_only`, `none`), and custom
  checks and actions.
- Database attempt history (`suspicious_login_attempts` migration)
  with an in-memory store alternative; failed-login recording;
  `attempts_for`, `forget_user`, and `prune`.
- Geolocation (`Locator` trait, `NullLocator`, `StaticLocator`,
  Cloudflare headers) and IP reputation (`ReputationLookup` trait,
  `NullReputationLookup`, `StaticReputationLookup`); extra checks
  for multiple countries, unusual time, country lists, and IP
  reputation.
- Device cookie (`suspicious_login_device`, 365 days, HttpOnly,
  SameSite=Lax, secure on HTTPS).
- `Notify` and `Block` actions, queued `SuspiciousLoginMail`,
  `LoginAttemptRecorded` / `SuspiciousLoginDetected` /
  `SuspiciousLoginBlocked` events, and `attempt` / `login` helpers
  through the guard (blocked logins log out with a 403).
- New `suspicious-login:prune` command; `list` and `forget` now work
  on the monitor's attempt history.
- Full documentation: short README plus DOCUMENTATION.md.
