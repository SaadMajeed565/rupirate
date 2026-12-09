# Permission audit — Step A (audit) + Step A2 (red-team)

- **Crate:** `~/workspace/rupirate/rupirate-permission/` (`rupirate-permission` 0.1.0, database-backed roles and permissions on `laravel-rust` 0.1.4)
- **Auditor:** Panda, re-read from scratch. The whole crate was read line by line — every `src/` file (906 lines), the test file (644 lines), README, CHANGELOG, Cargo.toml, the migration, and `build.rs` (1,759 lines total) — plus the framework's database layer it is built on (`laravel-rust-database-0.1.4`: the `query!` proc macro, `Connection::transaction` / task-local transaction joining, and `__bind_template`), because the crate's atomicity and SQL-safety claims rest on the framework. Every finding below was verified against the code I read myself; the one live proof (a duplicate-name sync failing and rolling back) was run as a throwaway test and deleted (see R-L1 / Step A2).
- **Date:** 2026-12-05
- **Commit audited:** `d73a552` ("Drop the planned brand-rename warning, rupirate is final") — the last commit that touched this crate; the working tree is clean. No code was changed by this audit. (Local HEAD at audit time was `70c9de2`, a socialite completion report that does not touch this crate.)
- **Verification runs (mine, not inherited):** `cargo test -p rupirate-permission` — 2 lib unit tests + 22 integration tests + 1 doctest pass, 0 failed, 0 ignored. `cargo clippy -p rupirate-permission --all-targets` — clean, no warnings. `cargo fmt -p rupirate-permission --check` — **fails** (see A-L1). `cargo audit` ran fresh (0.23.0): 3 vulnerabilities workspace-wide (calamine 0.38 RUSTSEC-2026-0628, lopdf 0.35 RUSTSEC-2026-0187, rsa 0.9.10 RUSTSEC-2023-0071) — **none is in this crate's tree** (`cargo tree -p rupirate-permission --all-features`: laravel-rust, serde, serde_json only). No `unsafe` blocks, no `unwrap()`/`expect()` in production code (the two `unwrap()` hits are in `#[cfg(test)]` unit tests).
- **Background read (context only):** `~/workspace/rupirate/SOCIALITE-AUDIT.md`, `CASHIER-AUDIT.md`, and `SANCTUM-AUDIT.md` (format and severity scale), `~/workspace/rupirate/QA-REPORT.md` (permission: M17 false-outcome test gaps fixed, 7 mutants all killed, "Ready" list with no package-specific blockers; the systemic RwLock-poison fix; the trademark recommendation to change "A port of" to "Inspired by" plus a non-affiliation disclaimer) and `FIX-REPORT.md`, `~/workspace/rupirate/HARDENING-LOG.md`, and the testbed's permission wiring (`~/workspace/rupirate-testbed/src/app.rs:26,100` — the provider is registered, nothing else; no routes or endpoints exercise permission).
- **Conventions:** every finding cites `file:line`. Anything not verified by reading code or running a test is marked **unverified**. Severity is impact × likelihood in this crate as written, not in a hypothetical hardened deployment. Findings in the framework's database layer are marked **[framework]** — the crate inherits them and cannot fix them in-crate, but they bound what this crate can claim.

## Summary — finding counts

| Section | Critical | High | Medium | Low | Total |
|---|---|---|---|---|---|
| Step A — audit (production readiness, quality, tests, docs) | 0 | 0 | 4 | 8 | 12 |
| Step A2 — red-team (attack traces) | 0 | 0 | 1 | 1 | 2 |
| **Total** | **0** | **0** | **5** | **9** | **14** |

Headline: the core is sound. Guard isolation holds (a `web` admin is never an `api` admin), model-type isolation holds, assignment is strict by default (a typo errors instead of creating a role), names are normalized (trimmed, empty/control/overlong rejected), the cache's generation counter makes the single-process read path sound, and the `sync` operations really are atomic — I suspected the unused `_tx` handle meant they were not, tested it live, and the rollback worked. The findings live in the architecture around that core: the cache is in-process only, so a revoke on one instance does not take effect on others; `has_all_roles(&[])` and `has_all_permissions(&[])` are vacuously true (a fail-open shape); there is no audit logging for grants and revokes and no middleware; and the crate is not publishable as-is (workspace-inherited version, stale README). No Critical and no High was found.

