# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- First release. `Impersonation::take` and `leave` on the framework session guard, with session ID regeneration both ways and no remember cookie for the impersonated user.
- `CanImpersonate` (fail-closed default) and `CanBeImpersonated` permission hooks, no nesting, no self-impersonation, and impersonators protected from impersonation unless `IMPERSONATE_ALLOW_IMPERSONATORS` is on.
- Audit events for takes, leaves, and refusals, `protect_from_impersonation` middleware for sensitive routes, and an `IMPERSONATE_ENABLED` kill switch that never traps a running impersonation.
- Hardening: leaving refuses a session that is not acting as the impersonated user, state recorded under another guard or user type, and corrupt state, while corrupt state still blocks nesting and sensitive routes and `force_leave` clears it. A take whose audit event cannot be dispatched is rolled back. Session key and guard name must be plain names, so they cannot overwrite framework session state or forge audit lines. Refusals carry `401`/`403`/`409` statuses instead of `500`.
- `ExpireImpersonation` middleware and `IMPERSONATE_TTL_MINUTES` (default 60, `0` off): stale impersonations are invalidated and recorded on the audit trail.
