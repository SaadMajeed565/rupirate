# rupirate-permission

Database-backed roles and permissions with checks and route middleware, for Laravel Rust.

Inspired by spatie/laravel-permission, rebuilt natively in Rust. A role groups permissions under one name, a permission names a single action, and any model can hold either one. This package is not affiliated with Spatie or with Laravel.

## Features

- Two concept classes: `Roles` for everything about roles, `Permissions` for everything about permissions.
- Roles and permissions stored in the database, scoped by guard.
- Checks in code (`permissions.can(...)`, `roles.has(...)`) and route middleware.
- Wildcard permissions (`posts.*`) and a combined role-or-permission middleware.
- Team scoping and UUID/ULID model ids.
- A shared cache store, so a revoke on one instance reaches the others.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["permission"] }
```

```bash
# Or with cargo:
cargo add rupirate --features permission
```

Examples use the facade paths (`rupirate::permission::`). If you installed the crate directly, use `rupirate_permission::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-permission = "0.5.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-permission = { path = "../rupirate-permission" }
```

Register the provider:

```rust
use laravel::Application;
use rupirate::permission::PermissionServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PermissionServiceProvider);
});
```

Then run `migrate` once. The package ships 3 migration files.

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use laravel::resolve;
use rupirate::permission::{Permissions, Roles};

let roles = resolve::<Roles>().await?;
let permissions = resolve::<Permissions>().await?;

roles.create("editor", None).await?;
permissions.create("edit posts", None).await?;
roles.assign_permission("editor", "edit posts", None).await?;
roles.give("user", 42, "editor", None).await?;

if permissions.can("user", 42, "edit posts", None).await? {
    // Ada may edit posts.
}
```

Role work goes through `Roles`, permission work through `Permissions`. Before 0.5.0 every method sat on `Permissions`; the old methods still work as deprecated shims, and DOCUMENTATION.md has the migration table.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `PERMISSION_DEFAULT_GUARD` | `web` | Guard used when callers pass `None` |
| `PERMISSION_CREATE_ON_ASSIGN` | `false` | Auto-create missing roles and permissions on assign |
| `PERMISSION_ENABLE_WILDCARD` | `false` | Spatie-style wildcard matching on permission checks |
| `PERMISSION_ENABLE_TEAMS` | `false` | Scope roles and permissions per team |
| `PERMISSION_CACHE_TTL_SECONDS` | `3600` | How long a cached permission list lives in the shared cache store, in seconds |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-permission/DOCUMENTATION.md) for the full guide.

## Limitations

- The migrations and the full test suite are verified on SQLite and on live Postgres 16.16 (2026-12-17: fresh install, upgrade from the pre-uuid schema with rows preserved, and every database test backed by Postgres via `PERMISSION_TEST_DATABASE_URL`). MySQL runs the same schema-builder calls but has not been run live.
- The shared cache is verified on the `database` store in the test suite and on a live Redis 7.0 server (2026-12-15: direct and role-level revokes on one instance visible to a second instance through Redis).
- The two model pivots have no composite primary key. A concurrent double-assign can leave a duplicate row, which is harmless: checks are set-based and reads dedupe.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-permission/LICENSE).
