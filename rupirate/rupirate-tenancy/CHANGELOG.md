# Changelog

## 0.8.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- Default table-name inflection changed in Laravel Rust 0.6 (for example `Feedback` now uses `feedback`); models without an explicit table and `constrained()` calls must be checked before deploy.

## 0.7.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- **Breaking:** tenant job dispatch mirrors Laravel Rust 0.5 and returns `Option<JobId>` (`None` when a unique job is skipped), so call sites that used the bare `JobId` must handle the `None` case.

## 0.6.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.6.0 — 2026-12-15

- API split by concept (DX): `Tenancy` is now the entry point
  (configuration plus accessors) and each concern has its own class:
  `Tenants` (registry: `find`, `all`, `create`, `create_with_options`,
  `create_with_derived_database`, `delete`, `generate_id`),
  `TenantDomains` (`add`, `remove`, `list`, `find_tenant`),
  `TenantDatabases` (`connection_name`, `url`, `derived_name`,
  `derived_url`, `register`, `register_all`, `unregister`),
  `TenantContext` (`current_id`, `current`, `initialize`, `forget`,
  `run_as`, `run_as_current`), `TenantQueue` (`name`, `dispatch`),
  and `TenantRedis` (`key`, `channel`, commands). Reach them through
  `tenancy.tenants()`, `tenancy.domains()`, `tenancy.databases()`,
  `tenancy.context()`, `tenancy.queue()`, `tenancy.redis()`, plus the
  existing `tenancy.cache()` / `storage()` and new `tenancy.store()` /
  `tenancy.session(session)`. `Tenancy` and the concept classes are
  now `Clone` (shared state). Not breaking: every pre-0.6.0 method on
  `Tenancy` remains as a deprecated alias delegating to its concept
  class, with the replacement named in the deprecation warning.
- `TenantRedis` wrapper built: the framework gate was re-verified
  against laravel-rust 0.3.0 (`laravel::redis` compiles only under
  the `redis` feature), and this crate now forwards it as its own
  opt-in `redis` feature (facade: `tenancy-redis`), off by default.
  Commands: `get`, `set`, `set_ex`, `set_nx`, `del`, `exists`,
  `expire`, `incr`, `decr`, `publish`, each single-key and prefixed
  per tenant; `on_connection(name)` targets a named connection.
  `tenancy.redis().key(...)` honours the configured
  `TENANCY_CACHE_PREFIX` (the old static `redis_key` always used the
  default). Verified against a live Redis server on 2026-12-15
  (set/incr/get/exists/set_nx/publish/del, tenant isolation), in
  addition to compilation and key-string tests.
- Fixed `TenantStore` raw SQL placeholders to match the driver
  (`$1` on Postgres, `?` elsewhere); the store's put/get/upsert and
  per-tenant isolation are verified live on Postgres (2026-12-15).
  MySQL remains unproven live.
- Hostile-pass fixes: SQLite confinement now parses the URL the way
  the framework does, so `sqlite:/outside.db` and percent-encoded
  `../` paths are confined like the `sqlite://` spelling; deleting a
  tenant is refused while any tenant is current (tenant code could
  delete another tenant) and removes its secondary domains instead
  of orphaning them; creating a tenant whose domain is another
  tenant's secondary domain is refused (it hijacked identification),
  and unmatchable domains (empty, scheme, port, path, wildcard) are
  rejected at create and at `domains().add`; central session keys
  are escaped like tenant keys, so central code cannot craft a
  literal `tenant:{id}:{key}` into a tenant's session values, and
  cache/Redis prefixes are escaped as segments; `context().forget`
  of a non-current tenant no longer clears the current tenant;
  Redis `set_ex`/`expire` reject a zero TTL instead of deleting;
  SQLite confinement also resolves symlinks in the existing part of
  the path and treats `#` as part of the file name (as the framework
  parser does), so a link inside the database directory pointing
  outside it, or `dir/a.db#/../../other.db`, is confined like any
  other outside file; domain labels that can never be a host label
  (empty, over 63 characters, leading/trailing hyphen) are rejected;
  an unknown `TENANCY_IDENTIFICATION` value logs a warning instead of
  silently falling back to domain identification.
- `TenantStore` now speaks the MySQL/MariaDB dialect
  (`ON DUPLICATE KEY UPDATE` and a `VARCHAR(191)` key; store keys
  there are at most 191 characters) instead of emitting SQLite/
  Postgres SQL those servers reject. The dialect is standard SQL
  with unit tests on the generated statements, but it has not been
  proven against a live MySQL/MariaDB server.
- `tenants:rollback` re-verified still blocked on laravel-rust 0.3.0:
  migrations are forward-only (`Migration` holds one `Step`, no
  `down`; `Migrator` has no rollback), so no command is shipped under
  that name. Evidence refreshed in the docs with source locations.

## 0.5.1 — 2026-12-09

- Docs only: fixed the DOCUMENTATION.md and LICENSE links to absolute GitHub URLs so they work from crates.io. No code changes.

## 0.5.0 — 2026-12-09

