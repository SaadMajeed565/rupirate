# Tenancy 0.3.0 — Fully-Featured Build Report

Date: 2026-12-05. Crate: `rupirate-tenancy` 0.2.0 → **0.3.0**.
Upstream: stancl/tenancy. This build closes all 15 gaps from the
gap table in `TENANCY-AUDIT.md` (lines 208-230). It is a FEATURE
BUILD, not a hardening fix: the crate was already hardened and
published at 0.2.0, and the fix defaults approved by the user on
2026-12-05 were kept throughout.

## What was built, per gap

1. **Path identification** — `src/middleware.rs`. New `path`
   strategy: the first segment of `request.path()` is the tenant id
   (`/acme/dashboard` → `acme`). The app owns the `/{tenant}`
   prefix (routing runs before middleware, so the middleware cannot
   strip the segment); the crate owns identification. An empty first
   segment never identifies a tenant. 14 tests in
   `tests/features_identification.rs`.
2. **central_domains / exempt_domains** — `TENANCY_CENTRAL_DOMAINS`
   already existed from the fix. Added `TENANCY_EXEMPT_DOMAINS`
   (`src/config.rs`): exempt hosts skip ALL identification under
   every strategy, including header, with no tenant lookup at all.
   Central domains skip every strategy except header — a central host
   never yields a tenant from its URL path either; that is pinned by
   a new test (`central_host_never_identifies_from_path`), added
   during the coordinator's re-read when the doc comments and the
   code disagreed (the code was right; the comments were fixed).
