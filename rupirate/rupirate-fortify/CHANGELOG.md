# Changelog

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- Added one-time login codes for passwordless login: the package generates and hashes the code, your closure delivers it. Single-use, expiring, attempt-limited, and still behind the two-factor challenge for enrolled accounts (`FORTIFY_LOGIN_CODE_*`).

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- First release. Headless authentication flows on the framework session guard: registration, throttled login, password reset, email verification, password confirmation, profile and password update, and TOTP two-factor authentication with encrypted secrets, replay refusal, and hashed single-use recovery codes.
