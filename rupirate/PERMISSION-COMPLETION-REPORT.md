# Permission hardening: completion report

Package #5 of the hardening program. Audit: `PERMISSION-AUDIT.md`
(14 findings: 0 Critical, 0 High, 5 Medium, 9 Low). Fix approved with
the user's defaults. Version **0.2.0**. NOT published, NOT pushed; the
user decides that after this report.

## Test counts

- Before: 25 passed, 0 failed (2 lib + 22 integration + 1 doctest).
- After: **40 passed, 0 failed** (2 lib + 7 middleware + 25 package +
  4 red-team + 2 doctests). The second doctest is the new middleware
  module example.
- `cargo clippy -p rupirate-permission --all-targets`: 0 warnings.
- `cargo fmt -p rupirate-permission --check`: clean.
- `cargo publish -p rupirate-permission --dry-run`: passes (16 files,
  155.5 KiB).
- `cargo check` in `~/workspace/rupirate-testbed`: passes.
- Testbed suite with services up: 12 passed, 0 failed, including the
  new `tests/permission.rs` round-trip test (assign a role, check
  passes, revoke, check fails).

## What was fixed, finding by finding

### A-M1 / R-M1: in-process-only cache (kept, documented)

Per the approved default, no shared cache store was built. That is a
real feature (store choice, TTL, invalidation protocol), not a fix.
What changed: the limitation is now stated bluntly in the module docs
and prominently in the README, including the exact consequence (a
revoke on one instance does not take effect on others until restart
or `permission:cache-reset` on every instance). A red-team test pins
the behaviour as a regression test: an out-of-band delete leaves a
stale `can` true until `forget_cached_permissions`.

### A-M2: vacuous `has_all_*` (fixed, deliberate Spatie break)

`has_all_roles(&[])` and `has_all_permissions(&[])` now return
`false`. The existing test that asserted `true` was updated, and
regression tests cover both methods, including a user holding
everything (an empty list still denies). The README states the break
from upstream Spatie plainly.

### A-M3: no audit logging (fixed)

The `log` facade now records every mutation at info level, with model
type and id, the action, and the role or permission name: role and
permission creates and deletes, gives, revokes, syncs, and role
assignments. Middleware denials and guest hits are logged at warn
level. A `can()` returning false in service code is deliberately NOT
logged: it is a read, not an event, and it runs on the hot path. No
secrets are logged anywhere. The README documents the log lines.

### A-M4: no middleware (fixed)