## Framework facts verified (read the framework source, not assumed)

- **Interpolated values in `db::query!` are bound parameters, not string interpolation.** The proc macro (`laravel-rust-database-macros-0.1.4/src/query.rs:50-75`) turns `{name}` into `__bind_template(&mut sql, &name)`, and `__bind_template` (`laravel-rust-database-0.1.4/src/db/query.rs:187-196`) appends a `?` (or `$N` on Postgres) and calls `.bind(value)`. A role or permission name containing quotes or SQL syntax cannot break out of the parameter. There is no SQL injection through this crate's queries.
- **Queries inside `db::transaction` join the open transaction even when the handle is unused.** `Connection::joined` (`laravel-rust-database-0.1.4/src/db/connection.rs:217-243`) returns the open transaction level for the current task, and a query on a connection handle joins it unless the handle was built with `outside_transaction()` (whose docs say the opposite: "The queries run on another pooled connection, so they don't see the transaction's uncommitted rows, and the transaction's rollback doesn't undo them"). So `sync_roles` / `sync_permissions` passing `_tx` and calling bare `db::query!(...)` still run inside the transaction — by task-local joining, not by the handle. Proven live (see R-L1): a duplicate-name sync fails with a unique violation and the DELETE plus the first INSERT roll back. The docstring's atomicity claim holds — but the code relies on an implicit framework behavior instead of the explicit `db::query!(tx, "...")` form the framework's own docs use.
- **The cache's generation counter is sound for a single process.** `permissions_of` (`src/permissions.rs:527-562`) loads the generation, queries, then re-checks it under the write lock before inserting; `forget_model` / `forget_all` bump the generation before touching the cache. A read that queried before a write committed cannot re-insert its stale snapshot, because the write's bump always precedes its cache removal and always follows its DB commit. Traced by hand; no race found.
- **The migration's constraints are what the code relies on.** Unique `(name, guard_name)` on `roles` and `permissions` (the concurrent-create race handling depends on it); composite PKs on all three pivots (the duplicate-insert-swallowing depends on them); cascading FKs (the delete-cascade claims depend on them); indexes on `(model_type, model_id)` on both model pivots (the `permissions_of` / `roles_of` lookups depend on them). All present in `database/migrations/2026_12_02_000001_create_permission_tables.rs`.

## Dependency audit

- `cargo tree -p rupirate-permission --depth 1`: direct deps are `laravel-rust` 0.1.4, `serde` 1.0.229, `serde_json` 1.0.154. No advisory hits any of them. A fresh `cargo audit` (0.23.0) ran against the workspace: 3 vulnerabilities (calamine 0.38 RUSTSEC-2026-0628, lopdf 0.35 RUSTSEC-2026-0187, rsa 0.9.10 RUSTSEC-2023-0071) plus the chrono-unmaintained warning — **none is in this crate's tree** (checked with `cargo tree -p rupirate-permission --all-features`).

---

## Step A — Audit findings

### Medium

**A-M1 — The cache is in-process only: a revoke on one instance does not take effect on others.**
`src/permissions.rs:14-22` (module docs) and `README.md` ("Cache (read this)") are honest about it: "A revoke on instance A does not clear instance B — call `permission:cache-reset` ... on every instance after out-of-band changes". The consequence is that revocation — the core security operation of this crate — is not effective in a multi-instance deployment until every instance is restarted or reset. A revoked user keeps access on the instances that cached their permissions, indefinitely (there is no TTL; entries live until a local write or a reset). Upstream Spatie uses the framework's shared cache store with a flush, so a revoke propagates. Rated Medium rather than High because the limitation is documented in two places and single-instance deployments are unaffected; the fix is a shared cache store (or a TTL), which is a design decision, not a one-line patch. See also R-M1 for the attack trace.

