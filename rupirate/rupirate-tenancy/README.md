# rupirate-tenancy

[![crates.io](https://img.shields.io/crates/v/rupirate-tenancy.svg)](https://crates.io/crates/rupirate-tenancy)
[![downloads](https://img.shields.io/crates/d/rupirate-tenancy.svg)](https://crates.io/crates/rupirate-tenancy)
[![license](https://img.shields.io/crates/l/rupirate-tenancy.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-tenancy/LICENSE)
[![docs.rs](https://docs.rs/rupirate-tenancy/badge.svg)](https://docs.rs/rupirate-tenancy)

Multi-tenancy for Laravel Rust: tenant identification, per-tenant database connections, and cache, storage, session, Redis, and queue scoping. Tenants live in the central `tenants` table, each with its own runtime database connection, and the `IdentifyTenant` middleware routes each request to its tenant, so one application serves every customer on its own database.

## Features

- Tenant identification by domain, subdomain, header, or path, with tenant-aware routes and fail-closed identification for tenant-only pages.
- Per-tenant database connections, switched by `run_as` or by middleware.
- Central lookups that keep working inside `run_as`.
- Multiple domains per tenant, derived database names, and create-and-migrate.
- Cache, storage, session, Redis, and key-value data scoped per tenant, with per-tenant cache flush. Redis commands need the opt-in `redis` feature (facade: `tenancy_redis`).
- One class per concept (`Tenants`, `TenantDomains`, `TenantDatabases`, `TenantContext`, `TenantQueue`, `TenantRedis`, ...), reached through accessors on `Tenancy`.
- Automatic tenant queue dispatch, with a helper that re-enters the tenant inside jobs.
- Lifecycle events and commands to list, create, delete, migrate, and seed tenants.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["tenancy"] }
```

```bash
# Or with cargo:
cargo add rupirate --features tenancy
```

Examples use the facade paths (`rupirate::tenancy::`). If you installed the crate directly, use `rupirate_tenancy::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-tenancy = "0.6.1"
```


Register the provider:

```rust
use laravel::Application;
use rupirate::tenancy::TenancyServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(TenancyServiceProvider);
});
```

Then run the migrations once. The provider registers the `tenants` and `tenant_domains` table migrations, so they run on the central database:

```bash
laravel migrate
```

## Quick Start

Create a tenant, run code against its database, then forget it:

```rust
use laravel::resolve;
use rupirate::tenancy::Tenancy;

async fn provision_acme() -> laravel::Result<()> {
    let tenancy = resolve::<Tenancy>().await?;

    let tenant = tenancy
        .tenants()
        .create(
            "acme",
            "acme.example.com",
            "sqlite://storage/app/tenants/acme.db?mode=rwc",
        )
        .await?;

    tenancy
        .context()
        .run_as(&tenant, async {
            // Model queries here use acme's database.
        })
        .await?;

    tenancy.context().forget(&tenant).await?;
    Ok(())
}
```

**Note:** `run_as` leaves the tenant current when it returns, so call `forget` before you create another tenant in the same task.

## Configuration

| Environment variable | Default |
|---|---|
| `TENANCY_IDENTIFICATION` | `domain` |
| `TENANCY_HEADER` | `X-Tenant` |
| `TENANCY_CONNECTION_PREFIX` | `tenant_` |
| `TENANCY_DATABASE_URL_TEMPLATE` | _(empty)_ |
| `TENANCY_CACHE_PREFIX` | `tenant` |
| `TENANCY_STORAGE_DISK` | `local` |
| `TENANCY_STORAGE_PREFIX` | `tenants` |
| `TENANCY_QUEUE_PREFIX` | `tenant-` |
| `TENANCY_DATABASE_DIRECTORY` | `storage/app/tenants` |
| `TENANCY_BASE_DOMAIN` | _(empty)_ |
| `TENANCY_CENTRAL_DOMAINS` | _(empty)_ |
| `TENANCY_EXEMPT_DOMAINS` | _(empty)_ |
| `TENANCY_FAIL_CLOSED` | `false` |
| `TENANCY_DATABASE_NAME_PREFIX` | _(empty)_ |
| `TENANCY_DATABASE_NAME_SUFFIX` | _(empty)_ |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-tenancy/DOCUMENTATION.md) for the full guide: creating tenants, identification strategies, tenant-aware routes, running code as a tenant, scoped cache, storage, session, Redis, and queues, commands, and events.

## Limitations

- There is no `tenants:rollback`. Laravel Rust migrations run forward only and carry no down step, so there is nothing for a rollback to run. Undo a change with a new migration.
- `TenantRedis` commands need the `redis` feature; key prefixing works without it. The commands are verified against a live Redis server.
- The key-value store speaks each driver's dialect (`ON CONFLICT` on SQLite and Postgres, `ON DUPLICATE KEY UPDATE` with a `VARCHAR(191)` key on MySQL and MariaDB, so store keys there are at most 191 characters). The MySQL and MariaDB dialect is not proven live, and cache flush is best-effort under concurrent writes.
- Subprocess commands (`tenants:seed`, `tenants:create --migrate`) re-invoke the app binary and need a real app binary. Database proofs cover SQLite and Postgres; MySQL is not proven live.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-tenancy/LICENSE).
