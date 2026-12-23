# rupirate-permission

[![crates.io](https://img.shields.io/crates/v/rupirate-permission.svg)](https://crates.io/crates/rupirate-permission)
[![downloads](https://img.shields.io/crates/d/rupirate-permission.svg)](https://crates.io/crates/rupirate-permission)
[![license](https://img.shields.io/crates/l/rupirate-permission.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-permission/LICENSE)
[![docs.rs](https://docs.rs/rupirate-permission/badge.svg)](https://docs.rs/rupirate-permission)

Database-backed roles and permissions for Laravel Rust. You create a permission for each action in your app, group permissions into roles, give roles to your users, and check them in code or on your routes. Any model can hold roles and permissions, not only users, and a shared cache keeps every instance of your app in step when a grant changes.

## Features

- Two concept classes: `Roles` for everything about roles, `Permissions` for everything about permissions.
- Roles and permissions stored in your database, scoped by guard.
- Checks in code (`permissions.can(...)`, `roles.has(...)`) and route middleware (`RequireRole`, `RequirePermission`, `RequireRoleOrPermission`).
- Direct permissions on a model, alongside permissions inherited through roles.
- Wildcard permissions such as `posts.*`, off by default.
- Team scoping, off by default, and integer or string (UUID, ULID) model ids.
- A shared permission cache, so a revoke on one instance reaches the others.
- Console commands to create roles and permissions, list them, and clear the cache.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["permission"] }
```

```bash
# Or with cargo:
cargo add rupirate --features permission
```

Or install the crate directly:

```toml
[dependencies]
rupirate-permission = "0.6.0"
```

Examples use the facade paths (`rupirate::permission::...`). If you installed the crate directly, use `rupirate_permission::...` instead.

Register the provider in your application:

```rust
use laravel::Application;
use rupirate::permission::PermissionServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PermissionServiceProvider);
});
```

Then run the migrations:

```bash
cargo run -- migrate
```

The provider registers `Roles` and `Permissions` as singletons, the package migrations (3 files, creating the `roles`, `permissions`, and pivot tables), and the console commands.

## Quick Start

This example sets up a blog app. Ada, user `42`, gets the `editor` role, and the role carries the `edit posts` permission:

```rust
use laravel::resolve;
use rupirate::permission::{Permissions, Roles};

async fn example() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;
    let permissions = resolve::<Permissions>().await?;

    roles.create("editor", None).await?;
    permissions.create("edit posts", None).await?;
    roles.assign_permission("editor", "edit posts", None).await?;
    roles.give("user", 42, "editor", None).await?;

    if permissions.can("user", 42, "edit posts", None).await? {
        // Ada may edit posts.
    }

    Ok(())
}
```

Role work goes through `Roles` and permission work through `Permissions`. The last argument of each call is an optional guard: `None` uses the default guard, `web`.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `PERMISSION_DEFAULT_GUARD` | `web` | Guard used when a call passes `None`. |
| `PERMISSION_CREATE_ON_ASSIGN` | `false` | Create missing roles and permissions on assign instead of erroring. |
| `PERMISSION_ENABLE_WILDCARD` | `false` | Wildcard matching on permission checks, so `posts.*` implies `posts.create`. |
| `PERMISSION_ENABLE_TEAMS` | `false` | Scope roles and assignments per team. |
| `PERMISSION_CACHE_TTL_SECONDS` | `3600` | How long a cached permission list lives in the shared cache store, in seconds. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-permission/DOCUMENTATION.md) for the full guide: checks, middleware, wildcards, teams, caching, commands, and the API reference.

## Limitations

- The migrations and the full test suite are verified on SQLite and on live Postgres 16. MySQL runs the same schema-builder calls but has not been run live.
- The shared cache needs a shared, durable cache store (`CACHE_STORE=database` or `redis`) for a revoke on one instance to reach the others. With the per-process `memory` store it does not, and the package logs a warning.
- The two model pivot tables have no composite primary key, so two requests assigning the same role at the same instant can leave a duplicate row. Checks are set-based and reads dedupe, so a duplicate changes nothing.
- There is no typed validation error: invalid input surfaces as the framework's generic error, so a handler propagating it answers `500`, not `422`. Validate user input first when you need a `422`.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-permission/LICENSE).