**A-M2 — `has_all_roles(&[])` and `has_all_permissions(&[])` are vacuously true (fail-open).**
`src/permissions.rs:617-635` (`has_all_roles`) and `:677-696` (`has_all_permissions`) use `.all()` over the wanted list, and `.all()` on an empty iterator is `true`. Both the code comments ("An empty list is vacuously true") and the README state it. The shape is the same as sanctum's R-M1 (`CheckAbilities::new([])` lets any authenticated token through), which was rated Medium and fixed to deny. The difference here is that upstream Spatie does the same thing — `hasAllRoles([])` is `every()` over an empty collection, which is `true` — so this is upstream parity, not a deviation. The risk is an app that builds the required list dynamically (from config, a route, a form) and passes an empty one: the check passes, and the route is unguarded. Needs the user's word: keep upstream parity, or deny on empty like sanctum. Rated Medium (fail-open shape in a check function; the existing test at `tests/package.rs:109-114` asserts the vacuous-true behaviour, so changing it also changes a test).

**A-M3 — No audit logging for grants, revokes, syncs, or deletes.**
Grep for `log::`, `tracing::`, `println!`, `eprintln!`, `dbg!` across `src/` returns nothing. `give_role`, `revoke_role`, `sync_roles`, `delete_role`, `assign_permission_to_role` — every security-critical mutation — is invisible. A rogue grant, a bulk revoke, or a deleted role leaves no trace in the crate's logs. Same class as sanctum A-M1 (Medium) and cashier A-L6 / socialite A-L7. Rated Medium here because grants and revokes are the crate's entire security surface, and the app's own logging is the only trail. The fix needs the log facade choice and the event list (must never log anything secret — there are no secrets in this crate, only names and ids).

**A-M4 — No middleware or route guards: upstream Spatie has `role` and `permission` middleware, this crate has none.**
The crate is service-only: `Permissions::can` / `has_role` / `has_permission` called from handlers. There is no middleware an app can attach to a route group (`role:admin`, `permission:edit posts`), and no guard helper. A forgotten `can()` call in a handler is an unprotected route, and there is no declarative place where the protection lives. Upstream Spatie's middleware is a core feature, not a nicety. Rated Medium (completeness vs upstream; the README never promises middleware, so it is a gap, not a false claim — but it is the gap most likely to cause an app to ship an unguarded route).

### Low

**A-L1 — `cargo fmt --check` fails (formatting drift).**
`cargo fmt -p rupirate-permission --check` reports diffs in `src/permissions.rs` (4 sites: the `delete_role` / `delete_permission` query formatting, the `require_role` error line, the `normalize_name` empty-name error) and `tests/package.rs` (several sites, mostly `assert!` wrapping and chained calls the formatter would collapse). The crate was presumably formatted under a different rustfmt version or edited after formatting. Low (cosmetic, but the other three hardened crates are fmt-clean, and a dirty `fmt --check` hides real diffs).

**A-L2 — Duplicate names in `sync_roles` / `sync_permissions` error instead of being deduped.**
`src/permissions.rs:355-393` (`sync_roles`) and `:445-483` (`sync_permissions`) resolve each name in order and insert each id, with no dedup. `sync_roles("user", 1, &["editor", "editor"])` fails on the second INSERT with a unique violation on the pivot PK — proven live by the audit's throwaway test (deleted after running): `UNIQUE constraint failed: model_has_roles.role_id, model_has_roles.model_type, model_has_roles.model_id`. A caller passing a list built from checkboxes or a config file with a duplicate gets an error instead of a clean sync. Upstream Spatie dedupes. Low (the error path is safe — the transaction rolls back, proven live — so this is a UX/correctness wart, not a privilege bug).

**A-L3 — The cross-guard check in `assign_permission_to_role` is dead code.**
`src/permissions.rs:499-506`: `if role.guard_name != permission.guard_name { return Err(...) }`. Both rows are resolved by `require_role` / `require_permission` with the same `guard`, and those lookups filter by `guard_name = {guard}` — so both guard names always equal `guard`, and the check can never fire. Harmless, but misleading: it suggests the author thought a cross-guard assignment could reach this point through this path. It cannot. Low (remove it, or keep it as a belt-and-braces assertion and say so).

**A-L4 — `revoke_role` / `revoke_permission` / `revoke_permission_from_role` silently succeed on missing names.**
`src/permissions.rs:327-340`, `:418-432`, `:510-527`: when the role or permission does not exist, the function returns `Ok(())` without doing anything. Idempotent revoke is defensible — but unlike the strict assign path, which errors on a typo (`give_role("user", 1, "admn")` fails, tested), a typo'd revoke silently does nothing and the caller believes the access was removed. An admin revoking `"admn"` instead of `"admin"` walks away thinking the user lost the role. Low (the end state is still "no such role held" when the name never existed — the danger is only the false belief when the name was a typo of a real role).