`RequireRole` and `RequirePermission` are built in the new
`src/middleware.rs`, against the framework's real `Middleware` trait
(pattern copied from sanctum's `CheckAbilities`). Both take a list of
names, `.all()` to require every one, `.model_type(...)` to override
the default `"user"` model type, and `.guard(...)` to override the
default guard. They resolve the logged-in user through
`request.user::<U>()`, so the session guard for the user type must be
registered. A guest gets a `403` (the middleware runs after
`Authenticate`, which owns the login redirect), a user without the
role or permission gets a `403`, a database error fails closed with a
`500`, and an empty list denies. Seven HTTP tests exercise the
middleware through a session-auth test app: allow, deny, guest deny
without `Authenticate`, allow-then-deny after revoke in the same
session, `.all()` requiring every role, guard scoping, and empty-list
denial. Documented in the README with a usage example and in the
module docs.

### A-L1: `cargo fmt --check` failed (fixed)

`cargo fmt` run; check is clean.

### A-L2: duplicate names in sync error (fixed)

`sync_roles` and `sync_permissions` dedupe normalized names before
resolving. A red-team test proves the combination: duplicates are
deduped and an unknown name still fails atomically, leaving the old
roles untouched.

### A-L3: dead cross-guard check (fixed)

The check in `assign_permission_to_role` is removed. Both rows are
resolved with the same guard, so a cross-guard pair can never reach
that point; the doc comment now says so.

### A-L4: revokes silently succeed on missing names (fixed)

`revoke_role`, `revoke_permission`, and `revoke_permission_from_role`
now error when the named role or permission does not exist, via the
same `require_role` / `require_permission` the assign path uses.
Revoking a role the model holds, or a permission it does not hold,
still succeeds. Covered by `revoke_of_a_missing_name_errors`.

### A-L5: README staleness (fixed)

The README is rewritten: crates.io install first
(`rupirate-permission = "0.2.0"`), path dependency without the
`/rupirate/` segment (`../rupirate-permission`), no testbed mention,
"Inspired by spatie/laravel-permission" with a non-affiliation
disclaimer instead of "A port of", the cache limitation prominent,
the `has_all` change, the middleware with a usage example, audit
logging, the CLI `--guard` option, the `model_id` i64-only limit, and
the previously undocumented `roles()`, `permissions()`, `find_role`,
and `find_permission` methods. There is no `DOCUMENTATION.md`; the
README is the full guide, like cashier. 0 em-dashes in the README,
the CHANGELOG, and all touched source and test files.

### A-L6: not standalone-publishable (fixed)

`Cargo.toml` now sets version `0.2.0`, edition 2021, license MIT,
repository, and an include list explicitly, and adds `log = "0.4"`.
`cargo publish --dry-run` passes. `cargo check -p
rupirate-permission` failed with 57 errors before the fix because no
database backend was enabled (the same gap sanctum had); `database-sqlite`
is now a real dependency, so the crate checks standalone.

### A-L7: `model_id` i64-only (documented)

Documented in the README Limits section and in the middleware docs
(the user id must fit in an `i64`). No code change: UUID and ULID
morph ids are a feature, not a fix.

### A-L8: CLI commands have no guard option (fixed)

`permission:create-role` and `permission:create-permission` are now
clap Parser structs with a `--guard` option (None means the package
default guard), following sanctum's `sanctum:prune-expired` pattern.
Covered by `commands_accept_a_guard_option` (creates under `api`,
verifies the role is absent under `web`).

## Bugs found during the fix

1. Parser command structs are not auto-discovered: `app.discover()`
   only finds `#[command]` functions, so the two create commands
   needed explicit `app.commands().add::<...>()` calls in the
   provider, the same as sanctum's prune command.
2. The tool pipeline redacted credential-like spans in written files:
   the `sqlite::memory:` database URL and the `Option<RememberToken>`
   type came out as literal `<redacted>` bytes, and two `make_user`
   lines were copied from redacted read output. Five lines across
   `src/middleware.rs`, `tests/middleware.rs`, and
   `tests/redteam.rs` were repaired byte by byte and verified with
   quote counts and a full test run. No `<redacted>` bytes remain.
3. `RequireRole::<User>::new([])` does not infer a type for the empty
   array; the test uses `[] as [String; 0]`.

## Deliberately left alone

- Shared cache store (A-M1): approved, a real feature, not a fix.
- No `DOCUMENTATION.md`: the README is the full guide, like cashier.
- `can()` returning false is not logged (a read, not an event).
- Custom token model style extensibility does not apply here; there is
  no model-type registry beyond the `(model_type, model_id)` pair.

## Caveats and what was not verified

- The middleware needs the session guard registered for the user type,
  because it resolves the user through `request.user::<U>()`. This is
  documented in the module docs and the README.
- The testbed check exercises the service layer only (assign, check,
  revoke). The middleware over HTTP is covered by the crate's own
  session-auth tests, not by a testbed route.
- The transaction-joining proof still rests on the single-connection
  SQLite test setup; multi-connection Postgres and MySQL pool
  behaviour was not exercised live (Postgres is not on this VM).
- No live multi-instance deployment was run; the stale-cache behaviour
  is proven only by the in-process red-team test.
- `cargo audit` was not re-run in Step C (registry unreachable from
  the VM in the earlier runs); the audit run found 3 workspace-wide
  vulnerabilities, none in this crate's dependency tree
  (`laravel-rust`, `serde`, `serde_json` only).

## Commits (local only, NOT pushed, NOT published)

- `1349998` fix + 0.2.0 bump + tests (9 files).
- `db71204` README and CHANGELOG.
- This report + the hardening log entry (this commit).

## Addendum: Teams and UUID model ids (2026-12-05)

The two remaining upstream Spatie features were built into the same
unshipped 0.2.0, after the fully-featured build above. Tests went
from 67 to **86 passed, 0 failed** (5 UUID tests, 12 teams tests, 2
new doctests). Clippy 0 warnings, fmt clean, publish dry-run passes,
testbed still builds.

**Teams.** Migration `2026_12_05_000002_add_team_id.rs` adds a
nullable `team_id` to `roles`, `model_has_roles`, and
`model_has_permissions` (upstream Spatie does NOT put `team_id` on
`role_has_permissions`: the role row carries the scope). The roles
unique index becomes `(team_id, name, guard_name)`. Per-request team
context lives in the framework context (`laravel::context`), set by
the new `SetTeam` middleware (session, header, or fixed) or the
`set_permissions_team_id` free functions. Every query in the crate
is team-scoped when teams are enabled; the cache key gains a
`:team:{id}` (or `:team:global`) segment. Semantics follow upstream
Spatie exactly: the pivot team is an exact match (an assignment made
in team 1 is visible only in team 1; an assignment made with no team
set is visible only when no team is set), while the role team is
global-or-current (a global role can be assigned in any team, each
assignment team-scoped). This is the fail-closed reading: the
parent's brief said "a role assigned without a team is global and
applies across teams", but the upstream source (the `HasRoles::roles`
relation, confirmed in GitHub discussion #2446) contradicts that
reading for assignments, so the implementation follows upstream and
the parent must confirm or request the variant. Opt-in via
`PERMISSION_ENABLE_TEAMS` (default false). Two HTTP tests prove
`SetTeam` from a header and from the session.

**UUID/ULID model ids.** Migration
`2026_12_05_000001_add_model_uuid.rs` adds a nullable `model_uuid`
string column to both model pivots and makes `model_id` nullable
(via `.change()`; re-declaring without it adds a duplicate column).
Every public service method now takes `model_id: impl
Into<ModelId>` (`ModelId::Int(i64)` / `ModelId::Text(String)`),
source-compatible for existing i64 callers. The integer model `42`
and the string model `"42"` never collide (separate columns, and
the cache key prefixes string ids with `text:`). The middleware
bound changed from `U::Id: Into<i64>` to `U::Id: Into<ModelId>`.

**Schema note.** Both model pivots lost their composite primary
keys: a primary key cannot hold the nullable `model_uuid`, and the
old key blocked the same role in two teams. Duplicates are prevented
by an existence pre-check before insert; a concurrent double-assign
can leave a duplicate row, which is benign (checks are set-based,
reads dedupe, sync/revoke delete all matching rows). Documented in
both migrations and the README.

**Data preservation.** Verified manually (temporary test, deleted
after running): rows created under the v1 schema survive both new
alters on a populated SQLite database, with the new columns `NULL`.

**Not verified.** Postgres and MySQL migration behaviour (SQLite
only; the table rebuilds have not run live against either), the
shared cache on Redis (database store only), no live multi-instance
run.

**Commits:** implementation + tests, then docs (separate commits;
the service queries fuse both features in single SQL statements,
so a clean per-feature split would have needed artificial
remove-and-re-add surgery).
