# Changelog

## 0.4.0 — 2026-12-27

Breaking thin-shrink onto Laravel Rust 0.7. The framework now ships login throttling, TOTP two-factor authentication with recovery codes, and password confirmation, so fortify deletes its duplicates and delegates. 0.3.0 below was prepared but never published (pin-only); this release takes the next minor number instead of reusing it, so the shrink is never confused with that preparation. The last published release is 0.2.0, and the minor bump from there signals the break. Full migration in DOCUMENTATION.md ("Upgrading from 0.2").

- **Removed: fortify TOTP two-factor.** `TwoFactor`, `TotpSecret`, `RecoveryCodes`, `StoredTwoFactor`, `Enrollment`, the pending-challenge session state, and `Authentication::complete_two_factor` / `pending` / `cancel_two_factor` are gone. Enrollment, QR codes, secret storage, challenge, replay refusal, and recovery codes are the framework's (`laravel::auth::TwoFactor`, the `two_factor` user column). **Enrolled users must re-enroll**: the old stored form cannot be converted (no public constructor builds framework credentials from an existing secret, and hashed recovery codes cannot be unhashed), and old recovery codes stop working at the upgrade. Kept: `TwoFactorGate` (`fortify.two_factor()`) with the fail-closed `FORTIFY_TWO_FACTOR_ENABLED` toggle and the fortify audit events. Route enrollment/challenge handlers through the gate or the toggle does not hold. Disable stays allowed while the toggle is off, behind password confirmation, as the lock-out escape hatch.
- **Removed: fortify password confirmation.** The confirmation session state, `Confirmation`, `require_password_confirmation` middleware, and `is_confirmed` / `ensure_confirmed` / `forget` are gone; `Auth::confirm_password` and `RequirePassword` are the framework's. Kept: `PasswordConfirmation::confirm` under the shared per-account current-password failure budget, and `require_password()` handing the configured timeout to the framework middleware. `Profile::update` no longer checks confirmation in-handler (the framework exposes freshness only through middleware): put the email-change route behind `RequirePassword`.
- **Removed: fortify pair login throttle.** `LoginAttempts::key` and the per-login-and-address bucket are gone; the framework guard counts that bucket and fortify hands it the configured limit via `PendingAttempt::throttle`, so there is no double-counting and `FORTIFY_LOGIN_MAX_ATTEMPTS` actually sets the limit. Kept: the distributed budgets the framework does not have (per login across addresses, per address across logins), the generic credential refusal, and the audit events. Behavior: the framework counts every attempt before checking the password and clears on a correct password (fortify counted failures only); a pair-throttle refusal is the framework's `429` validation error; failed login-code verifications no longer feed the pair throttle.
- **Changed signatures:** `Authentication::attempt(&auth, login, password, ip, remember)`, `LoginCodes::verify(&auth, login, code, ip, remember, find_user)`, `Authentication::logout(&auth)`, `PasswordConfirmation::confirm(&auth, password)`, `Profile::update(current_email, name, email, closure)` — session arguments and two-factor loader closures dropped throughout. `LoginOutcome::TwoFactorRequired` is now a unit variant (the framework does not hand back the challenged user). Login-code and registration/reset logins go through `login(&user).with_two_factor()`.
- **Removed configuration:** `FORTIFY_ISSUER`, `FORTIFY_TWO_FACTOR_WINDOW`, `FORTIFY_RECOVERY_CODE_COUNT`, `FORTIFY_TWO_FACTOR_MAX_ATTEMPTS`, `FORTIFY_TWO_FACTOR_CHALLENGE_SECONDS` are ignored. Framework parameters apply: eight recovery codes, five code attempts per minute per account, ten-minute challenge, application name as issuer.
- **Removed errors:** `ChallengeExpired`, `InvalidTwoFactorCode`, `PasswordConfirmationRequired`. Delegated refusals keep the framework's error shape.
- **Dependencies:** `hmac`, `sha1`, and `subtle` dropped with the TOTP implementation.
- Kept unchanged in scope: registration, one-time login codes, enumeration-safe password reset and email verification wrappers with request throttling, password policy extras, profile email-change reporting, fail-closed toggles, and audit events.
- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.3.0 — 2026-12-27 (prepared, never published)

- Pin-only preparation for Laravel Rust 0.7, superseded by 0.4.0 above before any publish. Kept here so the version gap is explained, not mistaken for a missing release.
- Laravel Rust 0.6 added framework two-factor authentication, password confirmation, and default login throttling (five attempts per minute, 429 for JSON clients). That wave left this package unchanged in scope and noted the double-throttling cap; 0.4.0 is the shrink that note was waiting for.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- Added one-time login codes for passwordless login: the package generates and hashes the code, your closure delivers it. Single-use, expiring, attempt-limited, and still behind the two-factor challenge for enrolled accounts (`FORTIFY_LOGIN_CODE_*`).

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- First release. Headless authentication flows on the framework session guard: registration, throttled login, password reset, email verification, password confirmation, profile and password update, and TOTP two-factor authentication with encrypted secrets, replay refusal, and hashed single-use recovery codes.
