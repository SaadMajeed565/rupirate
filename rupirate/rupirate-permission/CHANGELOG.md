# Changelog

## 0.7.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- Default table-name inflection changed in Laravel Rust 0.6; models without an explicit table must be checked before deploy. PostgreSQL `ip_address` columns now migrate as `inet`.

## 0.6.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- Documentation now states the error mapping plainly: there is no typed validation error, so invalid input propagated from a handler answers `500`, not `422`.

## 0.5.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.


Docs correction: README claimed audit logging of grants, revokes,
syncs, and deletes; the package does not implement audit logging.
Claim removed. No code change.

## 0.5.0 — 2026-12-15

API split, no behaviour change. Roles get their own class: everything
about roles now lives on `Roles` (`create`, `find`, `delete`, `all`,
`assign_permission`, `revoke_permission`, `permissions_of`, `give`,
`revoke`, `sync`, `of_model`, `has`, `has_any`, `has_all`), and
`Permissions` keeps everything about permissions under the same short
names (`create`, `find`, `delete`, `all`, `give`, `revoke`, `sync`,
`of_model`, `direct_of_model`, `can`, `has`, `has_any`, `has_all`,
`has_direct`, `forget_cached`). Assignment verbs live on the class of
the thing being assigned. The provider registers both classes as
singletons, so `resolve::<Roles>()` and `resolve::<Permissions>()`
both work, and both share one internal engine: guard scoping, team
scoping, wildcards, and shared-cache invalidation are identical
whichever class a write goes through. New queries:
`Roles::permissions_of` (what a role holds; a missing role errors and
is never auto-created) and `Permissions::direct_of_model`. Every
pre-0.5.0 method on `Permissions` (`create_role`, `give_role`,
`has_role`, `assign_permission_to_role`, `create_permission`,
`has_permission`, and the rest) remains as a deprecated shim
delegating to the same engine, so existing code compiles with
warnings. No config change. Also fixed: the model-uuid migration combined
`drop_primary` with making `model_id` nullable in one alter, which
Postgres rejects (`column "model_id" is in a primary key`, proven
live 2026-12-15); it now drops the pivot primary keys first, and
`tests/live_postgres.rs` (gated on `PERMISSION_TEST_DATABASE_URL`,
with `database-postgres` as a dev-only feature) proves every
migration plus the full flow on live Postgres 16, including an
upgrade from the pre-uuid schema with rows preserved; the same
variable runs the whole test suite against Postgres (verified on
Postgres 16.16, 2026-12-17). The shared cache
is likewise proven on live Redis 7.0 (direct and role-level revokes
visible across instances), so the docs no longer call the redis
store untested.

## 0.4.1 — 2026-12-09

- Docs only: fixed the DOCUMENTATION.md and LICENSE links to absolute GitHub URLs so they work from crates.io. No code changes.

## 0.4.0 — 2026-12-09

- Laravel Rust 0.3: sqlx removed, unified database API; `AnyTransaction` renamed to `Transaction`.

## 0.3.3 — 2026-12-08

Docs only, no code changed. README.md and DOCUMENTATION.md examples now use
the facade import paths (`rupirate::permission::`), with the import-path note
flipped and the facade recommendation line added. The direct install snippets
now say 0.3.3.

All notable changes to `rupirate-permission` will be documented in this file.

## 0.3.2 - 2026-12-08

Docs only, no code changed. DOCUMENTATION.md now shows the facade install instructions first (`cargo add rupirate --features permission`), matching the README. The direct install snippets now say 0.3.2.

## 0.3.1 - 2026-12-08

Docs only, no code changed. README now shows the facade install
instructions (`cargo add rupirate --features permission`). The direct
install snippets now say 0.3.1.

## 0.3.0 - 2026-12-07

Laravel Rust 0.2 support: the framework pin moves from 0.1 to 0.2
and the `migrations!` macro moves to the module-level declaration
form. No feature changes. Breaking because the framework dependency
crossed a minor version.

Docs only, no code changed. The README and DOCUMENTATION.md install
snippets are updated to 0.2.3: the 0.2.2 bump did not touch them, so
they still said 0.2.1. DOCUMENTATION.md now references the source
file names where needed (for example `src/permissions.rs`,
`src/middleware.rs`, `src/teams.rs`).

## 0.2.2 - 2026-12-05

Docs only, no code changed. The README is rewritten short to the
two-file spec (80-150 lines: features, install, one Quick Start,
config table, limitations). DOCUMENTATION.md is rewritten as a full
Laravel-style guide with a table of contents, one running example,
and one section per feature. The HTML anchor tags are removed from
DOCUMENTATION.md: they rendered as visible code in some viewers, and
GitHub and crates.io generate heading anchors automatically.

