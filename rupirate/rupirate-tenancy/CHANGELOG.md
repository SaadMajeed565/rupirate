# Changelog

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