**A-L5 — README staleness: "Not on crates.io yet", the `/rupirate/` path, a testbed mention, and the "A port of" wording.**
`README.md:9-15`: the install block uses `{ path = "../rupirate/rupirate-permission" }` — the `/rupirate/` segment the user has twice corrected out of other crates' docs (the form is `../rupirate-permission`) — and says "Not on crates.io yet", which will be stale the moment the crate publishes. The same block mentions "the testbed, a sibling of the `rupirate/` checkout, uses exactly this form" — a testbed mention, which the user has said to remove from crate docs. And the header calls the crate "A port of `spatie/laravel-permission`": QA's trademark section (QA-REPORT.md:277) recommends changing "A port of" to "Inspired by" plus a per-README non-affiliation disclaimer ("Unofficial reimplementation inspired by spatie/laravel-permission (MIT). Not affiliated with or endorsed by Spatie or Laravel."). There is no `DOCUMENTATION.md` — the README (104 lines) is the full guide, which is acceptable (cashier does the same), but it does not document the `roles()` / `permissions()` listing methods or the `find_role` / `find_permission` lookups. Low (docs).

**A-L6 — Not standalone-publishable: version, edition, and license are workspace-inherited.**
`Cargo.toml`: `version.workspace = true`, `edition.workspace = true`, `license.workspace = true`, no `include` list. The crate cannot be published as-is; it needs the same explicit version/edition/license + include-list fix passport, sanctum, cashier, and socialite got. Version is 0.1.0. Low (packaging).

**A-L7 — `model_id` is `i64` only; UUID/ULID morph ids are not supported.**
Documented in `README.md` ("`model_id` is `i64` only in this version (UUID/ULID morph ids are not supported yet)"). Any model whose id is a UUID cannot use this crate. Low (completeness, documented).

**A-L8 — The CLI commands have no guard option.**
`src/commands.rs:6-42`: `permission:create-role <name>` and `permission:create-permission <name>` always create under the default guard (`None` → `PERMISSION_DEFAULT_GUARD`). There is no `--guard` flag, so an `api`-guard role cannot be created from the CLI. Low (completeness).

### Step A — verified good (not findings)

