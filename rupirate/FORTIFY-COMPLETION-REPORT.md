# rupirate-fortify Completion Report

Date: 2026-12-15. Status: built, not shipped. Nothing published, pushed, or committed. Facade not edited; wiring spec below for coordinator integration.

## Verdict

Necessity PASS. Built as a headless auth-flow layer over framework primitives. Version 0.1.0.

## Necessity evidence (installed laravel-rust 0.3.0 source)

Checked in `~/.cargo/registry/src/index.crates.io-*/laravel-rust-*-0.3.0/src/`:

- Framework already provides, and fortify reuses rather than duplicates:
  - Session guard and `Auth` (`laravel-rust-http/src/auth/guard.rs`): `validate` with timing-equalized failure path and rehash, `login` regenerating the session ID, `logout` rotating remember token and invalidating session, `check_password`, `update_password` ending other sessions.
  - Password reset (`laravel-rust/src/auth/passwords.rs`): 32 random bytes, HMAC-stored in cache, 60-minute expiry, 60-second resend window, single-use, enumeration-safe unknown-email response.
  - Email verification (`laravel-rust/src/auth/verification.rs`): signed temporary URL, 60 minutes, bound to user ID and email hash, idempotent.
  - Bcrypt hashing with 72-byte ceiling and redacted `Password`/`PasswordHash` types.
  - Rate limiting (`Limit`, `check`/`hit`/`clear`) over cache.
  - App-key encryption (`laravel::crypt`) for two-factor secrets.
- Framework does not provide (grep over all laravel-rust 0.3.0 sources: `fortify` 0 hits, `totp` 0 hits, `two_factor`/`two-factor` 0 hits):
  - Registration flow, login throttling wiring, password policy, password confirmation, profile/password update flow, TOTP two-factor with recovery codes, reset/verification request throttling, auth audit events.
- Fortify builds exactly that missing layer. It registers no routes and owns no user table, so it composes with sanctum/passport token auth instead of competing.

## API shape

Entry point `Fortify` (provider `FortifyServiceProvider`, `FORTIFY_*` env config, validated fail-closed at boot). Concept classes, one per file:

- `RegisteredUsers` (`registration.rs`): normalize, policy-check, hash, app closure stores. Duplicate and storage failure return one generic refusal.
- `Authentication` + `LoginAttempts` (`login.rs`): throttle first (hashed login+IP key), framework credential check, generic refusal, two-factor challenge in session, logout.
- `TwoFactor`, `TotpSecret`, `RecoveryCodes`, `StoredTwoFactor` (`two_factor.rs`): RFC 6238 TOTP, replay counter, encrypted secret, hashed single-use recovery codes.
- `PasswordReset` (`password_reset.rs`): enumeration-safe request with 5/hour throttle, policy checked before the framework token is consumed.
- `Verification` (`verification.rs`): throttled resend, same answer verified or not.
- `PasswordConfirmation` (`password_confirmation.rs`): session timestamp bound to user, timeout, middleware.
- `Profile` (`profile.rs`): name/email update gated on password confirmation for email change; password update through the guard.
- `PasswordPolicy` (`password_policy.rs`): length, 72-byte ceiling, identity containment, email/name normalization.
- Events (`event.rs`): registered, login succeeded/failed, two-factor enabled/disabled, recovery code used, password updated/reset. IDs and login only, never credentials.

## Hostile coverage

- Credential stuffing: 5 failures/minute per login+IP by default, checked before bcrypt; cache failure fails closed; throttle key hashed so cache holds no emails; limit identical for existing and nonexistent logins.
- Enumeration/timing: unknown login, wrong password, and passwordless account return the same error; credential timing is the framework guard's equalized path; forgot-password answers identically for known, unknown, and malformed emails; verification resend answers identically verified or not; duplicate registration is generic.
- Tokens: reset/verification tokens are framework-issued (entropy, expiry, single-use verified in source); fortify adds request throttling and checks password policy before token consumption so a weak password does not burn a reset link.
- Session fixation: login and two-factor completion go through the guard, which regenerates the session ID; pending challenge holds no credential, expires in 5 minutes, 5 attempts, bound to the account that passed the password step.
- Two-factor: 160-bit secret, encrypted at rest with the app key, redacted Debug, weak/malformed secrets refused on parse, constant-time code compare, replay counter, window clamped to at most 2 steps, recovery codes 6-6 from a look-alike-free alphabet stored as SHA-256 hashes and spent single-use, malformed stored enrollment is an error rather than a bypass, disabling two-factor in config refuses enrolled logins instead of dropping the factor.
- Password policy: minimum 12 by default (configurable 8 to 72), framework 72-byte ceiling enforced, control characters refused, password containing email local part or account name refused, optional mixed case/numbers/symbols.
- Error leakage: errors carry no account existence, no secrets in events/logs; config validation fails closed with ranges on every numeric setting.

## Verification

Run 2026-12-15 in an isolated copy (`~/workspace/.tmpdir/fortify-horizon-iso`, fortify+horizon only) because the shared workspace build lock was held by parallel builders; the real workspace `cargo metadata` resolves with both crates as members. Offline, `-j 2`:

- `cargo test`: 24 passed (6 unit incl. RFC 6238 vectors, 8 integration, 10 red-team), 0 failed. Doc tests: 5 ignored (examples are `ignore`d, API names checked against source).
- `cargo clippy --all-targets -- -D warnings`: clean.
- `cargo fmt --check`: clean.
- `cargo package --list`: complete (src, README, DOCUMENTATION, CHANGELOG, LICENSE). `cargo publish --dry-run` was attempted and timed out compiling under machine contention; not completed, nothing published.

## Facade wiring spec (coordinator)

In `rupirate/Cargo.toml` dependencies:

```toml
rupirate-fortify = { version = "0.1", path = "../rupirate-fortify", optional = true }
```

In `rupirate/Cargo.toml` features (alphabetically after `feed`, before `holidays`):

```toml
fortify = ["dep:rupirate-fortify"]
```

In `rupirate/src/lib.rs` (same position):

```rust
#[cfg(feature = "fortify")]
pub use rupirate_fortify as fortify;
```

User install: `rupirate = { version = "0.3", features = ["fortify"] }`. Provider path: `rupirate::fortify::FortifyServiceProvider`.

## Caveats

- Own audit, not independent. No real-app run. No live mail tested; reset/verification mail flow relies on framework primitives plus test-app wiring.
- The application owns user storage and two-factor persistence; updated `StoredTwoFactor` must be persisted before responding, as documented.
- Throttling needs a shared cache store across servers; a per-process cache throttles per process.
- Login identifier is normalized trim+lowercase (email-shaped). Case-sensitive username logins are not supported by the throttle/normalization.
- Headless by design: no routes, views, or user table. No passkeys, social login, or token issuance (sanctum/passport own tokens).
- Two-factor secret encryption depends on app key management and rotation.
- Design defaults chosen by builder: password minimum 12, login throttle 5/minute, reset/verification throttle 5/hour, challenge 5 attempts/5 minutes, 8 recovery codes, generic duplicate-registration refusal.

## Needs from user

- Approve ship (publish 0.1.0, facade wiring, push) when ready. Nothing shipped yet.
- Confirm the design defaults above, especially generic duplicate-registration refusal and password minimum 12.
