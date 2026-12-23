# rupirate-tenancy

- [Introduction](#introduction)
- [Installation](#installation)
  - [Migrations](#migrations)
- [Getting Started](#getting-started)
- [Creating Tenants](#creating-tenants)
  - [Tenant ids](#tenant-ids)
  - [Database URLs](#database-urls)
  - [Derived database names](#derived-database-names)
  - [Create-and-migrate](#create-and-migrate)
  - [UUID id generation](#uuid-id-generation)
- [Identifying Tenants](#identifying-tenants)
  - [Domain](#domain)
  - [Subdomain](#subdomain)
  - [Header](#header)
  - [Path](#path)
  - [Central domains](#central-domains)
  - [Exempt domains](#exempt-domains)
  - [Fail-closed identification](#fail-closed-identification)
- [Tenant-Aware Routes](#tenant-aware-routes)
- [Multiple Domains](#multiple-domains)
- [Running Code as a Tenant](#running-code-as-a-tenant)
  - [Queued jobs](#queued-jobs)
  - [Automatic queue dispatch](#automatic-queue-dispatch)
- [Central Lookups](#central-lookups)
- [Cache](#cache)
  - [Cache flush](#cache-flush)
- [Storage](#storage)
- [Tenant Key-Value Store](#tenant-key-value-store)
- [Session Scoping](#session-scoping)
- [Redis](#redis)
- [Queues](#queues)
- [Commands](#commands)
  - [tenants:seed](#tenantsseed)
  - [Rollback](#rollback)
- [Lifecycle Events](#lifecycle-events)
- [Audit Logging](#audit-logging)
- [Configuration](#configuration)
- [API Reference](#api-reference)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-tenancy` gives your app multi-tenancy. You create tenants in a central table, each tenant gets its own database, and requests, jobs, cache entries, and files scope to the tenant that is current.

The package has five core ideas:

- A **tenant** is one row in the central `tenants` table, with an id, a domain, and a database URL.
- A **runtime connection** is the per-tenant database connection, named `{prefix}{id}` (for example `tenant_acme`). The provider registers it at boot, or lazily on first use.
- The **current tenant** travels in the request context under the key `tenant`. The `Tenancy` service never holds it in a field, so it cannot leak across requests.
- The **central connection** is the name captured at provider boot, before any tenant override exists. Every central lookup uses that stored name, so central lookups keep working inside `run_as`.
- **Scoped cache, storage, and queue names** keep tenant data apart. Cache keys carry the tenant id, storage paths sit under a per-tenant directory, and queue names carry the tenant id.

Each concern has its own class, reached through an accessor on the `Tenancy` service: `tenancy.tenants()` (the registry), `tenancy.domains()` (secondary domains), `tenancy.databases()` (connections and URLs), `tenancy.context()` (the current tenant and `run_as`), `tenancy.queue()` (queue names and dispatch), `tenancy.redis()`, `tenancy.cache()`, `tenancy.storage()`, `tenancy.store()`, and `tenancy.session(session)`. Identification is the `IdentifyTenant` middleware. Before 0.6.0 these operations were methods on `Tenancy` itself; they remain as deprecated aliases that name their replacement.

This guide uses one example throughout: tenant `acme`, with domain `acme.example.com` and a SQLite database file at `storage/app/tenants/acme.db`. Swap in your own ids, domains, and database URLs. The flow stays the same.

Examples use the facade paths (`rupirate::tenancy::`). If you installed the crate directly, swap the prefix for `rupirate_tenancy::` and every example works unchanged.

## Installation

The provider lives in `src/provider.rs`.

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["tenancy"] }
```

```bash
# Or with cargo:
cargo add rupirate --features tenancy
```

Examples use the facade paths (`rupirate::tenancy::`). If you installed the crate directly, use `rupirate_tenancy::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-tenancy = "0.7.0"
```


Register the provider in your application:

```rust
use laravel::Application;
use rupirate::tenancy::TenancyServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(TenancyServiceProvider);
});
```

The provider registers the `Tenancy` singleton, the `tenants:*` commands, and the `tenants` and `tenant_domains` table migrations. At boot it pre-registers every tenant's database connection. That step is best effort: a central database that is not migrated yet only means tenants register lazily on first use.

### Migrations

The package ships 2 migration files:

| File | What it does |
|---|---|
| `2026_12_02_000000_create_tenants_table.rs` | Creates the `tenants` table, with `id` as the string primary key, `domain` unique, `database` as a string, and timestamps. |
| `2026_12_05_000003_create_tenant_domains_table.rs` | Creates the `tenant_domains` table, with an auto-incrementing `id`, `tenant_id` indexed, `domain` unique, and timestamps. |

Run the migrations once. They run on the central database:

```bash
laravel migrate
```

## Getting Started

The entry point lives in `src/tenancy.rs`; each concern has its own class (`src/tenants.rs`, `src/domains.rs`, `src/databases.rs`, `src/context.rs`, `src/dispatch.rs`, `src/redis.rs`, `src/cache.rs`, `src/storage.rs`, `src/store.rs`, `src/session.rs`), reached through an accessor on `Tenancy`. Resolve the service from the container, create the tenant through the registry, and attach the middleware to the routes that serve tenants:

```rust
use laravel::resolve;
use rupirate::tenancy::{IdentifyTenant, Tenancy};

let tenancy = resolve::<Tenancy>().await?;

let tenant = tenancy
    .tenants()
    .create(
        "acme",
        "acme.example.com",
        "sqlite://storage/app/tenants/acme.db?mode=rwc",
    )
    .await?;

route.middleware(IdentifyTenant).group(|route| {
    route.get("/dashboard", dashboard::show);
});
```

A request to `acme.example.com` now runs as tenant `acme`, and model queries inside the handler use acme's database. A request with no matching tenant runs on as a central request, so central routes keep working.

## Creating Tenants

The registry lives in `src/tenants.rs` (`Tenants`). `create` writes the tenant row to the central database:

```rust
let tenant = tenancy
    .tenants()
    .create("acme", "acme.example.com", "sqlite::memory:")
    .await?;
```

The row lands on the central connection even when the ambient default connection has been overridden. Creating a tenant while a tenant is current is refused with an error, so the row can never land in a tenant's database by mistake. The domain must be a plain host name: an empty domain, or one with a scheme, port, path, or wildcard, is rejected, and so is a domain that is already another tenant's secondary domain, because identification checks the legacy domain first and a collision would hijack that domain.

### Tenant ids

The validation lives in `src/tenancy.rs` (`validate_tenant_id`). An id must be a lowercase slug: `[a-z0-9][a-z0-9_-]*`, at most 64 characters. The first character must be a lowercase letter or digit.

```rust
use rupirate::tenancy::validate_tenant_id;

validate_tenant_id("acme-1_x").map_err(laravel::Error::msg)?;
```

The call returns an error for an empty id, `.`, `..`, `/`, `\`, `:`, whitespace, uppercase, or an id longer than 64 characters. The rule exists because the id is used as a database connection name, a cache-key segment, and a storage-path segment.

### Database URLs

The URL rules live in `src/tenants.rs` (`validate_tenant_database_url`). A SQLite file URL must resolve under the configured database directory (`TENANCY_DATABASE_DIRECTORY`, default `storage/app/tenants`), and it must never name another tenant's database file.

```rust
use rupirate::tenancy::CreateOptions;

let tenant = tenancy
    .tenants()
    .create_with_options(
        "acme",
        "acme.example.com",
        "sqlite://storage/app/tenants/acme.db?mode=rwc",
        CreateOptions::default(),
    )
    .await?;
```

Pass `allow_outside_directory: true` to permit a SQLite file outside the directory. The same-file check still applies: the file may never be another tenant's database. Bare names (no `://`, for example a configured template name) and `sqlite::memory:` pass through, as do non-SQLite URLs (Postgres, MySQL), because a URL is their only form.

### Derived database names

The derivation lives in `src/databases.rs` (`TenantDatabases::derived_name`, `TenantDatabases::derived_url`). The derived database name is `{prefix}{id}{suffix}`, from `TENANCY_DATABASE_NAME_PREFIX` and `TENANCY_DATABASE_NAME_SUFFIX`. Both are empty by default, so derivation is opt-in and the derived name is the id itself until you configure a prefix or suffix. Derived names stay off unless you turn them on.

```rust
// TENANCY_DATABASE_NAME_PREFIX=tenant_
// TENANCY_DATABASE_NAME_SUFFIX=_db
let name = tenancy.databases().derived_name("acme"); // "tenant_acme_db"
let url = tenancy.databases().derived_url("acme");
```

With no template configured, the derived URL is a SQLite file URL under the database directory: `sqlite://storage/app/tenants/tenant_acme_db.db?mode=rwc`. With a template configured, the template runs with `{tenant}` and `{id}` replaced by the derived name, not the bare id. `create_with_derived_database` creates the tenant on that derived URL, and it validates the derived name as a slug too: a prefix or suffix that produces an invalid name is an error instead of a stored tenant.

```rust
let tenant = tenancy
    .tenants()
    .create_with_derived_database("acme", "acme.example.com")
    .await?;
```

The derived file is under the database directory by construction, so confinement holds, and the same-file check in `create` still runs.

### Create-and-migrate

The flag lives in `src/commands.rs` (`tenants:create --migrate`). It runs the app's migrations on the new tenant's database right after the create, by re-invoking the app binary (`migrate --database=tenant_acme --force`). The migrate step lives in the CLI layer only: there is no migrate option on the `Tenants::create` service method, because it needs the app binary.

```bash
laravel tenants:create acme acme.example.com --derive-database --migrate
```

`--derive-database` and `--database` cannot be combined: pass one or the other. With `--dry-run`, the migrate command is printed instead of run, and no `TenantMigrated` event fires. For Postgres and MySQL the database must already exist, because the crate cannot create server-side databases. SQLite files are created on first use (`mode=rwc`); the `--migrate` step is what populates the new database.

### UUID id generation

The generator lives in `src/tenants.rs` (`Tenants::generate_id`). It returns a UUID v4 string for tenants whose id is not a human-readable slug. A UUID v4 is lowercase hex digits and hyphens only, 36 characters, so it always passes `validate_tenant_id`.

```rust
use rupirate::tenancy::Tenants;

let id = Tenants::generate_id();
let tenant = tenancy.tenants().create(&id, "acme.example.com", "sqlite::memory:").await?;
```

The slug validation applies to every id, however produced, and a generated id is no exception.

## Identifying Tenants

The middleware lives in `src/middleware.rs`. `IdentifyTenant` reads the strategy from `TENANCY_IDENTIFICATION` (default `domain`) and resolves the request's tenant before the handler runs:

```rust
use rupirate::tenancy::IdentifyTenant;

route.middleware(IdentifyTenant).group(|route| {
    route.get("/dashboard", dashboard::show);
});
```

Attach it after the session middleware when the app needs sessions. A request with no matching tenant runs on as a central request, except under the header strategy, which returns a 404 for an unknown tenant. See [Fail-closed identification](#fail-closed-identification) for the opt-in that 404s on a miss under every strategy.

### Domain

The domain strategy is the default. The request host must match a tenant's stored domain. The host is normalized before matching (lowercased, trailing dot stripped), so `ACME.EXAMPLE.COM` and `acme.example.com.` both match a stored `acme.example.com`:

```rust
let tenant = tenancy.domains().find_tenant("ACME.EXAMPLE.COM").await?;
```

A miss logs a warning and the request runs on as central. That fail-open behaviour is by design, so central routes keep working through the same middleware.

### Subdomain

The subdomain strategy reads the tenant id from the host's first label, but only when the host ends with the configured base domain (`TENANCY_BASE_DOMAIN`). With a base domain of `example.com`, the host `acme.example.com` identifies tenant `acme`:

```rust
// TENANCY_IDENTIFICATION=subdomain
// TENANCY_BASE_DOMAIN=example.com
let tenant = tenancy.tenants().find("acme").await?;
```

Without a base domain, subdomain identification never matches, so set the base domain before you enable this strategy. A host that does not end with the base domain runs as central, and a matching host with no tenant logs a warning and runs as central.

### Header

The header strategy reads the tenant id from the configured header (default `X-Tenant`). A request with no header runs as central, and a header naming an unknown tenant is a 404:

```rust
// TENANCY_IDENTIFICATION=header
// TENANCY_HEADER=X-Tenant
```

**Warning:** Header identification is unauthenticated. Anyone who can set the header can claim any tenant, so use it only behind an authenticating proxy that sets the header itself, never exposed directly to clients.

### Path

The path strategy lives in `src/middleware.rs`. The first segment of the request path is the tenant id (`/acme/dashboard` identifies `acme`). The app registers tenant routes with the tenant id as the first path segment, for example under a `/{tenant}`-prefixed group:

```rust
// TENANCY_IDENTIFICATION=path
route.middleware(IdentifyTenant).group(|route| {
    route.get("/", whoami);
    route.prefix("/{tenant}").group(|route| {
        route.get("/dashboard", dashboard::show);
    });
});
```

Routing runs before middleware, so the middleware cannot strip the segment: the app owns the prefix and the crate owns identification. An empty first segment (the path `/`) never identifies a tenant. A path naming an unknown tenant logs a warning and runs as central by default, and 404s when fail-closed is on.

### Central domains

The setting lives in `src/config.rs` (`central_domains`). `TENANCY_CENTRAL_DOMAINS` is a comma-separated list of hosts that never resolve to a tenant. A request whose normalized host is in the list runs as central, even when a tenant domain would otherwise match it:

```rust
// TENANCY_CENTRAL_DOMAINS=example.com,www.example.com
```

The list is skipped under the header strategy, since a header names its tenant explicitly. Use it for the hosts that serve central routes, such as the marketing site and tenant signup.

### Exempt domains

The setting lives in `src/config.rs` (`exempt_domains`). `TENANCY_EXEMPT_DOMAINS` is a comma-separated list of hosts exempt from tenant identification entirely. A request whose normalized host is in the list runs as central under every strategy, domain, subdomain, path, and header, with no tenant lookup at all:

```rust
// TENANCY_EXEMPT_DOMAINS=app.example.com
```

That is what makes exempt domains distinct from central domains: central domains are skipped under the header strategy, so a header on a central host still identifies its tenant, while an exempt host never yields a tenant from a header either. Use exempt domains for the central app's own hosts when the path strategy is on, so a central host never yields a tenant from its URL path.

### Fail-closed identification

The flag lives in `src/config.rs` (`fail_closed`). `TENANCY_FAIL_CLOSED` is `false` by default, and turning it on makes a domain, subdomain, or path request that identifies no tenant abort with a 404 instead of running as central. Fail-closed is opt-in: the default stays fail-open, so central routes served through the same middleware keep working.

```rust
// TENANCY_FAIL_CLOSED=true
```

Hosts listed in `TENANCY_CENTRAL_DOMAINS` or `TENANCY_EXEMPT_DOMAINS` still run as central with fail-closed on: they are explicitly declared central, not unidentified. The header strategy is unchanged by the flag: a header naming an unknown tenant is a 404 either way, and a missing header still runs as central. For a per-route opt-in that works even when the flag is off, add `RequireTenant` after `IdentifyTenant`, or use `tenant_group` (see [Tenant-Aware Routes](#tenant-aware-routes)).

## Tenant-Aware Routes

The helper lives in `src/middleware.rs` (`tenant_group`, `RequireTenant`). `tenant_group` attaches `IdentifyTenant` followed by `RequireTenant` in one call, so the group's routes serve only when a tenant is identified:

```rust
use rupirate::tenancy::tenant_group;

tenant_group(route, |route| {
    route.get("/dashboard", dashboard::show);
});
```

A request with no tenant identified aborts with a 404 instead of running as central. That is the per-route opt-in for fail-closed behaviour: it aborts an unidentified request even when the global `TENANCY_FAIL_CLOSED` flag is off, so central routes that share the same `IdentifyTenant` middleware keep working while tenant-only groups stay closed. `RequireTenant` reads the current tenant from the request context, so it only sees a tenant when `IdentifyTenant` ran first and identified one. Attach it after `IdentifyTenant` when you write the two middleware calls by hand:

```rust
use rupirate::tenancy::{IdentifyTenant, RequireTenant};

route
    .middleware(IdentifyTenant)
    .middleware(RequireTenant)
    .group(|route| {
        route.get("/dashboard", dashboard::show);
    });
```

Use a plain `IdentifyTenant` group for routes that also serve central traffic.

## Multiple Domains

The class lives in `src/domains.rs` (`TenantDomains`: `add`, `remove`, `list`, `find_tenant`), and the model lives in `src/models.rs` (`TenantDomain`). A tenant's legacy single `domain` on the `tenants` row keeps working; rows in the `tenant_domains` table are extra domains that also identify the tenant. `find_tenant` checks the legacy domain first, then the `tenant_domains` table.

```rust
tenancy.domains().add("acme", "acme.io").await?;
let domains = tenancy.domains().list("acme").await?; // ["acme.io"]
tenancy.domains().remove("acme.io").await?;
```

The domain is normalized (lowercased, trailing dot stripped) before storage, and it must be a plain host name: an empty domain, a wildcard, a scheme, port, or path, or a label that starts or ends with a hyphen is rejected, because identification matches the request host exactly and such a domain could never match. Adding a domain that is already a secondary domain, or already a tenant's legacy domain, is an error, so one domain never identifies two tenants. `list` returns the secondary domains in domain order, and the legacy domain is not included: it lives on the `tenants` row itself. `remove` never removes the legacy domain. Adding or removing a domain while a tenant is current is refused, like `create`: the central registry must never be written from a tenant context.

## Running Code as a Tenant

The switching methods live in `src/context.rs` (`TenantContext`). `run_as` initializes the tenant and swaps the default connection to the tenant's database for the future you pass it:

```rust
let tenant = tenancy.tenants().find("acme").await?.unwrap();

tenancy.context().run_as(&tenant, async {
    // Model queries here use acme's database.
}).await?;
```

`run_as` does not clear the tenant from the context when it returns, so a `create` later in the same task is refused until you call `forget`. `initialize` alone registers the connection and sets the context, but it does not switch the default connection, so use `run_as` (or the middleware) when queries must hit the tenant database.

```rust
tenancy.context().forget(&tenant).await?;
```

`forget` removes the tenant's runtime connection and, when that tenant is the current one, clears the context value. Forgetting a tenant that is not current never clears another tenant's context. The tenant's database file is untouched. Deleting a tenant (`tenancy.tenants().delete(&tenant)`) is central-registry writing like creating one: it is refused while any tenant is current, and it removes the tenant's secondary domains with the row instead of orphaning them.

**Note:** Raw `tokio::spawn` does not inherit the connection override, because the context is task-local. Spawned work must use `laravel::task::spawn`, which does inherit it.

### Queued jobs

The helper lives in `src/context.rs` (`TenantContext::run_as_current`). Dispatch propagates only the tenant id in the context, never a database connection, so jobs do not switch databases by themselves. A job that needs the tenant's database must call `run_as_current` itself:

```rust
let bodies = tenancy
    .context()
    .run_as_current(async {
        Note::query().get().await.unwrap()
    })
    .await?;
```

The call errors when no tenant is current, and it errors when the tenant no longer exists. A job for a deleted tenant never runs as central.

### Automatic queue dispatch

The class lives in `src/dispatch.rs` (`TenantQueue::dispatch`). It sends a job to the current tenant's queue, so jobs dispatched while a tenant is active land on the tenant's queue without the caller naming it:

```rust
let job_id = tenancy.queue().dispatch(job).await?; // Option<JobId>
```

While tenant `acme` is current, the job goes to `tenant-acme` (the configured queue prefix plus the tenant id). When no tenant is current, the job goes to the app's default queue. Dispatch uses the tenant queue when a tenant is current, and the framework default otherwise. An explicit `.on_queue(...)` on the dispatch still wins over this helper, so use that when a job belongs on a named queue rather than the tenant's. The return is `Option<JobId>` (Laravel Rust 0.5 semantics): `None` means a unique job was skipped because its lock is already held — that is not an error. A job dispatched this way still only carries the tenant id in its context: dispatch never switches a database, so a job that needs the tenant's database must call `run_as_current` itself.

## Central Lookups

The lookup methods live on `Tenants` (`src/tenants.rs`), `TenantDomains` (`src/domains.rs`), and `TenantContext` (`src/context.rs`). `find`, `find_tenant`, `all`, and `current` all query the central connection name captured at provider boot, so they work inside `run_as`, where the ambient default connection is the tenant's:

```rust
let tenant = tenancy.tenants().find("acme").await?;
let by_domain = tenancy.domains().find_tenant("acme.example.com").await?;
let all = tenancy.tenants().all().await?;
let current = tenancy.context().current().await?;
```

`current` reads the tenant id from the context and loads that record from central, or returns `None` when no tenant is current. `all` returns every tenant ordered by id.

## Cache

The cache wrapper lives in `src/cache.rs`. `Tenancy::cache` builds a `TenantCache` on the default store, using the configured cache prefix (`TENANCY_CACHE_PREFIX`, default `tenant`):

```rust
use laravel::time::ToSpan;

let cache = tenancy.cache();
cache.put("dashboard", &report, 10.minutes()).await?;
let report: Option<Report> = cache.get("dashboard").await?;
```

While tenant `acme` is current, the key `dashboard` is stored as `tenant:acme:dashboard`. Key and id segments are percent-escaped (`%` to `%25`, `:` to `%3A`) before they are joined, so a `:` in a key can never collide with a `:` in a tenant id. A central caller passing the literal key `tenant:acme:dashboard` reads the stored key `tenant%3Aacme%3Adashboard`, never the tenant's value.

### Cache flush

The method lives in `src/cache.rs` (`TenantCache::flush`). It removes every key the current tenant put through this cache:

```rust
cache.flush().await?;
```

It works from a per-tenant index: every `put` also records the escaped key in a `:`-joined list stored under `{prefix}:{tenant}:__keys` (with a 30-day TTL), and `forget` removes the key from the index. Other tenants' keys are untouched, and so are keys written outside this cache: `flush` only knows the keys `put` recorded. With no tenant current, `flush` clears the central keys instead. The index is best-effort under concurrent writes: two simultaneous puts can lose an index entry (the value is still written, only the index entry is lost, so `flush` may leave that key behind). The key `__keys` is reserved: putting a value under it overwrites the index. A flush that fails part-way returns the error and leaves the index in place, so a later flush can retry the keys it did not reach.

## Storage

The storage wrapper lives in `src/storage.rs`. `Tenancy::storage` builds a `TenantStorage` on the configured disk (`TENANCY_STORAGE_DISK`, default `local`) under the configured prefix (`TENANCY_STORAGE_PREFIX`, default `tenants`):

```rust
let storage = tenancy.storage();
storage.put("invoices/1.pdf", pdf_bytes).await?;
let bytes = storage.get("invoices/1.pdf").await?;
```

While tenant `acme` is current, the path `invoices/1.pdf` is stored as `tenants/acme/invoices/1.pdf`. `..` components in the path are dropped, and a `..` or `.` tenant id is sanitized to `_`, so a crafted path or id can never escape to another tenant's directory. Central requests (no tenant current) use the path unchanged.

## Tenant Key-Value Store

The store lives in `src/store.rs` (`TenantStore`). It is a string key-value store on a lazily created `tenant_data` table (`key TEXT PRIMARY KEY, value TEXT`) in the current tenant's database, created with `CREATE TABLE IF NOT EXISTS` on first use. Each tenant's table lives in its own database file, so tenants can never read each other's values, and deleting a tenant's database deletes its stored data with it.

```rust
let store = tenancy.store();
store.put("onboarding_step", "2").await?;
let step = store.get("onboarding_step").await?;
let done = store.has("onboarding_step").await?;
store.forget("onboarding_step").await?;
```

`put_json` and `get_json` serialize typed values with `serde_json` for callers that want more than strings:

```rust
store.put_json("settings", &settings).await?;
let settings: Option<Settings> = store.get_json("settings").await?;
```

Unlike cache and storage, which fall back to central when no tenant is current, the store errors when no tenant is current: a key-value store with no tenant has no database to live in. There is no central fallback for the store. The tenant's runtime connection must be registered before the store is used: `initialize` (or `run_as`, which calls it) registers it, and using the store for a tenant that was never initialized fails with the framework's unknown-connection error. The upsert speaks each driver's dialect: `ON CONFLICT` on SQLite and Postgres, and `ON DUPLICATE KEY UPDATE` on MySQL and MariaDB, where the table is created with a `VARCHAR(191)` key instead of `TEXT`, so store keys there are at most 191 characters.

## Session Scoping

The wrapper lives in `src/session.rs` (`TenantSession`). It wraps the framework's `Session`, prefixing keys with `tenant:{id}:` while a tenant is current, so two tenants sharing one session store never read each other's values. Central requests (no tenant current) use the escaped key alone, the same convention as `TenantCache`, so central code passing the literal key `tenant:acme:cart` is stored as `tenant%3Aacme%3Acart` and can never read tenant acme's `cart`.

```rust
use laravel::session::Session;

async fn store(session: Session) -> Redirect {
    let session = tenancy.session(session);
    session.put("cart", &items);
    Redirect::back()
}
```

While tenant `acme` is current, the key `cart` is stored as `tenant:acme:cart`. Key segments are percent-escaped (`%` to `%25`, `:` to `%3A`) before they are joined, the same escaping `TenantCache` uses. Keys are dot-notation paths, as the underlying `Session` defines them: `put("cart.items", ...)` stores a nested value, and the tenant prefix is the first segment (`tenant:acme:cart.items`). The session itself is unchanged: `TenantSession` only renames keys, so values are saved by `StartSession` exactly as usual. `inner` returns the wrapped framework session for anything the tenant scope does not cover (flash data, regeneration, invalidation).

## Redis

The class lives in `src/redis.rs` (`TenantRedis`). It prefixes raw Redis keys and pub/sub channels with the current tenant id, so direct Redis use outside the cache store stays tenant-scoped:

```rust
let key = tenancy.redis().key("jobs:1"); // "tenant:acme:jobs%3A1" while acme is current
let channel = tenancy.redis().channel("news"); // "tenant:acme:news"
```

The key is `{cache_prefix}:{tenant}:{key}` with the configured cache prefix (`TENANCY_CACHE_PREFIX`, default `tenant`) and both segments percent-escaped the same way `TenantCache` escapes them, so central code cannot craft a key into a tenant's values. When no tenant is current it returns the escaped key unchanged, the same convention as `TenantCache`. The cache store itself is already tenant-scoped through `TenantCache` on every store, including Redis, so use `TenantRedis` only for Redis calls that do not go through the cache (a lock, a counter, a pub/sub channel name).

With this crate's `redis` feature enabled, `TenantRedis` also runs commands, prefixing every key and channel for you:

```toml
# Direct install:
rupirate-tenancy = { version = "0.7.0", features = ["redis"] }
# Or through the facade:
rupirate = { version = "0.6.0", features = ["tenancy_redis"] }
```

```rust
use std::time::Duration;

let redis = tenancy.redis();
redis.set_ex("lock:import", "1", Duration::from_secs(30)).await?;
let views = redis.incr("views", 1).await?;
let value = redis.get("jobs:1").await?;
redis.publish("news", "import finished").await?;
```

The wrapped commands are `get`, `set`, `set_ex`, `set_nx`, `del`, `exists`, `expire`, `incr`, `decr`, and `publish`, each on a single key. Multi-key commands are deliberately not wrapped, because one call must never span two tenants' keys: for anything else, prefix with `tenancy.redis().key(key)` and call `laravel::redis` directly with the prefixed key. `on_connection("cache")` targets a named Redis connection instead of the default one.

The feature forwards the framework's own `redis` feature, because `laravel::redis` is compiled only under it. It is off by default, so apps that never touch Redis directly pay nothing. Enabling it also enables the framework's cache, HTTP, and queue Redis integrations in your app (Cargo feature unification).

**Note:** The command methods are verified against a live Redis server (set, incr, get, exists, set_nx, publish, del, plus tenant isolation), in addition to compilation and the key-string tests.

## Queues

The queue naming lives in `src/dispatch.rs` (`TenantQueue::name`). It prefixes the queue name with the configured queue prefix (`TENANCY_QUEUE_PREFIX`, default `tenant-`):

```rust
let queue = tenancy.queue().name(&tenant);
```

For tenant `acme`, the queue name is `tenant-acme`. Dispatch while a tenant is current and the job's context carries the tenant id, then name the queue with `tenancy.queue().name(&tenant)` unless the dispatch names a queue itself. The queue name alone does not switch the job's database; see [Queued jobs](#queued-jobs). For dispatch that names the tenant's queue for you, see [Automatic queue dispatch](#automatic-queue-dispatch).

## Commands

The commands live in `src/commands.rs`. They run from the app binary:

| Command | What it does |
|---|---|
| `tenants:list` | Lists every tenant. Database URLs are shown with any embedded password redacted. |
| `tenants:create <id> <domain> --database=<url>` | Creates a tenant on the central database. A SQLite file URL needs `?mode=rwc`, and `--allow-outside-directory` permits a file outside the configured database directory. The success message redacts the database URL. |
| `tenants:create <id> <domain> --derive-database [--migrate] [--dry-run]` | Creates a tenant on the derived database URL, and with `--migrate` runs the app's migrations on it. `--derive-database` and `--database` cannot be combined. |
| `tenants:delete <id>` | Deletes a tenant. It asks for confirmation unless `--force` is passed, and it leaves the tenant's database alone. |
| `tenants:migrate [--tenant=<id>] [--dry-run]` | Runs the app's migrations on every tenant database, or on one tenant. `--dry-run` prints the commands instead of running them. |
| `tenants:seed [--tenant=<id>] [--seeder=<name>] [--force] [--dry-run]` | Runs the app's seeders on every tenant database, or on one tenant. See [tenants:seed](#tenantsseed). |

```bash
laravel tenants:create acme acme.example.com --database=sqlite://storage/app/tenants/acme.db?mode=rwc
laravel tenants:create acme acme.example.com --derive-database --migrate
laravel tenants:list
laravel tenants:delete acme
laravel tenants:migrate --tenant=acme --dry-run
laravel tenants:seed --tenant=acme --force
```

`tenants:create` validates the database URL and the tenant id up front. A bare template name is rejected here, even though the service method accepts one, because storing one as a URL would fail at first use. `tenants:migrate` runs each tenant's migrations in a fresh process of the app binary (`migrate --database=tenant_acme --force`), because the framework runs migrations on one named connection at a time.

### tenants:seed

The command lives in `src/commands.rs` (`tenants:seed`). It runs the app's seeders on every tenant database, or on one tenant with `--tenant`:

```bash
laravel tenants:seed --tenant=acme --seeder=TenantSeeder --force
```

Each tenant's seeders run in a fresh process of the app binary (`db:seed [seeder] --database=tenant_acme [--force]`), because the framework runs seeders on one named connection at a time. The provider pre-registers every tenant's connection at boot, so the subprocess finds it. Without `--force`, the `db:seed` subprocess asks for confirmation, so non-interactive runs need `--force`. `--dry-run` prints the commands instead of running them. Seed failures are counted across tenants and reported at the end, instead of stopping at the first one.

### Rollback

There is no `tenants:rollback`. Laravel Rust migrations run forward only: a migration carries one `migrate` step and no down step, and the framework exposes no migration rollback API, so there is nothing for a rollback to run. `migrate:fresh` drops every table and migrates again; that is not a rollback, and it is not shipped under that name. To undo a change, add a new migration.

## Lifecycle Events

The events live in `src/events.rs` (`TenantCreated`, `TenantDeleted`, `TenantMigrated`). They follow the same shape as the framework's event structs: `#[derive(Clone, Debug, Event)]` structs dispatched with `laravel::event::dispatch(...)`. Each one carries the tenant it names, so a listener can provision per-tenant resources without re-reading the row.

| Event | When it fires |
|---|---|
| `TenantCreated` | At the end of `Tenants::create_with_options`, after a successful insert. Not fired when creation fails: validation, the in-tenant-context refusal, and database confinement all reject before the insert. |
| `TenantDeleted` | In `Tenants::delete`, after the row is deleted and the runtime connection is forgotten. The tenant in the event is the record as it was before deletion. The database file is untouched, so a listener that archives or removes the file must do so itself. |
| `TenantMigrated` | In the `tenants:migrate` command path, and in `tenants:create --migrate`, after a tenant's migrations run. Not fired on a `--dry-run`. A listener that needs the tenant's database must re-enter it with `run_as`. |

A listener takes the event struct. Register it in your application with the framework's `#[listener]` attribute (discovered automatically in the `app` crate), or with `ApplicationBuilder::with_events(|events, _| events.listen(...))`. The crate provides the event types only, no registration call of its own:

```rust
use laravel::event::Event;
use rupirate::tenancy::events::TenantCreated;

#[laravel::event::listener]
async fn on_tenant_created(event: Event<TenantCreated>) {
    // e.g. provision the tenant's welcome data, or notify ops.
    let _ = event.tenant.id;
}
```

An event with no listeners dispatches successfully, and a listener that fails does not fail the operation that fired the event: the dispatch sites log the failure and continue.

## Audit Logging

The logging lives in `src/tenants.rs`, `src/domains.rs`, `src/context.rs`, `src/commands.rs`, and `src/middleware.rs`. Tenant creation and deletion are logged at info level, and tenant initialization and forgetting at debug level, through the `log` facade:

```rust
// tenancy: tenant `acme` created (domain `acme.example.com`)
// tenancy: tenant `acme` deleted
```

The database URL is never logged unredacted. The middleware logs a warning on every domain, subdomain, or path miss, which is noisy for central routes by design, since every central request passes through the same middleware. Domain add and remove are logged at info level.

## Configuration

The config lives in `src/config.rs`. Every setting is read from the environment when the provider's config hook runs, and apps override it in `src/config/` like any other section.

| Env var | Default | Description |
|---|---|---|
| `TENANCY_IDENTIFICATION` | `domain` | How a request's tenant is identified: `domain`, `subdomain`, `header`, or `path`. |
| `TENANCY_HEADER` | `X-Tenant` | The header that holds the tenant id when identification is `header`. |
| `TENANCY_CONNECTION_PREFIX` | `tenant_` | Prefix for the runtime database connection each tenant gets. |
| `TENANCY_DATABASE_URL_TEMPLATE` | _(empty)_ | Template for building a tenant's database URL from a stored value with no `://`. `{tenant}` and `{id}` are replaced with the tenant id. Empty means the stored value is used as-is. |
| `TENANCY_CACHE_PREFIX` | `tenant` | Prefix applied to cache keys while a tenant is active. |
| `TENANCY_STORAGE_DISK` | `local` | The storage disk tenant files live on. |
| `TENANCY_STORAGE_PREFIX` | `tenants` | The directory on that disk tenant files live under. |
| `TENANCY_QUEUE_PREFIX` | `tenant-` | Prefix for per-tenant queue names. |
| `TENANCY_DATABASE_DIRECTORY` | `storage/app/tenants` | Directory SQLite tenant database files must live under. Relative paths resolve against the working directory. |
| `TENANCY_BASE_DOMAIN` | _(empty)_ | Base domain for the subdomain strategy. Empty means subdomain identification never matches. |
| `TENANCY_CENTRAL_DOMAINS` | _(empty)_ | Comma-separated hosts that never resolve to a tenant, except under the header strategy. |
| `TENANCY_EXEMPT_DOMAINS` | _(empty)_ | Comma-separated hosts exempt from tenant identification entirely, under every strategy. |
| `TENANCY_FAIL_CLOSED` | `false` | When `true`, an unidentified domain, subdomain, or path request aborts with a 404 instead of running as central. |
| `TENANCY_DATABASE_NAME_PREFIX` | _(empty)_ | Prefix for database names derived from a tenant id. |
| `TENANCY_DATABASE_NAME_SUFFIX` | _(empty)_ | Suffix for database names derived from a tenant id. |

## API Reference

`Tenancy` is the entry point (`src/tenancy.rs`). Each concern has its own class, reached through an accessor. The pre-0.6.0 methods on `Tenancy` itself remain as deprecated aliases that name their replacement.

| Accessor | Class | What it does |
|---|---|---|
| `tenancy.tenants()` | `Tenants` | The registry: `find`, `all`, `create`, `create_with_options`, `create_with_derived_database`, `delete`, `generate_id`. |
| `tenancy.domains()` | `TenantDomains` | Secondary domains: `find_tenant`, `add`, `remove`, `list`. |
| `tenancy.databases()` | `TenantDatabases` | Connections and URLs: `connection_name`, `url`, `derived_name`, `derived_url`, `register`, `register_all`, `unregister`. |
| `tenancy.context()` | `TenantContext` | The current tenant: `current_id`, `current`, `initialize`, `run_as`, `run_as_current`, `forget`. |
| `tenancy.queue()` | `TenantQueue` | Queue names and dispatch: `name`, `dispatch`. |
| `tenancy.cache()` | `TenantCache` | Tenant-scoped cache: `key`, `get`, `put`, `has`, `forget`, `flush`. |
| `tenancy.storage()` | `TenantStorage` | Tenant-scoped files: `path`, `put`, `get`, `exists`, `delete`, `delete_tenant_directory`. |
| `tenancy.store()` | `TenantStore` | Per-tenant key-value store: `get`, `put`, `forget`, `has`, `put_json`, `get_json`. |
| `tenancy.session(session)` | `TenantSession` | Tenant-scoped session keys: `key`, `get`, `put`, `forget`, `has`, `inner`. |
| `tenancy.redis()` | `TenantRedis` | Redis key and channel prefixing (`key`, `channel`); commands (`get`, `set`, `set_ex`, `set_nx`, `del`, `exists`, `expire`, `incr`, `decr`, `publish`) with the `redis` feature. |

| Type | What it does |
|---|---|
| `IdentifyTenant` | Middleware that identifies the request's tenant by the configured strategy. |
| `RequireTenant` / `tenant_group(route, group)` | Fail-closed routes: 404 when no tenant is identified. |
| `Tenant` / `TenantDomain` | The central registry models. |
| `CreateOptions` | Create flags, such as `allow_outside_directory`. |
| `validate_tenant_id(id)` | The tenant id slug rule, exposed for your own validation. |
| `TenantCreated` / `TenantDeleted` / `TenantMigrated` | Lifecycle events. |
| `TENANT_CONTEXT_KEY` | The request-context key the current tenant id travels under: `tenant`. |

## Limitations

- Domain, subdomain, and path misses fail open to central by design, unless `TENANCY_FAIL_CLOSED` is on or the route uses `RequireTenant`. Only the header strategy returns a 404 for an unknown tenant on its own.
- There is no `tenants:rollback`. The framework has no migration rollback API and migrations have no down step.
- `TenantRedis` command methods need the `redis` feature; key prefixing works without the feature. The commands are verified against a live Redis server.
- The key-value store's MySQL/MariaDB dialect (`ON DUPLICATE KEY UPDATE`, `VARCHAR(191)` key) is standard SQL but not proven against a live server; SQLite and Postgres are verified live.
- Cache flush is best-effort under concurrent writes: a racing put can lose its index entry, so `flush` may leave that key behind.
- `tenants:migrate`, `tenants:seed`, and `tenants:create --migrate` re-invoke the app binary instead of running migrations or seeders in-process, because the framework does not expose its migrator to packages. They need a real app binary.
- Database URL confinement applies to SQLite files only. Postgres and MySQL URLs pass through unconfined.
- The migrations are verified live on SQLite and Postgres, including per-tenant store isolation on Postgres. MySQL runs the same schema-builder calls, but the tables have not been created live against it.
- The service has no authorization of its own. Any code that can resolve `Tenancy` can create tenants, delete tenants, or call `run_as` for any tenant, so the app must restrict which handlers and commands call it.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-tenancy/LICENSE).