- Guard isolation holds: `web` and `api` roles/permissions with the same name are distinct rows, assignment and checks scope by guard, and a `web` check cannot see an `api` role. Covered by `tests/package.rs:guards_keep_roles_and_permissions_isolated` and `attack_default_guard_cannot_see_other_guard_admin`, both passing.
- Model-type isolation holds: `("user", 99)` and `("team", 99)` are distinct, covered by `attack_same_model_id_different_types_stay_isolated`.
- Assignment is strict by default: `give_role` with a typo errors ("does not exist") and creates nothing, covered by `missing_role_on_assign_errors_by_default`; auto-create is opt-in via `PERMISSION_CREATE_ON_ASSIGN`, covered by `create_on_assign_can_be_opted_in`.
- Duplicate assignment is idempotent: a second `give_role` for the same role is swallowed after the existence check, covered by `attack_duplicate_give_role_is_idempotent`.
- `sync` does not strip on a bad name: resolving all names before deleting means an unknown role errors before anything is removed, covered by `attack_sync_with_unknown_role_does_not_strip_existing`.
- Revoke clears the in-process cache without a reset command, covered by `attack_revoke_clears_in_process_cache_without_reset_command`.
- Out-of-band staleness is real and the reset fixes it: `cache_reset_clears_stale_permissions` deletes the pivot row directly, asserts the stale read still returns `true`, runs `permission:cache-reset`, and asserts `false`. The stale behaviour is proven by the crate's own test.
- Name normalization: leading/trailing whitespace is trimmed and collapses aliases (`"  admin  "` → `"admin"`), empty/whitespace-only/control-character/overlong (>255 chars) names are rejected, covered by `name_trimming_collapses_whitespace_aliases`, `attack_whitespace_padded_names_match_canonical_role`, and the `name_tests` unit tests.
- `sync` atomicity: the DELETE and INSERTs roll back together on a mid-loop failure — proven live by the audit's throwaway test (a duplicate-name sync fails with a unique violation; the pre-existing role survives and the new role is not added). See R-L1 for the mechanism.
- Checks fail closed on error: every check returns `laravel::Result<bool>` and propagates DB errors rather than defaulting to `true`; `has_direct_permission` returns `Ok(false)` when the permission does not exist; `has_any_role` / `has_any_permission` on an empty list return `false`.
- No wildcard over-granting is possible: there is no wildcard matching anywhere — `has_permission("edit.*")` matches only a permission literally named `edit.*`. Exact matching throughout.
- No SQL injection: every interpolated value in every `db::query!` is a bound parameter (verified in the framework's macro source — see "Framework facts verified").
- The concurrent-create race is handled: on a unique violation the loser re-reads and returns the winner's row instead of erroring (`create_role` / `create_permission`).
- Deletes cascade: FK cascades remove pivot rows when a role or permission is deleted, covered by `delete_role_cascades_pivots`.
- No `unsafe` blocks. No `unwrap()`/`expect()` in production code (the two hits are in `#[cfg(test)]`). No `TODO`/`FIXME`/`todo!`/`unimplemented!`. Clippy clean; tests green (see header).

---

## Step A2 — Red-team pass

### Threat model

**Assets:** the role/permission rows (who can do what); the pivot rows (who holds what); the in-process permission cache (what checks return right now).

**Entry points:** the `Permissions` service methods (called from app handlers and CLI commands — there are no HTTP routes in this crate); the database rows themselves (out-of-band writes, another instance, raw SQL); the environment (`PERMISSION_DEFAULT_GUARD`, `PERMISSION_CREATE_ON_ASSIGN`).

**Trust boundaries:** (1) app code ↔ the service (the app decides who may call `give_role` — the crate has no notion of an authorized caller; any handler that can resolve `Permissions` can grant any role); (2) this instance's cache ↔ the database (the cache trusts its snapshot until a local write or a reset); (3) one instance ↔ another instance (no shared invalidation); (4) guard names ↔ role/permission names (the guard is the only namespace separator).

**Likeliest attack paths, ranked:**
1. Revoked access persisting on another instance (stale cache) — R-M1.
2. An empty required-list passing a `has_all_*` check — A-M2 (fail-open shape).
3. Guard confusion — checked, not vulnerable (see below).
4. Cache-key collision between models — checked, not vulnerable.
5. A sync leaving a partial role set — checked, not vulnerable (the rollback works; see R-L1).

### Medium

**R-M1 — A revoked permission keeps granting access on every instance except the one that revoked it.**
- *Where:* the cache is in-process only (`src/permissions.rs:14-22`, `README.md`). `revoke_permission` calls `forget_model`, which clears the entry in *this* process's `RwLock<HashMap>`. Nothing notifies other processes. The crate's own test proves the stale read: `cache_reset_clears_stale_permissions` (`tests/package.rs:474-505`) deletes the pivot row out-of-band and asserts `has_permission` still returns `true` until `permission:cache-reset` runs.
- *The attack:* an admin revokes a compromised user's `deploy` permission on instance A (or via a CLI run against the database). Instance B — serving traffic behind the same load balancer — still has the permission cached and keeps authorizing the user's deploys, indefinitely, until B restarts or someone runs the reset command on B. There is no TTL, no version check, and no shared invalidation. The window is not seconds; it is "until someone notices and resets every instance".
- *Why Medium, not High:* the limitation is documented in the module docs and the README ("revoked users can keep access on other processes until restart or `permission:cache-reset`"), and single-instance deployments are unaffected. The fix is a shared cache store (or a TTL / a generation stamp in the database), which is a design decision. Rated Medium (the documented limitation with the largest blast radius in the crate).

### Low

**R-L1 — `sync_roles` / `sync_permissions` ignore the transaction handle (`_tx`); atomicity holds only because the framework joins the open transaction via task-local state.**
- *Where:* `src/permissions.rs:371-392` and `:461-482`: `db::transaction(async |_tx| { db::query!(...) ... })` — the closure's `_tx` is unused, and the queries are bare `db::query!(...)` calls with no connection argument. The framework's own docs show the explicit form `db::query!(tx, "...")`.
- *What I did:* I suspected the sync was not actually transactional and wrote a throwaway test (deleted after running) forcing a mid-loop failure: `sync_roles("user", 1, &["editor", "editor"])` — the second INSERT hits the pivot PK. The sync errored with `UNIQUE constraint failed: model_has_roles...`, and the state was **fully rolled back**: the pre-existing `viewer` role survived and `editor` was not added. The rollback works, because the framework's `Connection::joined` makes queries on the default connection join the open transaction in the current task (`laravel-rust-database-0.1.4/src/db/connection.rs:217-243`; `outside_transaction()` exists precisely to opt out).
- *Why it is still a finding (Low):* the atomicity is real but implicit — it depends on a framework behaviour the code never names, and on the queries running in the same task as the transaction (the framework errors if the transaction lives in another task). If the framework ever changed its default, or if a future edit moved the queries into a spawned task, the sync would silently stop being atomic and the docstring's promise ("inside one transaction so a mid-loop failure cannot leave a partial set") would become false with no test catching it. *Fix:* pass the handle explicitly — `db::query!(_tx, ...)` — the framework's documented pattern, which makes the atomicity visible in the code instead of inherited from task-local state. (The duplicate-name error that exposed this is A-L2.)

### Step A2 — checked and not vulnerable (no finding)

- **Guard confusion:** a `web` role cannot be assigned or checked under `api`, and vice versa — every assignment and check resolves the role/permission by (name, guard). Covered by the crate's own guard tests, both passing. `assign_permission_to_role` additionally refuses a cross-guard pair (though the check is unreachable — see A-L3).
- **Cache-key collision between models:** the key is the tuple `(model_type, model_id, guard)` — `("user", 1, "web")` and `("team", 1, "web")` are distinct entries, and the DB queries use the same triple. Covered by `attack_same_model_id_different_types_stay_isolated`.
- **Privilege escalation by assigning a role you should not be able to assign:** there is no authorization on the service itself — any code that can resolve `Permissions` can call `give_role` for any model. That is the crate's design (it is a library, not a gate); the app must restrict which handlers call it. Not a crate vulnerability, but worth stating: the crate cannot stop a handler that calls `give_role("user", attacker_id, "admin")`.
- **Wildcard over-granting:** no wildcard matching exists; all checks are exact string equality on the normalized name.
- **Name-normalization bypass:** trimming collapses whitespace aliases, and matching is exact on the normalized form, so `" admin "` and `"admin"` are the same role (tested) while `"Admin"` and `"admin"` are distinct roles that fail closed on a case-mismatched check. Control characters and empty names are rejected at every entry point (`normalize_name` is called by every public method that takes a name).
- **SQL injection:** impossible through `query!` — values are bound parameters (verified in the framework's macro source).
- **Fail-open on error:** checks propagate `Err` rather than defaulting to `true`; a DB outage denies rather than admits.
- **Partial sync on failure:** the transaction rolls back (proven live — see R-L1); and a sync with an unknown name fails before deleting anything (covered by `attack_sync_with_unknown_role_does_not_strip_existing`).
- **Stale cache after a local revoke:** the revoke clears the entry (covered by `attack_revoke_clears_in_process_cache_without_reset_command`). The cross-process case is R-M1.
- **Mass assignment:** there is no bulk-assign API that takes user input; every assignment goes through the named service methods, and the app decides what to pass.

---

## Proposed fixes (ranked by value vs effort)

Proposals only — none implemented.

| # | Fix | Value | Effort | Notes |
|---|---|---|---|---|
| 1 | Shared cache store (or TTL) so a revoke takes effect on every instance (A-M1 / R-M1) | Highest — revocation is the core security operation | Medium–High (design decision: which store, TTL vs invalidation) | Needs the user's word on the store and the semantics. |
| 2 | Decide the empty-list rule for `has_all_*` (A-M2) | High — fail-open shape in a check | Trivial (one-line change + test) | Needs the user's word: upstream parity (true) or deny like sanctum (false). |
| 3 | Audit logging for grants/revokes/syncs/deletes (A-M3) | High — the grant trail is the audit trail | Low (`log` facade, like the other crates) | Needs the user's word on the facade and the event list. |
| 4 | Role/permission middleware (A-M4) | Medium — the missing upstream feature most likely to leave a route unguarded | Medium (new feature, needs the framework's middleware API) | A feature, not just a fix; needs the user's word on scope. |
| 5 | Pass `tx` explicitly in the sync queries (R-L1) | Medium — makes the atomicity visible instead of inherited | Trivial (two closures) | The framework's documented pattern. |
| 6 | Dedupe names in `sync_roles` / `sync_permissions` (A-L2) | Low–Medium | Trivial (dedup before resolving) | Upstream parity. |
| 7 | Fix the README (A-L5): crates.io install first, path without `/rupirate/`, remove the testbed mention, "Inspired by" + non-affiliation disclaimer | Low–Medium | Low | Same pattern as the other crates. |
| 8 | Standalone publishing (A-L6): explicit version/edition/license + include list, bump to 0.2.0 | Low–Medium — the crate cannot be published as-is | Low | Same fix as passport/sanctum/cashier/socialite. |
| 9 | `cargo fmt` the crate (A-L1) | Low | Trivial (`cargo fmt`) | |
| 10 | `--guard` on the CLI create commands (A-L8); `model_id` beyond i64 (A-L7) | Low | Low–Medium | A-L7 is a bigger change (schema + API). |

---

## Open questions

1. **Cache (A-M1 / R-M1):** keep the in-process-only cache with its documented limitation, or build a shared cache store for 0.2.0? If shared: which store (the framework's cache — database, Redis, memory — or a generation stamp in the database)? And should entries have a TTL as a backstop?
2. **`has_all_*` on an empty list (A-M2):** keep upstream Spatie parity (vacuously `true`), or deny on empty like sanctum's `CheckAbilities` was fixed to? The existing test asserts `true`, so this also changes a test.
3. **Audit logging (A-M3):** which log facade (`log`, like passport/sanctum/cashier/socialite), and what is logged — grants, revokes, syncs, deletes, failed checks? (There are no secrets in this crate, only names and ids.)
4. **Middleware (A-M4):** is a `role` / `permission` middleware wanted in this crate, or should apps keep calling `can()` in handlers? It is a feature, not a hardening fix.
5. **Publishing (A-L6):** publish 0.2.0 on crates.io after the fix (which needs the standalone Cargo.toml fix first), or keep it unpublished for now? The README currently says "Not on crates.io yet" with the `/rupirate/` path — both need updating either way.
6. **Sync transaction handle (R-L1):** pass `tx` explicitly to `query!` in the two sync methods (the framework's documented pattern), or leave the implicit task-local joining as-is?
7. **Testbed verification:** should Step C exercise permission through the testbed? It currently only registers the provider — no routes or endpoints use it — so there is no end-to-end proof beyond the crate's own tests.

---

## Blocked / not run

- **No Tier 3 sandbox tests were run.** One live proof *was* run as a temporary test file (`tests/proof_tmp.rs`): a duplicate-name `sync_roles` fails with a unique violation and the state fully rolls back (pre-existing role kept, new role not added), proving the sync is transactional despite the unused `_tx` handle. The file was deleted afterwards and the working tree is clean.
- **No live multi-instance test was run** (the cross-process staleness in R-M1 rests on the code — the cache is a per-instance `RwLock<HashMap>` with no shared store — plus the crate's own stale-read test, not on two running processes).
- **Three items marked unverified:** whether the framework's task-local transaction joining holds the same way on a multi-connection Postgres/MySQL pool as it does on the single-connection SQLite test setup (the proof ran on SQLite; the framework code says queries join the open transaction in the current task, but the pool behaviour was not exercised); the exact upstream Spatie PHP behaviour for `hasAllRoles([])` and for revoking a non-existent role (claimed from memory of the Spatie API, not verified against Spatie source in this audit); and whether the framework's `Throttle` or middleware API would support a role/permission middleware without framework changes (not read in detail).
- **A fresh `cargo audit` DID run** (0.23.0, registry reachable for the advisory DB): 3 vulnerabilities workspace-wide, none in this crate's tree (see "Dependency audit"). The yank-check errors in its output are registry timeouts, not findings.
- Nothing else blocked the audit: all crate files, the framework's database layer (query macro, connection/transaction joining, binding), the testbed's permission wiring, and QA/FIX reports were read; the full test suite (25 tests) plus clippy were run green, and fmt was run and found dirty (see header).
