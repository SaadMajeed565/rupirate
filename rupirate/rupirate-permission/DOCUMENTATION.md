# rupirate-permission

- [Introduction](#introduction)
- [Installation](#installation)
  - [Migrations](#migrations)
- [Getting Started](#getting-started)
  - [Roles](#roles)
  - [Permissions](#permissions)
- [Checks](#checks)
  - [The main check](#the-main-check)
  - [Role checks](#role-checks)
  - [Direct permissions](#direct-permissions)
  - [Any and all](#any-and-all)
  - [Looking things up](#looking-things-up)
- [Middleware](#middleware)
  - [RequireRole and RequirePermission](#requirerole-and-requirepermission)
  - [RequireRoleOrPermission](#requireroleorpermission)
- [Wildcards](#wildcards)
- [Teams](#teams)
  - [Setting the team](#setting-the-team)
  - [Team roles and assignments](#team-roles-and-assignments)
- [Caching](#caching)
- [Logging](#logging)
- [Commands](#commands)
- [Migrating from 0.4](#migrating-from-04)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-permission` gives your app roles and permissions, stored in the database. You create permissions for the things people may do, group them into roles, give roles to users, and check them in your code or on your routes.

The package has four core ideas:

- A **permission** names one action, such as `edit posts`.
- A **role** groups permissions under one name, such as `editor`.
- A **model** is who holds them, named by its type and id, such as `("user", 42)`. Any model can hold roles and permissions, not only users.
- A **guard** keeps names apart. A `web` role named `admin` is not the same as an `api` role named `admin`.

The API has two concept classes. `Roles` owns everything about roles: creating them, putting permissions in them, giving them to models, and checking role membership. `Permissions` owns everything about permissions: creating them, giving them directly to models, and checking what a model may do. Assignment verbs live on the class of the thing being assigned, so you give a role through `Roles` and a permission through `Permissions`. Both classes share one internal engine, so guard scoping, team scoping, and cache invalidation behave the same whichever class a write goes through.

This guide uses one example throughout: a blog app. It has two roles, `admin` and `editor`, and three permissions, `edit posts`, `delete posts`, and `publish posts`. Its user is Ada, with id `42`. Swap in your own names and ids. The flow stays the same.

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

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::permission::PermissionServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PermissionServiceProvider);
});
```

The provider registers both concept classes, `Roles` and `Permissions`, as singletons built from the same config. It also registers the package migrations and the console commands.

Then run `migrate` once.

### Migrations

The package ships 3 migration files:

| File | What it does |
|---|---|
| `2026_12_02_000001_create_permission_tables.rs` | Creates the `roles`, `permissions`, `model_has_roles`, `model_has_permissions`, and `role_has_permissions` tables, with composite primary keys and cascading foreign keys on the pivots. |
| `2026_12_05_000001_add_model_uuid.rs` | Adds a nullable `model_uuid` column to both model pivots, for string model ids. It also drops the composite primary keys on those pivots. |
| `2026_12_05_000002_add_team_id.rs` | Adds a nullable `team_id` to `roles` and both model pivots, for teams. |

The two later migrations are backward compatible. Existing rows get `NULL` in the new columns, which means the global scope.

## Getting Started
The examples below use the rupirate facade, the recommended way to use this package.

You resolve the two concept classes and use each for its own concept. `Roles` lives in `src/roles.rs`, `Permissions` in `src/permissions.rs`, and the shared engine behind both in `src/core.rs`. Here is the whole flow for the blog app:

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

Each method takes an optional guard as its last argument. Pass `None` to use the default guard, which is `web`. A `web` role named `editor` is never the same as an `api` role named `editor`.

The methods below all take the same shape: a model type (`"user"`), a model id (`42`, or a UUID string), a name, and an optional guard.

### Roles

You create roles explicitly, before you assign them:

```rust
roles.create("admin", None).await?;
roles.create("editor", None).await?;
```

`Roles::create` returns the existing role when one already exists with the same name and guard, so calling it twice is safe. A name is trimmed, and an empty name or a name with control characters errors. `roles.find("editor", "web")` looks one up, `roles.all()` lists every role, and `roles.delete("editor", None)` deletes one, removing it from every model that held it.

### Permissions

Permissions work the same way, through their own class:

```rust
permissions.create("edit posts", None).await?;
permissions.create("delete posts", None).await?;
permissions.create("publish posts", None).await?;
```

`Permissions::create` returns the existing permission when one already exists with the same name and guard. `permissions.find("edit posts", "web")` looks one up, `permissions.all()` lists every permission, and `permissions.delete("edit posts", None)` deletes one.

### Giving permissions to a role

You put permissions in a role with `Roles::assign_permission`, because the role is the thing being changed:

```rust
roles.assign_permission("editor", "edit posts", None).await?;
roles.assign_permission("editor", "publish posts", None).await?;
roles.assign_permission("admin", "edit posts", None).await?;
roles.assign_permission("admin", "delete posts", None).await?;
roles.assign_permission("admin", "publish posts", None).await?;
```

The `editor` role now holds `edit posts` and `publish posts`. The `admin` role holds all three. You read them back with `roles.permissions_of("editor", None)`, which errors when the role does not exist instead of reading as an empty list, and never auto-creates the role. `roles.revoke_permission("editor", "edit posts", None)` takes one back out.

### Giving a role to a user

You give a role to a model with `Roles::give`, and a permission directly with `Permissions::give`:

```rust
roles.give("user", 42, "editor", None).await?;
permissions.give("user", 42, "delete posts", None).await?;
```

Ada now holds the `editor` role, so she inherits `edit posts` and `publish posts` through it. She also holds `delete posts` directly. A direct permission and a role permission are checked the same way by `can`.

### Taking it back

You remove a role with `Roles::revoke` and a direct permission with `Permissions::revoke`:

```rust
roles.revoke("user", 42, "editor", None).await?;
permissions.revoke("user", 42, "delete posts", None).await?;
```

You replace a whole set at once with `sync` on each class:

```rust
roles.sync("user", 42, &["admin"], None).await?;
permissions.sync("user", 42, &[], None).await?;
```

`roles.sync` gives Ada exactly the roles you list and removes the rest. `permissions.sync` does the same for direct permissions, leaving permissions inherited through roles untouched. Both syncs run inside one transaction, so a failure partway through leaves the old set untouched. Both dedupe repeated names first, so `&["admin", "admin"]` assigns the role once instead of failing.

> [!WARNING]
> Assign and revoke are strict by default. `Roles::give`, `Permissions::give`, and `Roles::assign_permission` do not create missing names: a typo like `"admn"` errors instead of silently creating a new role. Create roles and permissions explicitly first, or set `PERMISSION_CREATE_ON_ASSIGN=true` to opt back into auto-create.

## Checks

You check what a model may do with the methods below. Every check takes a model type, a model id, one or more names, and an optional guard. A check that finds no grant returns `false`. A check that cannot reach the database returns an error.

### The main check

`can` is the check you use most. It returns `true` when the model holds the permission directly or through a role:

```rust
if permissions.can("user", 42, "edit posts", None).await? {
    // Ada may edit posts.
}
```

`permissions.has(...)` is the same check under the `has_*` name the rest of the family uses.

### Role checks

Role checks live on `Roles`, because role membership is the thing being asked about. `roles.has` returns `true` when the model holds the role:

```rust
if roles.has("user", 42, "editor", None).await? {
    // Ada is an editor.
}
```

`roles.has_any` returns `true` when the model holds at least one of the listed roles. `roles.has_all` returns `true` only when the model holds every one:

```rust
roles.has_any("user", 42, &["admin", "editor"], None).await?;
roles.has_all("user", 42, &["admin", "editor"], None).await?;
```

An empty list returns `false` for both. A check with nothing to check must never pass.

### Direct permissions

`permissions.has_direct` checks only permissions granted directly to the model. It ignores permissions inherited through roles:

```rust
// Ada holds "delete posts" directly, so this is true.
permissions.has_direct("user", 42, "delete posts", None).await?;

// Ada holds "edit posts" only through the editor role, so this is false.
permissions.has_direct("user", 42, "edit posts", None).await?;
```

Use it when the distinction matters, for example when you want to know whether a permission was granted personally rather than inherited.

### Any and all

`permissions.has_any` returns `true` when the model holds at least one of the listed permissions. `permissions.has_all` returns `true` only when the model holds every one:

```rust
permissions.has_any("user", 42, &["edit posts", "delete posts"], None).await?;
permissions.has_all("user", 42, &["edit posts", "publish posts"], None).await?;
```

An empty list returns `false` for `has_all` on both classes, for the same reason as the role checks. This is a deliberate break from upstream Spatie, whose `hasAllPermissions([])` is vacuously true.

### Looking things up

You list everything, or look one up by name and guard:

```rust
let all_roles = roles.all().await?; // all guards, ordered by name
let all_permissions = permissions.all().await?;

let role = roles.find("editor", "web").await?; // Option<Role>
let permission = permissions.find("edit posts", "web").await?;
```

`find` on either class returns `None` when no role or permission exists with that name and guard. You list what one model holds with `of_model` on each class:

```rust
let held_roles = roles.of_model("user", 42, None).await?;
let granted = permissions.of_model("user", 42, None).await?;
let direct = permissions.direct_of_model("user", 42, None).await?;
```

`permissions.of_model` returns direct permissions plus permissions inherited through roles. `permissions.direct_of_model` returns only the direct ones. `roles.of_model` returns the model's roles, and `roles.permissions_of("editor", None)` returns what a role holds.

`Role` and `Permission` both carry `id`, `name`, `guard_name`, `created_at`, and `updated_at`. `Role` lives in `src/roles.rs` and also carries `team_id` (`Option<i64>`, `None` for a global role). `Permission` lives in `src/permissions.rs`.

| Method | Returns | What it answers |
|---|---|---|
| `permissions.can` / `permissions.has` | `bool` | Does the model hold this permission, directly or through a role? |
| `roles.has` | `bool` | Does the model hold this role? |
| `roles.has_any` | `bool` | Does the model hold at least one of these roles? |
| `roles.has_all` | `bool` | Does the model hold every one of these roles? |
| `permissions.has_any` | `bool` | Does the model hold at least one of these permissions? |
| `permissions.has_all` | `bool` | Does the model hold every one of these permissions? |
| `permissions.has_direct` | `bool` | Does the model hold this permission directly, not through a role? |
| `roles.of_model` | `Vec<Role>` | Which roles does the model hold? |
| `permissions.of_model` | `Vec<Permission>` | Which permissions does the model hold, direct and inherited? |
| `permissions.direct_of_model` | `Vec<Permission>` | Which permissions does the model hold directly? |
| `roles.permissions_of` | `Vec<Permission>` | Which permissions does this role hold? |
| `roles.all` | `Vec<Role>` | Every role, all guards, ordered by name. |
| `permissions.all` | `Vec<Permission>` | Every permission, all guards, ordered by name. |
| `roles.find` | `Option<Role>` | The role with this name and guard, if one exists. |
| `permissions.find` | `Option<Permission>` | The permission with this name and guard, if one exists. |

## Middleware

You guard routes with `RequireRole`, `RequirePermission`, or `RequireRoleOrPermission`. They live in `src/middleware.rs`. Attach them after the authentication middleware, so guests never reach them. A guest that does reach them gets a `403`, not a login redirect. The redirect is `Authenticate`'s job.

### RequireRole and RequirePermission

`RequireRole` passes when the user holds the role. `RequirePermission` passes when the user holds the permission:

```rust
use laravel::auth::Authenticate;
use rupirate::permission::{RequirePermission, RequireRole};

web.middleware(Authenticate::new())
    .middleware(RequireRole::<User>::new(["admin"]))
    .get("/admin", index);

web.middleware(Authenticate::new())
    .middleware(RequirePermission::<User>::new(["edit posts"]))
    .get("/posts", store);
```

`new(["admin", "editor"])` passes when the user holds any of the listed names. Chain `.all()` to require every one instead:

```rust
RequireRole::<User>::new(["admin", "editor"]).all()
```

Chain `.model_type("team")` when the model type is not `"user"`, and `.guard("api")` when the guard is not the default:

```rust
RequirePermission::<User>::new(["edit posts"]).guard("api")
```

A user without the role or permission gets a `403`. A database error fails closed with a `500`, never a pass. An empty list denies.

### RequireRoleOrPermission

`RequireRoleOrPermission` passes when the user holds any listed name as a role or as a permission. It is upstream Spatie's `role_or_permission` middleware, with the same `.all()`, `.model_type()`, and `.guard()` API:

```rust
use rupirate::permission::RequireRoleOrPermission;

web.middleware(Authenticate::new())
    .middleware(RequireRoleOrPermission::<User>::new(["admin", "edit posts"]))
    .get("/dashboard", index);
```

A name that is both a role and a permission passes on either. With `.all()`, every listed name must pass as a role or as a permission.

## Wildcards

Set `PERMISSION_ENABLE_WILDCARD=true` to turn on Spatie-style wildcard matching on permission checks. The matching lives in `src/wildcard.rs`. A granted permission name becomes a pattern. Parts are separated by dots, subparts by commas, and `*` means ALL, not ANY.

```rust
permissions.create("posts.*", None).await?;
permissions.give("user", 42, "posts.*", None).await?;

// All of these are now true:
permissions.can("user", 42, "posts.create", None).await?;
permissions.can("user", 42, "posts.edit", None).await?;
permissions.can("user", 42, "posts.delete", None).await?;

// But these are false: a different resource is not covered, and
// "posts.*" covers things under posts, not the bare name itself.
permissions.can("user", 42, "comments.create", None).await?;
permissions.can("user", 42, "posts", None).await?;
```

`*.create` matches any `*.create`. `posts.create,edit` matches `posts.create` and `posts.edit`. A granted permission implies everything below it, so granting `posts` also implies `posts.create`.

Wildcards apply in `permissions.can`, `permissions.has`, `permissions.has_any`, `permissions.has_all`, `permissions.has_direct`, and the middleware. Roles never use wildcards.

Wildcards are off by default, so checks are exact name matches unless you opt in. A granted permission with an empty part (for example `posts..create`) is malformed, and the check errors instead of matching silently.

> [!WARNING]
> Wildcards make grants broader than their names suggest. Granting `posts.*` grants every current and future action under `posts`, including actions you add later. Grant narrow patterns, and audit what each wildcard covers.

## Teams

Set `PERMISSION_ENABLE_TEAMS=true` to scope roles and permissions per team, in the shape of upstream Spatie's teams feature. The team context lives in `src/teams.rs`. Teams are off by default, and with teams off every query behaves exactly as before.

### Setting the team

The active team lives in the per-request context. You set it with the `SetTeam` middleware, attached before the role or permission middleware, or you set it in code:

```rust
use rupirate::permission::{RequireRole, SetTeam};

// From a request header (for example `X-Team-Id: 1`):
web.middleware(SetTeam::from_header("X-Team-Id"))
    .middleware(Authenticate::new())
    .middleware(RequireRole::<User>::new(["admin"]))
    .get("/admin", index);

// From the session (set the key on login):
web.middleware(SetTeam::from_session("team_id"))
    .middleware(Authenticate::new())
    .middleware(RequireRole::<User>::new(["admin"]))
    .get("/admin", index);

// A fixed team, for a route that only serves one team:
web.middleware(SetTeam::fixed(1))
    .middleware(Authenticate::new())
    .middleware(RequireRole::<User>::new(["admin"]))
    .get("/admin", index);
```

In service code, the same context is available through `set_team_id`, `clear_team_id`, and `current_team_id` on either class, or the free functions `set_permissions_team_id`, `clear_permissions_team_id`, and `get_permissions_team_id`. `with_teams(true)` on either class enables teams on a service built in code instead of from config.

The team id comes from the session or the header as an integer. An unparsable header value is logged and ignored, and the request keeps whatever team was already set, usually none. A missing session value is left unset. `SetTeam` never fails a request on its own. Attach it before `RequireRole`, `RequirePermission`, or `RequireRoleOrPermission`, or the check runs before the team is set.

### Team roles and assignments

A role created while a team is active belongs to that team. `roles.create` uses the active team, and `roles.create_in_team` takes an explicit `Option<i64>`:

```rust
roles.set_team_id(1);
roles.create("editor", None).await?; // team 1 role

roles.create_in_team("viewer", None, Some(2)).await?; // team 2 role
roles.create_in_team("admin", None, None).await?; // global role
```

The same name can exist as a different role on each team, and the unique index is `(team_id, name, guard_name)`. A role created with no team set is global: it can be assigned in any team. `roles.find` prefers the team role over the global role with the same name, and falls back to the global role when the team has none.

An assignment is always scoped to the team it was made in, and the pivot team is an exact match. A role assigned in team 1 is visible only in team 1. A role assigned with no team set is visible only when no team is set. It does not apply across teams.

> [!WARNING]
> This is the fail-closed reading of upstream Spatie, whose pivot filter is an exact match. A forgotten team set can never silently grant access in every team. To give a user a role in a team, assign it in that team.

`roles.sync` and `permissions.sync` only touch the active team's rows. `roles.delete` removes only the role `roles.find` resolves: the team role when one exists, else the global role. `permission:show` prints the team of each role when teams are enabled.

With teams on, the cache key gains a team segment, so a cached list for one team is never served to another.

## Caching

Permission lookups are cached in the framework's shared cache store, the store `CACHE_STORE` names. The key is `permission:perms:{type}:{id}:{guard}`, plus a `:team:{id}` segment (or `:team:global`) when teams are enabled. A cached list for one team is never served to another.

A revoke on one instance is visible to every other instance sharing the store. Every write bumps a shared generation counter, and a cached entry is only trusted while the generation it was stored under still matches. A cached entry also expires after `PERMISSION_CACHE_TTL_SECONDS` (default 3600, one hour), so a stale entry cannot survive an invalidation that was missed. The generation counter lives 30 days. If it expires, the counter resets and every entry becomes a miss: a re-query, never a stale read.

The store must be shared and durable for this to work. Set `CACHE_STORE=database` (the default store for apps that run the framework's cache tables migration, which creates the `cache` and `cache_locks` tables) or `redis`. With the default `memory` store the cache is per-process, and a revoke on one instance does not reach the others. The crate logs a warning once per process when it sees `memory` or `discard`.

A cache failure never fails a check. The database is queried instead, and the entry is simply not stored.

You clear the cached permissions with `permissions.forget_cached()`, or with the `permission:cache-reset` command, after out-of-band database changes. It bumps the shared generation, so every stored entry becomes a miss on its next read, on every instance sharing the store. It never flushes the whole cache store, so other data in the store is untouched.

```rust
permissions.forget_cached().await;
```

## Logging

Grants, revokes, syncs, and deletes are logged through the `log` facade, with the model type and id, the action, and the role or permission name. No secrets are ever logged. Enable a logger in your app to see them:

```text
permission: role `admin` given to user 42 (guard `web`)
permission: role `admin` revoked from user 42 (guard `web`)
```

A middleware denial is logged too, at warn level. A `can()` returning `false` is deliberately not logged: it is a read, not an event.

## Commands

The commands live in `src/commands.rs`.

| Command | What it does |
|---|---|
| `permission:create-role <name> [--guard <guard>]` | Create a role. |
| `permission:create-permission <name> [--guard <guard>]` | Create a permission. |
| `permission:show` | List all roles and permissions, with their guards (and their team, when teams are enabled). |
| `permission:cache-reset` | Clear the cached permissions on every instance sharing the store (it bumps the shared generation). |

## Migrating from 0.4

Before 0.5.0 every method sat on `Permissions`, roles included. In 0.5.0 role work moves to its own class, `Roles`, and both classes use short method names. Nothing else changes: the schema, the config, the guards, the teams, the cache, and every behaviour stay the same.

Every old method still works. The pre-0.5.0 names remain on `Permissions` as deprecated shims delegating to the same engine, so existing code compiles with a warning that names the new home. Migrate at your own pace:

| Before 0.5.0 (`permissions.…`) | 0.5.0 |
|---|---|
| `create_role` / `create_role_in_team` | `roles.create` / `roles.create_in_team` |
| `delete_role` / `find_role` / `roles()` | `roles.delete` / `roles.find` / `roles.all()` |
| `assign_permission_to_role` | `roles.assign_permission` |
| `revoke_permission_from_role` | `roles.revoke_permission` |
| `give_role` / `revoke_role` / `sync_roles` | `roles.give` / `roles.revoke` / `roles.sync` |
| `roles_of` | `roles.of_model` |
| `has_role` / `has_any_role` / `has_all_roles` | `roles.has` / `roles.has_any` / `roles.has_all` |
| `create_permission` / `delete_permission` / `find_permission` / `permissions()` | `permissions.create` / `permissions.delete` / `permissions.find` / `permissions.all()` |
| `give_permission` / `revoke_permission` / `sync_permissions` | `permissions.give` / `permissions.revoke` / `permissions.sync` |
| `permissions_of` | `permissions.of_model` |
| `has_permission` | `permissions.has` (or `permissions.can`, unchanged) |
| `has_any_permission` / `has_all_permissions` / `has_direct_permission` | `permissions.has_any` / `permissions.has_all` / `permissions.has_direct` |
| `forget_cached_permissions` | `permissions.forget_cached` |

Resolve the new class next to the old one: `let roles = resolve::<Roles>().await?;`. The provider registers both as singletons. Code that builds the service by hand builds each class the same way, for example `Roles::new("web").with_teams(true)`.

## Configuration

The config struct lives in `src/config.rs`. Every setting is an env var.

| Env var | Default | Description |
|---|---|---|
| `PERMISSION_DEFAULT_GUARD` | `web` | Guard used when callers pass `None`. |
| `PERMISSION_CREATE_ON_ASSIGN` | `false` | Auto-create missing roles and permissions on assign. |
| `PERMISSION_ENABLE_WILDCARD` | `false` | Spatie-style wildcard matching on permission checks. |
| `PERMISSION_ENABLE_TEAMS` | `false` | Scope roles and permissions per team. |
| `PERMISSION_CACHE_TTL_SECONDS` | `3600` | How long a cached permission list lives in the shared cache store, in seconds. |

You can also build each class in code instead of from config. Both take the same builders, because both wrap the same config:

```rust
use rupirate::permission::{Permissions, Roles};

let roles = Roles::new("web").with_teams(true);
let permissions = Permissions::new("web")
    .with_wildcard(true)
    .with_teams(true);
```

`with_cache_ttl` sets the cache lifetime. `with_options` takes the default guard and the create-on-assign flag together. `from_config` builds either class from a `PermissionConfig`, which is how the provider registers them.

## Limitations

- The migrations and the full test suite are verified on SQLite and on live Postgres 16.16 (2026-12-17). Setting `PERMISSION_TEST_DATABASE_URL` to a throwaway Postgres database runs every database test against Postgres instead of in-memory SQLite; `tests/live_postgres.rs` additionally proves a fresh install and an upgrade from the pre-uuid schema, where existing rows survive both later migrations with `model_uuid` and `team_id` `NULL` and string model ids work afterwards. MySQL runs the same schema-builder calls but has not been run live.
- The shared cache is verified on the `database` store in the test suite and on a live Redis 7.0 server (2026-12-15: direct and role-level revokes on one instance visible to a second instance through Redis).
- The two model pivots no longer have a composite primary key. The key had to go: it cannot hold the nullable `model_uuid` column, and it blocked the same role in two teams. The service prevents duplicate rows with an existence check before insert, so a duplicate only appears when two requests assign the same role at the same instant. A duplicate row is harmless: checks are set-based, reads dedupe by id, and sync and revoke delete every matching row.
- No live multi-instance run has been done. The cross-instance proof is two instances sharing one store in a test, including writes through `Roles` read back through `Permissions`, which is the same store mechanism real instances share.
- The crate has never run in a real app. It is tested, not battle-tested.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-permission/LICENSE).
