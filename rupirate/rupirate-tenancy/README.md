# rupirate-tenancy

Multi-tenancy for Laravel Rust: tenant identification, per-tenant database connections, and cache, storage, and queue scoping.

Inspired by stancl/tenancy for Laravel PHP, rebuilt natively in Rust. Tenants live in the central `tenants` table, each with its own runtime database connection, and the `IdentifyTenant` middleware routes each request to its tenant. This package is not affiliated with stancl or with Laravel.

## Features

- Tenant identification by domain, subdomain, header, or path.
- Per-tenant database connections, switched by `run_as` or by middleware.
- Central lookups that keep working inside `run_as`.
- Multiple domains per tenant, derived database names, and create-and-migrate.
- Tenant-aware routes and fail-closed identification for tenant-only pages.
- Cache, storage, session, and key-value data scoped per tenant, with per-tenant cache flush and Redis key prefixing.
- Automatic tenant queue dispatch, with a helper that re-enters the tenant inside jobs.
- Lifecycle events and commands to list, create, delete, migrate, and seed tenants.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["tenancy"] }
```

```bash
# Or with cargo:
cargo add rupirate --features tenancy
```

Examples use the facade paths (`rupirate::tenancy::`). If you installed the crate directly, use `rupirate_tenancy::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-tenancy = "0.5.1"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-tenancy = { path = "../rupirate-tenancy" }
```

Register the provider:

```rust
use laravel::Application;
use rupirate::tenancy::TenancyServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(TenancyServiceProvider);
});
```

Then run `migrate` once. The provider registers the `tenants` and `tenant_domains` table migrations, so they run on the central database.

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use laravel::resolve;
use rupirate::tenancy::Tenancy;

let tenancy = resolve::<Tenancy>().await?;

let tenant = tenancy
    .create("acme", "acme.example.com", "sqlite::memory:")
    .await?;

tenancy.run_as(&tenant, async {
    // Model queries here use acme's database.
}).await?;

tenancy.forget(&tenant).await?;
```

**Note:** `run_as` leaves the tenant current when it returns, so call `forget` before you create another tenant in the same task.

## Configuration

| Env var | Default |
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

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-tenancy/DOCUMENTATION.md) for the full guide.

## Limitations

- No `tenants:rollback`: the framework has no migration rollback API and migrations have no down step.
- No Redis wrapper: `redis_key` prefixes keys only, and no live Redis verification is possible on this VM.
- The key-value store upsert uses `ON CONFLICT`, which works on SQLite and Postgres, not MySQL; cache flush is best-effort under concurrent writes.
- Subprocess commands (`tenants:seed`, `create --migrate`) re-invoke the app binary and need a real app binary. Database proofs are SQLite only.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-tenancy/LICENSE).
