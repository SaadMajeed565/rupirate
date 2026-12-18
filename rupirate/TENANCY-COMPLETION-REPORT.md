# Tenancy hardening — completion report (Step D)

Package #6 of the hardening program. Status: **DONE** — production-ready
by the program's definition (audit + fixes + red-team re-attack + docs +
testbed proof), pending the user's go for package #7 (query-builder).

## What was wrong

Panda read the whole crate and wrote `TENANCY-AUDIT.md`: **31 findings
— 0 Critical, 6 High, 15 Medium, 10 Low**. The three Highs, all proven
live by the red-team pass:

- **Central lookups lied.** `find`, `find_by_domain`, `all`, and
  `current` resolved "central" through
  `db::manager().default_connection_name()`, which inside `run_as`
  returns the *tenant* connection. Inside `run_as` they errored ("no
  such table: tenants") or, when the tenant DB had a `tenants` table,
  returned a tenant-controlled row as the current tenant. The README
  claim "Central lookups always query the default connection
  explicitly, so they work even inside `run_as`" was false.
- **Creating a tenant wrote to the wrong database.**
  `Tenancy::create` validated nothing and used a bare `create!`, so
  creating a tenant inside `run_as` silently inserted the row into the
  tenant's database. Id `..`, empty id, id `a/b`, database `"not-a-url"`
  were all stored without complaint.
- **A tenant could read another tenant's file.** The tenant's
  `database` URL was used verbatim with no ownership check. Proven
  live: an evil tenant pointed at acme's SQLite file read "acme
  secret" from it.

Around those: storage paths escaped through a `..` tenant id, cache
keys collided on `:`, the configured cache prefix was dead, subdomain
identification accepted any host, domain matching failed open to
central on case/trailing-dot mismatches, `tenants:create` printed the
database password to stderr, and queue scoping was a name with no
worker-side switch. The baseline was red: the crate's own tests
contradicted each other on `..` semantics, so one integration test
already failed before any fix.

## What was fixed (Step B)

All 31, in 3 commits (local HEAD `be3cecb` at report time):

| Commit | What |
|---|---|
| `7f26159` | All 17 proposed fixes + inverted red-team tests + new tests for every fix |
| `0284e3c` | Docs rewritten to the two-file spec (README + DOCUMENTATION.md) |
| `be3cecb` | `tenants:create --database` help text corrected (bare template names are rejected by the CLI) |

Headline defences, all tested:

- **Central lookups use the connection captured at provider boot.**
  `Tenancy::new` captures `db::manager().default_connection_name()`
  into a stored field; `find` / `find_by_domain` / `all` / `current`
  use it, never a per-call lookup. The provider `boot` re-asserts it
  via `set_central_connection_name()`. Central lookups now work inside
  `run_as` and return central rows.
- **Creating a tenant refuses inside a tenant context.** `create`
  (and `create_with_options`) error when a tenant is current — fail
  closed, because writing the central registry from a tenant context
  is almost certainly a bug. The insert itself runs under the stored
  central connection via `db::using_connection`, so it lands on
  central even when the ambient default connection is overridden.
- **Tenant ids are lowercase slugs.** Public `validate_tenant_id()`
  enforces `[a-z0-9][a-z0-9_-]*`, max 64 chars; empty, `..`, `.`,
  `/`, `\`, `:`, whitespace, and uppercase are rejected. Called by
  `create` and by the `tenants:create` CLI. Domains are normalized
  (lowercase, trailing dots stripped) at create and at lookup.
- **SQLite database URLs are confined.** A SQLite file URL must
  resolve under `TENANCY_DATABASE_DIRECTORY` (default
  `storage/app/tenants`) and must never name another tenant's
  database file (checked against the central registry). `:memory:`
  and bare template names pass through; non-SQLite URLs pass through.
  `create_with_options` / `tenants:create
  --allow-outside-directory` lifts directory confinement only — the
  same-file check is never bypassed.
- **Cache keys are escaped and the prefix is honoured.** `%` becomes
  `%25` and `:` becomes `%3A` in the id and key segments, so a `:` in
  a key can never collide with a `:` in an id. Central callers pass
  the escaped key with no prefix, so the literal key
  `tenant:acme:dashboard` reads `tenant%3Aacme%3Adashboard`, never
  the tenant's value. `Tenancy::cache()` uses the configured
  `TENANCY_CACHE_PREFIX` (`TenantCache::with_prefix`); `new()` keeps
  the `tenant` default.
- **Storage `..` semantics are DROP.** `..` components in a path are
  dropped (what the code and the doc comment already said); the
  integration test that expected CLAMPED-RESOLVE was fixed. A shared
  `sanitize_tenant_id` helper maps `..` / `.` ids to `_` in
  `scoped_path` and `delete_tenant_directory`, so pre-validation ids
  cannot escape either.
- **Identification is pinned down.** Subdomain requires
  `TENANCY_BASE_DOMAIN` (host must be exactly one label + base
  domain; empty means subdomain never matches). `TENANCY_CENTRAL_DOMAINS`
  (comma-separated) skips lookup for known central hosts. Domain
  matching is case-insensitive with the trailing dot stripped.
  Domain/subdomain misses log a warning and run as central (fail-open
  kept by the approved default, because central routes share the
  middleware). The middleware rustdoc now says header identification
  is unauthenticated and must sit behind an authenticating proxy.
- **Queue re-entry helper.** `Tenancy::run_as_current()` reads the
  propagated context id, re-resolves the tenant on central, and runs
  via `run_as`. It errors when no tenant is current and when the
  tenant no longer exists — a job for a deleted tenant never runs as
  central. Documented on the helper and on `run_as` that jobs do not
  switch databases by themselves.
- **Audit logging.** `log::info!` on create/delete (id + domain
  only, never the database URL), `log::debug!` on initialize/forget,
  via the `log` facade (new `log = "0.4"` dependency, same as
  sanctum/permission).
- **CLI hygiene.** `tenants:create` redacts the database URL in its
  success message with the existing `redact_database_url`.
  `exe_path()` returns a `Result` instead of panicking.
  `register_connection` holds one write lock across check-and-add
  (TOCTOU fixed). `run_as`'s docs point at `laravel::task::spawn`
  for the raw-spawn context loss.

## Tests (Step C)

Before: 3 lib pass; 6 integration pass + 1 FAILED
(`storage_paths_are_scoped_per_tenant`); 13 red-team pass asserting
the vulnerable behaviour.

After: **3 lib + 15 integration + 14 red-team pass, 0 failures**
(verified by the coordinator, stable across repeated runs). The 14
red-team tests are the 13 inverted in place (none deleted) plus one
new test, `central_domains_skip_tenant_lookup`. R-L2 (raw
`tokio::spawn` losing context) is kept as a documentation test per
the brief — it is framework behaviour, not a crate bug: the raw
spawn still fails and `laravel::task::spawn` still works.

New package tests (8): central lookups inside `run_as`,
create-refused-inside-`run_as`, create-targets-central-under-connection-override,
id validation (12 rejected shapes), URL confinement (outside rejected,
same-file rejected with and without the flag, flag allows outside,
bare/memory/Postgres pass through), domain normalization, cache
escaping + prefix wiring, `run_as_current` (works / no-tenant error /
deleted-tenant error).

Verification runs (coordinator, after the fix):

- `cargo test -p rupirate-tenancy`: 3 + 15 + 14 passed, 0 failed
- `cargo clippy -p rupirate-tenancy --all-targets`: 0 warnings
- `cargo fmt -p rupirate-tenancy --check`: clean
- `cargo publish --dry-run -p rupirate-tenancy`: passes, 19 files
  packaged (DOCUMENTATION.md included)
- Testbed full suite with services up: **15 passed, 0 failed**,
  including the 3 new tenancy end-to-end tests (commit `c3dfd7f` in
  the testbed repo: `GET /tenant-whoami` under `IdentifyTenant`, plus
  `tests/tenancy.rs` proving header identification, central fallback,
  and unknown-tenant 404)

## Docs

Rewritten to the two-file spec: README.md 94 lines, DOCUMENTATION.md
354 lines (new file), 23 TOC links all matching heading slugs, 0
em-dashes, 0 HTML anchors, 0 testbed mentions, install snippets say
0.2.0 in both files. Tenant `acme` / `acme.example.com` is the running
example throughout. File references at the start of each section.

## Approved defaults used (user, 2026-12-05)

1. Central connection captured at provider boot and stored; `create`
   inside `run_as` refuses (fail closed).
2. Free-form database URLs kept, with SQLite confinement to the
   tenant-data directory and an explicit flag for outside-directory
   files; validated in `Tenancy::create`, not only in the CLI.
3. Tenant id charset: lowercase slug `[a-z0-9][a-z0-9_-]*`, max 64.
4. `..` storage semantics: DROP.
5. Fail-open kept for now (central routes share the middleware),
   with normalization + miss warning + `TENANCY_CENTRAL_DOMAINS`.
6. `TENANCY_BASE_DOMAIN`; a host not ending with it runs as central.
7. Queue re-entry helper provided; a missing tenant errors loudly,
   never runs as central.
8. Publish 0.2.0 on crates.io + GitHub snapshot push.
9. Minimal testbed end-to-end proof (one tenant route + header
   identification).

## Public API changes (0.1.0 was never published; all in CHANGELOG)

New: `Tenancy::central_connection_name()`,
`Tenancy::set_central_connection_name()`,
`Tenancy::create_with_options()`, `Tenancy::run_as_current()`,
`CreateOptions { allow_outside_directory }`,
`validate_tenant_id()` (exported at crate root),
`TenantCache::with_prefix()`, `TenantCache::prefix()`; config keys
`database_directory` (`TENANCY_DATABASE_DIRECTORY`, default
`storage/app/tenants`), `base_domain` (`TENANCY_BASE_DOMAIN`,
default empty), `central_domains` (`TENANCY_CENTRAL_DOMAINS`,
comma-separated, default empty). CLI: `tenants:create
--allow-outside-directory`.

Unchanged signatures: `Tenancy::new(config)`, `TenantCache::new()`,
`Tenancy::create()`.

Behaviour breaks: `create` validates and refuses in tenant context;
subdomain identification now requires `TENANCY_BASE_DOMAIN`; central
cache keys are escaped; storage DROP semantics are now the tested
ones.

## Design decisions (fixer's, differing from the brief, with reasons)

- `normalize_domain` strips **all** trailing dots, not exactly one —
  strictly more robust, identical for the single-dot case.
- The same-file check is **never bypassed** by
  `allow_outside_directory` — the flag only lifts directory
  confinement; letting it also lift the cross-tenant-file check would
  reopen R-H3 by flag.
- `create`'s refusal is keyed on **tenant context** (`current_id`),
  not on the ambient default connection — a create under a raw
  `using_connection` override with no tenant context still lands on
  central. Consequence, observed live: `run_as` never clears the
  context value, so after `run_as` returns the tenant is still
  "current" in that task and a later `create` in the same task is
  refused until `forget()` is called. `run_as`'s context behaviour
  was not changed (out of scope; a scoped restore would need care
  around nesting) — flagged here as a possible follow-up.
- The central-domains skip applies to domain/subdomain strategies
  only, not header (an explicit per-request tenant choice).
- `exe_name()` resolves `current_exe` directly instead of calling
  `exe_path()`, so it can fall back to `"app"`.

## Honest caveats

- Never run in a real app. Tested, not battle-tested.
- The audit was Panda's own, not independent.
- The design defaults were the user's approved defaults (listed
  above); the implementation choices in the previous section were the
  fixer's, not the user's.
- All database proofs are SQLite-only. Postgres is gone from this VM;
  MySQL status unknown; Redis never tested live.
- `delete_tenant_directory("..")` was proven by code-read only, never
  run destructively.
- The upstream stancl/tenancy comparison came from its docs/README,
  not a line-by-line source read.
- The middleware logs a warning on *every* domain/subdomain miss,
  which is noisy for central routes by design (approved default 5).
- The `tenants:create` CLI rejects bare template names while the
  service method accepts them; the CLI help text was corrected to say
  so (commit `be3cecb`).

## Upstream gaps left as future work (list only, not built)

Path identification, multiple domains per tenant,
`tenants:rollback` / `tenants:seed`, lifecycle events, tenant-aware
routes, Redis prefixing, session scoping, tenant key-value storage,
cache tagging (no single call flushes one tenant's keys), UUID id
generator, tenant creation creating the database and running
migrations. All listed under Limitations in DOCUMENTATION.md.

## Publish status

- crates.io: `rupirate-tenancy` 0.2.0 (first published version) —
  see the coordinator's report for verification.
- GitHub: snapshot push of the tenancy files — see the coordinator's
  report for the head SHA.

## 0.6.0 finisher pass (2026-12-15)

Concept split finished and verified: `Tenancy` is the entry point
(configuration plus accessors); `Tenants`, `TenantDomains`,
`TenantDatabases`, `TenantContext`, `TenantQueue`, `TenantRedis`,
`TenantCache`, `TenantStorage`, `TenantStore`, and `TenantSession`
each own one concern, reached through `tenancy.tenants()` /
`domains()` / `databases()` / `context()` / `queue()` / `redis()` /
`cache()` / `storage()` / `store()` / `session(session)`. Every
pre-0.6.0 method on `Tenancy` remains as a deprecated alias naming
its replacement, so the split is not breaking. `Tenancy` and the
concept classes are `Clone` over shared state.

`TenantRedis` commands are built behind this crate's opt-in `redis`
feature (facade: `tenancy-redis`), forwarding the framework's own
`redis` feature; verified live against Redis and Postgres on
2026-12-15 (see the live-proofs record), including the
`TenantStore` Postgres placeholder fix. `tenants:rollback` remains
blocked, re-verified against installed laravel-rust 0.3.0 source:
migrations are forward-only, `Migration` holds one `Step`, no
`down`, `Migrator` has no rollback.

Finisher hostile fixes on top of the partial tree: SQLite
confinement resolves symlinks and treats `#` as part of the file
name (framework parser parity); unmatchable domain labels rejected;
unknown `TENANCY_IDENTIFICATION` warns; `TenantStore` speaks the
MySQL/MariaDB dialect (standard SQL, unit-tested, not live-proven);
doubled `rupirate/rupirate-tenancy` segment removed from doc links.

Nothing published or pushed; no commit. MySQL/MariaDB remain
unproven live; the audit is Panda's own, not independent, and the
crate has not run in a real application.