## 0.2.1 - 2026-12-05

Docs only, no code changed. The README is rewritten as a walkthrough:
one blog example carried end to end, five Concepts sections, five
narrated steps, and the seven checks explained one by one. The audit
logging section now states that a `can()` returning false is
deliberately not logged, and the Teams section matches the code on
the unparsable-header case.

## 0.2.0 - 2026-12-05

- Added Teams (upstream Spatie's teams feature), opt-in via
  `PERMISSION_ENABLE_TEAMS` (default `false`): a nullable `team_id`
  on `roles` and both model pivots, per-request team context
  (`SetTeam` middleware from session, header, or a fixed team, plus
  `set_permissions_team_id` / `get_permissions_team_id` /
  `clear_permissions_team_id`), team-scoping on every query, and
  team-aware cache keys. A role created in a team belongs to that
  team; a role created with no team set is global and can be assigned
  in any team; an assignment is scoped to the team it was made in,
  and a global assignment does not apply across teams (the
  fail-closed reading of upstream Spatie). `create_role` uses the
  active team, `create_role_in_team` takes an explicit team,
  `find_role` prefers the team role and falls back to the global
  role, and `permission:show` prints each role's team when teams are
  enabled.
- Added UUID and ULID model ids: every service method takes a
  `ModelId` (`Int(i64)` or `Text(String)`), so apps with string
  primary keys pass a UUID or ULID as-is. A nullable `model_uuid`
  column sits alongside the integer `model_id` on both model
  pivots; integer ids work unchanged, and the integer model `42`
  and the string model `"42"` never collide.
- Added `RequireRole` and `RequirePermission` route middleware. Attach
  after `Authenticate`; a user without the role or permission gets a
  `403`, a guest gets a `403`, a database error fails closed with a
  `500`. `new([...])` passes on any listed role or permission, `.all()`
  requires every one, `.model_type(...)` and `.guard(...)` override the
  defaults. An empty list denies.
- Added `RequireRoleOrPermission` middleware (upstream Spatie's
  `role_or_permission`): passes when the user holds any listed name as
  a role or as a permission, with the same `.all()` / `.model_type()` /
  `.guard()` API. An empty list denies, a guest gets a `403`.
- Added Spatie-style wildcard permissions, opt-in via
  `PERMISSION_ENABLE_WILDCARD` (default `false`): a granted `posts.*`
  implies `posts.create` and everything else under `posts`, `*.create`
  matches any `*.create`, and `posts.create,edit` matches both actions.
  Applied in `can`, `has_permission`, `has_any_permission`,
  `has_all_permissions`, `has_direct_permission`, and the middleware.
  A malformed granted name errors instead of matching silently.
- Added the `permission:show` command: lists all roles and
  permissions, with their guards.
- The permission cache is now a **shared cache store** instead of
  in-process only. Entries live in the framework's cache store
  (`CACHE_STORE`: use `database` or `redis` in production), keyed per
  `(model, guard)`. Every write bumps a shared generation counter, so
  a revoke on one instance is visible to every other instance sharing
  the store. Entries expire after `PERMISSION_CACHE_TTL_SECONDS`
  (default 3600). A cache failure never fails a check: the database is
  queried instead. `forget_cached_permissions()` is now `async` and
  bumps the shared generation; `permission:cache-reset` does the same.
  A once-per-process warning is logged when the default store is
  `memory` or `discard`.
- `has_all_roles(&[])` and `has_all_permissions(&[])` now return
  `false` instead of vacuously `true`. This is a deliberate break from
  upstream Spatie, in favour of never failing open.
- Added audit logging through the `log` facade for grants, revokes,
  syncs, deletes, and failed checks (actor, action, name; never
  secrets).
- `sync_roles` and `sync_permissions` now dedupe repeated names instead
  of failing on a duplicate, and pass the transaction handle explicitly
  to every query.
- `revoke_role`, `revoke_permission`, and `revoke_permission_from_role`
  now error when the named role or permission does not exist, instead of
  silently succeeding.
- Removed the dead cross-guard check in `assign_permission_to_role`.
- `permission:create-role` and `permission:create-permission` accept a
  `--guard` option (default: the package default guard).
- Fixed `cargo fmt --check` failures.
- The crate is now standalone-publishable (explicit version, edition,
  and license; include list; `cargo publish --dry-run` passes).
- README rewritten: crates.io install first, correct path dependency,
  middleware and audit logging documented, cache limitation stated
  plainly, `roles()`, `permissions()`, `find_role`, and
  `find_permission` documented.

## 0.1.0 - 2026-12-02

- Initial release.