3. **Multiple domains per tenant** — new `tenant_domains` table
   (migration `2026_12_05_000003_create_tenant_domains_table.rs`),
   `TenantDomain` model, `Tenancy::add_domain` /
   `remove_domain` / `domains_of` (`src/tenancy.rs`). `find_by_domain`
   checks the legacy `domain` column first, then the table. One
   domain never identifies two tenants (add refuses a domain that is
   any tenant's legacy or secondary domain). 7 tests in
   `tests/features_domains.rs`.
4. **Database name derived from the tenant** — `derived_database_name`
   (`{prefix}{id}{suffix}`, empty by default, opt-in),
   `derived_database_url` (template with `{tenant}`/`{id}`, else
   `sqlite://{directory}/{derived}.db?mode=rwc`), and
   `create_with_derived_database`. Free-form URLs with confinement
   stay; derivation is an additional option, not a replacement.
   `tenants:create --derive-database` makes `--database` optional;
   passing both, or neither, errors.
5. **Tenant creation creates the database and runs migrations** —
   `tenants:create --migrate` runs `migrate --database=tenant_<id>
   --force` in a subprocess after a successful create (shared
   `run_app_command` helper, also used by `tenants:migrate`);
   `--dry-run` prints the command instead. The migrate step stays in
   the CLI layer only — no migrate option on the service method, since
   it needs the app binary. SQLite files are created on first use
   (`mode=rwc`); Postgres/MySQL databases must already exist.
6. **tenants:rollback and tenants:seed** — `tenants:seed` built
   (`--tenant`, `--seeder`, `--force`, `--dry-run`; re-invokes the app
   binary with `db:seed [seeder] --database=tenant_<id> [--force]`).
   **`tenants:rollback` is BLOCKED, not built.** Verified against the
   framework source (laravel-rust-database 0.1.4): `Migrator` exposes
   only `migrate()`, `ran()`, `has_run()`, `load_schema()`; a
   `Migration` holds only a name and a single `Step` wrapping the
   `migrate` function — no `down` step; the only migration commands
   are `migrate`, `migrate:fresh`, `migrate:status`; the framework
   docs state "Migrations only run forward, so to undo a change, add
   a new migration." There is nothing for a rollback to run, and
   `migrate:fresh` (drop all tables) is not a rollback. Documented in
   the module docs at the top of `src/commands.rs` and in the
   Limitations sections of both doc files.
7. **Tenant lifecycle events** — `src/events.rs`:
   `TenantCreated` (end of `create_with_options`, after a successful
   insert), `TenantDeleted` (in the new `Tenancy::delete`, after the
   row is deleted and the runtime connection removed), `TenantMigrated`
   (in the `tenants:migrate` success branch and the `tenants:create
   --migrate` step, never on `--dry-run`). Follow the sanctum
   `TokenAuthenticated` pattern exactly
   (`#[derive(Clone, Debug, Event)]`, `laravel::event::dispatch`).
   A listener that fails does not fail the operation; the dispatch
   sites log the failure and continue. Listeners are registered in
   the application with the framework's `#[listener]` attribute
   (discovered automatically in the `app` crate) or with
   `ApplicationBuilder::with_events`; the crate provides the event
   types only. `Tenancy::delete` refuses when the tenant being
   deleted is the current tenant, and removes the runtime connection
   WITHOUT calling `forget`, so another tenant's context is not
   cleared. `DeleteTenant` now calls `tenancy.delete(&tenant)`.
8. **Tenant key-value storage** — `src/store.rs`: `TenantStore` on a
   lazily-created `tenant_data` table (`key TEXT PRIMARY KEY, value
   TEXT`) in the tenant's own database, so tenants can never read
   each other's values and deleting a tenant's database deletes its
   data. `get` / `put` / `forget` / `has`, plus `put_json` /
   `get_json` (the coordinator added `serde_json` as a dependency —
   it resolves offline from the local cargo cache — after worker C
   left the store strings-only). Errors when no tenant is current: a
   store with no tenant has no database to live in. Upsert uses
   `ON CONFLICT` (SQLite + PostgreSQL, not MySQL).
9. **Cache tagging per tenant** — `TenantCache::flush()` in
   `src/cache.rs`: a per-tenant key index (`__keys`, 30-day TTL)
   records every key `put` writes; `flush` forgets each indexed key,
   then the index. Best-effort under concurrent writes (documented):
   a key whose index entry was lost by a racing put stays behind; a
   flush that fails part-way returns the error and leaves the index
   in place, so a later flush can retry.
10. **Redis connection prefixing per tenant** — `src/redis.rs`:
    `Tenancy::redis_key` delegates to `TenantCache::new().key()`
    (`{prefix}:{tenant}:{key}`, both segments escaped; the escaped
    key unchanged for central requests). **No `TenantRedis` wrapper
    was built — blocked, not skipped:** `laravel::redis` sits behind
    the `redis` feature, which this crate does not enable, so a
    wrapper around `laravel::redis::Connection` cannot compile
    without a Cargo.toml change. The key function is the complete
    feature at this framework level; enabling the feature and adding
    a wrapper is a follow-up, not something to fake. No live Redis
    verification is possible on this VM (no Redis server).
11. **Session scoping per tenant** — `src/session.rs`:
    `TenantSession` wraps the framework `Session`, prefixing keys
    with `tenant:{id}:` while a tenant is current (both segments
    percent-escaped the same way the cache escapes them), keys
    unchanged for central requests. `get` / `put` / `forget` / `has`,
    plus `inner()` for flash/regeneration/invalidation.
12. **UUID id generator** — `src/ids.rs`: `Tenancy::generate_id()`
    returns a UUID v4 string. It always passes
    `validate_tenant_id` (lowercase hex + hyphens, 36 chars); slug
    validation still applies to every id, however produced.
13. **Tenant-aware routes** — `src/middleware.rs`: `tenant_group`
    (IdentifyTenant followed by RequireTenant) and the `RequireTenant`
    middleware (404 when no tenant is current). Per-route opt-in for
    fail-closed behaviour that works even when the global flag is
    off, so central routes sharing the same `IdentifyTenant`
    middleware keep working while tenant-only groups stay closed.
14. **Fail-closed identification** — `TENANCY_FAIL_CLOSED`
    (`src/config.rs`, default `false`). When on, a domain, subdomain,
    or path request that identifies no tenant aborts with a 404
    instead of running as central. Declared central and exempt hosts
    still run as central (explicitly declared central, not
    unidentified). The header strategy is unchanged by the flag (a
    header naming an unknown tenant is a 404 either way; a missing
    header still runs as central).
15. **Automatic tenancy bootstrapping** — the `IdentifyTenant`
    middleware starts it, and the data plane finishes it without the
    app calling `run_as` or scoped wrappers by hand: database (the
    middleware swaps the default connection), cache and storage
    (per-tenant prefixes on every store), queue
    (`Tenancy::dispatch` in `src/dispatch.rs` — sends a job to
    `tenant-{id}` while a tenant is current, the application's
    default queue otherwise; an explicit `.on_queue(...)` still
    wins), session (`TenantSession`), key-value store
    (`TenantStore`). A dispatched job still only carries the tenant
    id in its context — dispatch never switches a database; a job
    that needs the tenant's database must call
    `run_as_current` itself.

## What was already there (from the 0.2.0 fix)

- Central connection captured at provider boot; `create` inside
  `run_as` refuses (fail closed).
- Free-form database URLs with SQLite confinement; slug id
  validation.
- `TENANCY_CENTRAL_DOMAINS`; `TENANCY_BASE_DOMAIN`; subdomain
  strategy; header strategy (unauthenticated — documented).
- `TenantCache` / `TenantStorage` / `queue_name` scoping.
- `tenants:create` / `tenants:delete` / `tenants:migrate` commands.

## Fix defaults kept (user-approved, not overturned)

- Central fallback stays the DEFAULT for unidentified requests;
  fail-closed is opt-in only.
- Free-form database URLs with confinement stay; derivation is an
  additional option.
- Slug id validation stays; the UUID generator only produces ids
  that still pass it.
- `SeedTenants` is now registered in the provider
  (`app.commands().add::<crate::commands::SeedTenants>()`); the
  framework's command discovery finds only command functions, not
  structs.

## Tests

- Before (0.2.0, per `TENANCY-COMPLETION-REPORT.md`): 32 tests
  (3 lib + 15 integration + 14 red-team).
- After (0.3.0): **66 tests, 0 failed** — 3 lib, 13 package,
  15 red-team, 14 identification (13 from worker A + 1 added by the
  coordinator pinning central-domain-under-path behaviour), 7
  domains, 14 dataplane — plus **1 doctest passed, 10 ignored**.
  All 31 fix-era tests still pass unchanged.
- Testbed: **18 passed, 0 failed** (was 15). New: `GET /tenant-only`
  via `tenant_group` reusing the existing `tenant_whoami` handler,
  plus 3 tests in `tests/tenancy.rs` (named tenant 200 with
  `tenant: acme`, central request 404, unknown tenant 404). A
  path-identified route was deliberately NOT added to the testbed
  app: `TENANCY_IDENTIFICATION` is per-app (header in
  `src/testing.rs`), so a path-strategy group cannot coexist in the
  same app; path identification is proven in the crate's own tests
  with separate test apps per strategy.
- `cargo clippy -p rupirate-tenancy --all-targets`: **0 warnings**.
  `cargo fmt -p rupirate-tenancy --check`: **clean**.
  `cargo publish --dry-run`: **passes**.

## Docs

- `README.md` rewritten to the two-file spec: **99 lines**
  (80–150). `DOCUMENTATION.md`: **609 lines**, one section per
  feature, file references at the start of each section, running
  example (acme / acme.example.com) kept consistent, 44 TOC/inline
  `#slug` links all matching real heading slugs, 0 duplicate
  headings.
- Verified by grep: **0 em-dashes, 0 HTML anchors, 0 testbed
  mentions** in both crate doc files; no `0.2.0` remains in either
  doc; install snippets say **`0.3.0`** in both files (checked
  before publishing — the stale-version trap).
- `CHANGELOG.md`: 0.3.0 entry covering the 15-gap build.
- The coordinator re-read all new code line by line, and fixed three
  things the workers' reports flagged as unsure: (1) central domains
  under the path strategy — the code was right, the doc comments
  were wrong (fixed in `src/middleware.rs` and `src/config.rs`,
  plus the pinning test); (2) listener registration — verified in
  the framework source (`laravel-rust-events-0.1.4`): `#[listener]`
  on an async function, discovered automatically in the `app` crate,
  or `ApplicationBuilder::with_events` (fixed in `src/events.rs` and
  the DOCUMENTATION.md Lifecycle Events section; the
  `#[laravel::event::listener]` path is proven by the passing
  doctest); (3) `TenantMigrated` on `--dry-run` — the code
  dispatches only when not dry-run, which is correct (dry-run prints
  the command, runs no migrations), and the docs already said so.

## Remaining gaps (blocked, not faked)

- **`tenants:rollback`** — no framework rollback API; migrations
  have no `down` step. The only migration commands are `migrate`,
  `migrate:fresh`, `migrate:status`. Documented, not shipped under
  that name.
- **`TenantRedis` wrapper** — `laravel::redis` is behind the `redis`
  feature this crate does not enable. The key function
  (`Tenancy::redis_key`) is the complete deliverable at this
  framework level.
- Subprocess commands (`tenants:seed`, `tenants:create --migrate`)
  re-invoke the application binary and cannot be tested end-to-end
  from a test binary; tests prove command construction via
  `--dry-run` plus the underlying `db:seed` on a tenant connection
  in-process. Real subprocess behaviour needs an actual app binary.

## Honest caveats

- Never run in a real app. Tested, not battle-tested.
- The audit and this build's verification were Panda's own, not an
  independent audit.
- All database proofs are SQLite-only (Postgres is gone from this
  VM; MySQL never tested). The KV store's `ON CONFLICT` upsert works
  on SQLite and PostgreSQL, not MySQL.
- Redis was never tested live (no Redis server on this VM);
  `redis_key` is verified at the key-string level only.
- The upstream comparison is from the stancl docs and the audit's
  gap table, not a line-by-line read of the stancl source.
- Design defaults in this build were the builder's (fail-closed
  opt-in with central/exempt hosts still central; derived database
  opt-in; store errors with no tenant current; dispatch uses the
  tenant queue when a tenant is current), not individually approved
  by the user.