- Laravel Rust 0.3: sqlx removed, unified database API; `AnyTransaction` renamed to `Transaction`.

## 0.4.3 — 2026-12-08

- Docs only: all code examples now use the facade paths (`rupirate::tenancy::`); the import-path note now says direct installs use `rupirate_tenancy::`.

## 0.4.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, with the direct install as the alternative.

## 0.4.1 — 2026-12-08

- Docs only: README now shows the facade install instructions.

## 0.4.0 — 2026-12-07

- Laravel Rust 0.2 support: the framework dependency moves from 0.1 to
  0.2, and the migrations move to the module-level `migrations!`
  declaration. No feature changes. Breaking because the framework
  dependency crossed a minor.

## 0.3.0 — 2026-12-05

- Fully-featured build: all 15 upstream stancl gaps closed.
- Identification: new `path` strategy (first path segment is the tenant
  id), `TENANCY_EXEMPT_DOMAINS` (hosts exempt from all identification,
  under every strategy), and `TENANCY_FAIL_CLOSED` (opt-in 404 on an
  unidentified domain, subdomain, or path request; declared central and
  exempt hosts still run as central). New `RequireTenant` middleware
  and `tenant_group` helper for tenant-only route groups.
- Domains: `tenant_domains` table with `add_domain`, `remove_domain`,
  and `domains_of`; `find_by_domain` checks the legacy domain first,
  then secondary domains. One domain never identifies two tenants.
- Databases: derived database names (`TENANCY_DATABASE_NAME_PREFIX` /
  `TENANCY_DATABASE_NAME_SUFFIX`, empty by default) with
  `derived_database_name`, `derived_database_url`, and
  `create_with_derived_database`; `tenants:create --derive-database
  [--migrate] [--dry-run]` and new `tenants:seed` command
  (`--tenant`, `--seeder`, `--force`, `--dry-run`).
- Data plane: `TenantStore` key-value store on the tenant's own
  database (`tenant_data` table, `ON CONFLICT` upsert, errors with no
  tenant current), `TenantSession` per-tenant session keys,
  `TenantCache::flush` via a per-tenant key index (best-effort under
  concurrent writes), `Tenancy::redis_key` prefixing (key function
  only, no Redis wrapper), `Tenancy::generate_id` (UUID v4), and
  `Tenancy::dispatch` (tenant queue when a tenant is current, the
  framework default otherwise).
- Events: `TenantCreated`, `TenantDeleted`, and `TenantMigrated`
  (fired by create, delete, and the migrate paths; a failing listener
  never fails the operation). `tenants:rollback` stays blocked: the
  framework has no migration rollback API and migrations have no down
  step.
- Docs rewritten to the two-file spec (README short, DOCUMENTATION.md
  full guide) covering every new feature.

## 0.2.0 — 2026-12-05

- Security hardening: all 31 findings from the tenancy audit are fixed.
- Central lookups (`find`, `find_by_domain`, `all`, `current`) and
  `create` now use the central connection name captured at provider
  boot, so they query central even inside `run_as`; creating a tenant
  while a tenant is current is refused.
- Tenant ids are validated as lowercase slugs (`validate_tenant_id`);
  domains are normalized at creation and lookup; SQLite database URLs
  are confined to `TENANCY_DATABASE_DIRECTORY` (default
  `storage/app/tenants`) and may never name another tenant's file
  (`create_with_options` / `--allow-outside-directory` allow an
  outside-directory file explicitly).
- Cache keys escape `:` and `%`, the configured `TENANCY_CACHE_PREFIX`
  is honoured, and central callers can no longer craft a key into a
  tenant's values. Storage paths sanitize pre-validation `..` / `.`
  tenant ids.
- Subdomain identification requires `TENANCY_BASE_DOMAIN`; a new
  `TENANCY_CENTRAL_DOMAINS` setting lists hosts that never resolve to a
  tenant; domain/subdomain misses are logged as warnings. Header
  identification is documented as unauthenticated.
- New `Tenancy::run_as_current` helper re-enters the tenant for queued
  jobs (erroring loudly when the tenant no longer exists, never running
  as central); `tenants:create` redacts the database URL and gains
  `--allow-outside-directory`; tenant create/delete/switch are audit
  logged via the `log` facade.
- Standalone publishing: explicit version, edition, license, and
  include list; `database-sqlite` is a real dependency.

## 0.1.0 — 2026-12-02

- Initial release.
- `Tenancy` service: tenant records on the central `tenants` table,
  per-tenant runtime database connections (`tenant_<id>`), `run_as` for
  connection switching, `database_url` template support.
- `IdentifyTenant` middleware: `domain`, `subdomain`, and `header`
  identification; unmatched requests run on as central.
- `TenantCache` and `TenantStorage`: per-tenant cache-key and storage-path
  prefixes; per-tenant queue names via `Tenancy::queue_name`.
- Commands: `tenants:list`, `tenants:create`, `tenants:delete`,
  `tenants:migrate` (per-tenant, via re-invoking the app binary).
- `tenants` table migration, registered by the provider.
