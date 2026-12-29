# Changelog

## 0.3.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- Framework login throttling is now on by default (five attempts per minute) for credential attempts.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- First release. `Impersonation::take` and `leave` on the framework session guard, with session ID regeneration both ways and no remember cookie for the impersonated user.
- `CanImpersonate` (fail-closed default) and `CanBeImpersonated` permission hooks, no nesting, no self-impersonation, and impersonators protected from impersonation unless `IMPERSONATE_ALLOW_IMPERSONATORS` is on.
- Audit events for takes, leaves, and refusals, `protect_from_impersonation` middleware for sensitive routes, and an `IMPERSONATE_ENABLED` kill switch that never traps a running impersonation.
- Hardening: leaving refuses a session that is not acting as the impersonated user, state recorded under another guard or user type, and corrupt state, while corrupt state still blocks nesting and sensitive routes and `force_leave` clears it. A take whose audit event cannot be dispatched is rolled back. Session key and guard name must be plain names, so they cannot overwrite framework session state or forge audit lines. Refusals carry `401`/`403`/`409` statuses instead of `500`.
- `ExpireImpersonation` middleware and `IMPERSONATE_TTL_MINUTES` (default 60, `0` off): stale impersonations are invalidated and recorded on the audit trail.