- One dependency was added: `serde_json = "1"` (for the KV store's
  `put_json` / `get_json`); it resolves offline from the local cargo
  cache.

## Publish + push

- crates.io: `rupirate-tenancy` **0.3.0 LIVE** — verified with
  `check.py`: `default_version` 0.3.0, `num_versions` 2,
  `max_version` 0.3.0, empty warnings. Published with the connector
  helper `publish.py rupirate-tenancy 0.3.0`.
- GitHub: **NOT pushed — approval timed out.** The single snapshot
  (23 files, superseding the pending 0.2.0 push retry) was submitted
  via `github push-files`, but the egress approval timed out
  (`approval_expired`, approval id
  `connector-attempt-b1f833248553f5e0fefbe57fa93718ab03788edfffd5fd69d4bf2fcc48f4896a`)
  and the action was not performed. Head verified after the failure:
  still `ea8b9424af62dfd8cb48475972b127989683bb95`; the sync record
  is untouched at 27 entries. The NUL-delimited manifest is ready
  at `/home/hatch/.tenancy-030-manifest` (23 paths); retry the exact
  same `push-files` command when the user approves it. Do not advance
  the sync record until a push is confirmed with a new SHA.
- Local commits: `0a10361` (rupirate repo, 23 files) and `f5013a0`
  (testbed repo: `GET /tenant-only` + 3 tests). The testbed commit
  was NOT included in the snapshot (the testbed has never been
  pushed; its push is a separate standing item).
