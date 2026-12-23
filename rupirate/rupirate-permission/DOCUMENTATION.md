# rupirate-permission

- [Introduction](#introduction)
- [Installation](#installation)
  - [Migrations](#migrations)
- [Getting Started](#getting-started)
- [Managing Roles and Permissions](#managing-roles-and-permissions)
  - [Creating and deleting](#creating-and-deleting)
  - [Permissions on a role](#permissions-on-a-role)
  - [Names and strict assignment](#names-and-strict-assignment)
- [Assigning to Models](#assigning-to-models)
  - [Giving and revoking](#giving-and-revoking)
  - [Syncing a set](#syncing-a-set)
  - [Model types and model ids](#model-types-and-model-ids)
- [Checking Access](#checking-access)
  - [The main check](#the-main-check)
  - [Role checks](#role-checks)
  - [Any and all](#any-and-all)
  - [Direct permissions](#direct-permissions)
  - [Listing what a model holds](#listing-what-a-model-holds)
  - [Guards](#guards)
- [Middleware](#middleware)
  - [RequireRole and RequirePermission](#requirerole-and-requirepermission)
  - [RequireRoleOrPermission](#requireroleorpermission)
  - [Middleware options](#middleware-options)
- [Wildcard Permissions](#wildcard-permissions)
- [Teams](#teams)
  - [Setting the team](#setting-the-team)
  - [Team roles and assignments](#team-roles-and-assignments)
- [Caching](#caching)
- [Logging](#logging)
- [Commands](#commands)
- [Configuration](#configuration)
  - [Building the classes in code](#building-the-classes-in-code)
- [Migrating from 0.4](#migrating-from-04)
- [API Reference](#api-reference)
  - [Roles](#roles)
  - [Permissions](#permissions)
  - [Role and Permission](#role-and-permission)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-permission` gives your Laravel Rust app database-backed roles and permissions. You create a permission for each thing people may do, group permissions into roles, give roles to your users, and check them in your code or on your routes.

Four ideas carry the whole package:

- A **permission** names one action, such as `edit posts`.
- A **role** groups permissions under one name, such as `editor`.
- A **model** is who holds them, named by its type and id, such as `("user", 42)`. Any model can hold roles and permissions, not only users.
- A **guard** keeps names apart. A `web` role named `admin` is never the same as an `api` role named `admin`.

The API has two concept classes. `Roles` owns everything about roles: creating them, putting permissions in them, giving them to models, and checking role membership. `Permissions` owns everything about permissions: creating them, giving them directly to models, and checking what a model may do. Assignment verbs live on the class of the thing being assigned, so you give a role through `Roles` and a permission through `Permissions`. Both classes share one internal engine, so guard scoping, team scoping, wildcard matching, and cache invalidation behave the same whichever class a write goes through.

A permission reaches a user by one of two paths, and the main check, `can`, answers for both:

```mermaid
flowchart LR
    P[Permission: edit posts] --> R[Role: editor]
    R --> U[User 42: Ada]
    P -. direct grant .-> U
    U --> C{"can(user, 42, edit posts)"}
```

This guide uses one example throughout: a blog app. It has two roles, `admin` and `editor`, and three permissions, `edit posts`, `delete posts`, and `publish posts`. Its user is Ada, with id `42`. The `editor` role holds `edit posts` and `publish posts`, the `admin` role holds all three, and Ada holds the `editor` role plus `delete posts` granted directly. Swap in your own names and ids. The flow stays the same.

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

Examples in this guide use the facade paths (`rupirate::permission::...`). If you installed the crate directly, use `rupirate_permission::...` instead. Everything else is identical.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::permission::PermissionServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PermissionServiceProvider);
});
```

The provider registers both concept classes, `Roles` and `Permissions`, as singletons built from the same config. It also registers the package migrations and the console commands.

Then run the migrations:

```bash
cargo run -- migrate
```

### Migrations

The package ships 3 migration files:

| File | What it does |
|---|---|
| `2026_12_02_000001_create_permission_tables.rs` | Creates the `roles`, `permissions`, `model_has_roles`, `model_has_permissions`, and `role_has_permissions` tables, with cascading foreign keys on the pivots. |
| `2026_12_05_000001_add_model_uuid.rs` | Adds a nullable `model_uuid` column to both model pivots, for string model ids. It also drops the composite primary keys on those pivots. |
| `2026_12_05_000002_add_team_id.rs` | Adds a nullable `team_id` to `roles` and both model pivots, for teams. |

The two later migrations are backward compatible. Existing rows get `NULL` in the new columns, which means the global scope.

## Getting Started

You resolve the two concept classes from the container and use each for its own concept. `Roles` lives in `src/roles.rs`, `Permissions` in `src/permissions.rs`, and the shared engine behind both in `src/core.rs`.

Here is the whole blog setup, end to end:

```rust
use laravel::resolve;
use rupirate::permission::{Permissions, Roles};

async fn set_up_blog() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;
    let permissions = resolve::<Permissions>().await?;

    // Create the roles and permissions.
    roles.create("admin", None).await?;
    roles.create("editor", None).await?;
    permissions.create("edit posts", None).await?;
    permissions.create("delete posts", None).await?;
    permissions.create("publish posts", None).await?;

    // Put permissions in the roles.
    roles.assign_permission("editor", "edit posts", None).await?;
    roles.assign_permission("editor", "publish posts", None).await?;
    roles.assign_permission("admin", "edit posts", None).await?;
    roles.assign_permission("admin", "delete posts", None).await?;
    roles.assign_permission("admin", "publish posts", None).await?;

    // Give Ada the editor role, plus delete posts directly.
    roles.give("user", 42, "editor", None).await?;
    permissions.give("user", 42, "delete posts", None).await?;

    // Ada can edit through her role, and delete through her direct grant.
    assert!(permissions.can("user", 42, "edit posts", None).await?);
    assert!(permissions.can("user", 42, "delete posts", None).await?);
    assert!(roles.has("user", 42, "editor", None).await?);

    Ok(())
}
```

Each method takes an optional guard as its last argument. Pass `None` to use the default guard, which is `web` unless you change `PERMISSION_DEFAULT_GUARD`. The methods below all take the same shape: a model type (`"user"`), a model id (`42`, or a UUID string), a name, and an optional guard.

The rest of this guide takes each piece in turn, using the same blog state.

## Managing Roles and Permissions

### Creating and deleting

You create roles and permissions explicitly, before you assign them:

```rust
use laravel::resolve;
use rupirate::permission::{Permissions, Roles};

async fn create_them() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;
    let permissions = resolve::<Permissions>().await?;

    let editor = roles.create("editor", None).await?;
    assert_eq!(editor.name, "editor");
    assert_eq!(editor.guard_name, "web");

    let edit = permissions.create("edit posts", None).await?;
    assert_eq!(edit.name, "edit posts");

    // Creating the same name again returns the existing row.
    let again = roles.create("editor", None).await?;
    assert_eq!(again.id, editor.id);

    Ok(())
}
```

`create` on either class returns the existing row when one already exists with the same name and guard, so calling it twice is safe, including from two requests at once. You look one up with `find`, list them all with `all`, and delete with `delete`:

```rust
use laravel::resolve;
use rupirate::permission::{Permissions, Roles};

async fn look_them_up() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;
    let permissions = resolve::<Permissions>().await?;

    let editor = roles.find("editor", "web").await?; // Option<Role>
    let edit = permissions.find("edit posts", "web").await?; // Option<Permission>
    assert!(editor.is_some());
    assert!(edit.is_some());

    let all_roles = roles.all().await?; // every guard, ordered by name
    let all_permissions = permissions.all().await?;
    assert_eq!(all_roles.len(), 2);
    assert_eq!(all_permissions.len(), 3);

    Ok(())
}
```

`find` takes the guard as a plain `&str`, not an `Option`, so you always name the guard you mean. It returns `None` when no row exists with that name and guard.

Deleting a role removes it from every model that held it, and deleting a permission removes it from every role and model, through the pivot foreign keys. `delete` returns whether a row was deleted:

```rust
use laravel::resolve;
use rupirate::permission::{Permissions, Roles};

async fn delete_them() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;
    let permissions = resolve::<Permissions>().await?;

    roles.create("moderator", None).await?;
    permissions.create("pin posts", None).await?;
    roles.assign_permission("moderator", "pin posts", None).await?;
    roles.give("user", 42, "moderator", None).await?;

    let deleted = roles.delete("moderator", None).await?;
    assert!(deleted);
    assert!(!roles.has("user", 42, "moderator", None).await?);

    // Deleting again deletes nothing and returns false.
    assert!(!roles.delete("moderator", None).await?);
    assert!(permissions.delete("pin posts", None).await?);

    Ok(())
}
```

### Permissions on a role

You put permissions in a role with `Roles::assign_permission`, because the role is the thing being changed. Both names are resolved under the same guard, so a role and a permission from different guards can never be attached:

```rust
use laravel::resolve;
use rupirate::permission::Roles;

async fn fill_the_editor_role() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;

    roles.assign_permission("editor", "edit posts", None).await?;
    roles.assign_permission("editor", "publish posts", None).await?;

    let held = roles.permissions_of("editor", None).await?;
    let names: Vec<&str> = held.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["edit posts", "publish posts"]);

    // Every model holding the role loses the permission at once.
    roles.revoke_permission("editor", "publish posts", None).await?;
    let held = roles.permissions_of("editor", None).await?;
    assert_eq!(held.len(), 1);

    // Put it back for the rest of the guide.
    roles.assign_permission("editor", "publish posts", None).await?;

    Ok(())
}
```

`permissions_of` returns the role's permissions ordered by name. It errors when the role does not exist for the guard, so a typo never reads as "this role grants nothing", and it never auto-creates the role, even with `PERMISSION_CREATE_ON_ASSIGN` on.

### Names and strict assignment

Names are trimmed, and an empty name, a name over 255 characters, or a name with control characters errors. The trimmed form is what is stored and matched, so `" editor "` and `"editor"` are the same role.

Assignment is strict by default. `Roles::give`, `Permissions::give`, and `Roles::assign_permission` do not create missing names: a typo errors instead of silently creating a new role or permission:

```rust
use laravel::resolve;
use rupirate::permission::Roles;

async fn a_typo_errors() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;

    // There is no role named "admn", so this is an error, not a new role.
    let result = roles.give("user", 42, "admn", None).await;
    assert!(result.is_err());

    Ok(())
}
```

Revoke is strict the same way: revoking a name that does not exist errors instead of silently doing nothing. Create roles and permissions explicitly first. If you prefer assignment to create what is missing, set `PERMISSION_CREATE_ON_ASSIGN=true` and the assign calls create the named role or permission on the spot.

**Note:** Giving the same role or permission twice is a no-op, not an error. Only missing names error.

## Assigning to Models

### Giving and revoking

You give a role to a model with `Roles::give`, and a permission directly with `Permissions::give`. A direct permission and a role permission are checked the same way by `can`; the difference is only where the grant lives:

```rust
use laravel::resolve;
use rupirate::permission::{Permissions, Roles};

async fn give_and_revoke() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;
    let permissions = resolve::<Permissions>().await?;

    roles.give("user", 42, "editor", None).await?;
    permissions.give("user", 42, "delete posts", None).await?;
    assert!(permissions.can("user", 42, "edit posts", None).await?);
    assert!(permissions.can("user", 42, "delete posts", None).await?);

    roles.revoke("user", 42, "editor", None).await?;
    permissions.revoke("user", 42, "delete posts", None).await?;
    assert!(!permissions.can("user", 42, "edit posts", None).await?);
    assert!(!permissions.can("user", 42, "delete posts", None).await?);

    // Put Ada back where the guide has her.
    roles.give("user", 42, "editor", None).await?;
    permissions.give("user", 42, "delete posts", None).await?;

    Ok(())
}
```

### Syncing a set

`sync` replaces a model's whole set at once. `roles.sync` gives Ada exactly the roles you list and removes the rest. `permissions.sync` does the same for direct permissions, leaving permissions inherited through roles untouched:

```rust
use laravel::resolve;
use rupirate::permission::{Permissions, Roles};

async fn sync_sets() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;
    let permissions = resolve::<Permissions>().await?;

    // Ada becomes an admin, and only an admin.
    roles.sync("user", 42, &["admin"], None).await?;
    assert!(roles.has("user", 42, "admin", None).await?);
    assert!(!roles.has("user", 42, "editor", None).await?);

    // Her direct permissions are cleared. The ones she inherits
    // through the admin role stay.
    permissions.sync("user", 42, &[], None).await?;
    assert!(permissions.direct_of_model("user", 42, None).await?.is_empty());
    assert!(permissions.can("user", 42, "delete posts", None).await?);

    // Back to editor, with delete posts direct, for the rest of the guide.
    roles.sync("user", 42, &["editor"], None).await?;
    permissions.give("user", 42, "delete posts", None).await?;

    Ok(())
}
```

Both syncs run inside one transaction, so a failure partway through leaves the old set untouched. Both dedupe repeated names first, so `&["admin", "admin"]` assigns the role once instead of failing. Syncing to an empty list clears the set.

### Model types and model ids

The model type is a string you choose, and it is part of the identity: `("user", 42)` and `("team", 42)` are different holders. Use one consistent type string per model in your app.

The model id is a `ModelId`. Integer ids pass as integers, and string primary keys (a UUID, a ULID, or any other string key) pass as strings. Every method that takes a model id accepts both:

```rust
use laravel::resolve;
use rupirate::permission::{Permissions, Roles};

async fn string_ids() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;
    let permissions = resolve::<Permissions>().await?;

    roles.give("user", 42, "editor", None).await?;
    roles
        .give("user", "550e8400-e29b-41d4-a716-446655440000", "editor", None)
        .await?;

    assert!(permissions.can("user", 42, "edit posts", None).await?);
    assert!(
        permissions
            .can("user", "550e8400-e29b-41d4-a716-446655440000", "edit posts", None)
            .await?
    );

    Ok(())
}
```

An integer id and the same digits as a string id are different models: `42` and `"42"` each see only their own roles and permissions. The string is stored as-is and is not validated as a UUID, so ULIDs and other string keys work too. `ModelId` lives in `src/model_id.rs`.

## Checking Access

Every check takes a model type, a model id, one or more names, and an optional guard. A check that finds no grant returns `false`. A check that cannot reach the database returns an error, so a failure never reads as a pass.

### The main check

`can` is the check you use most. It returns `true` when the model holds the permission directly or through a role:

```rust
use laravel::resolve;
use rupirate::permission::Permissions;

async fn the_main_check() -> laravel::Result<()> {
    let permissions = resolve::<Permissions>().await?;

    // True through the editor role.
    assert!(permissions.can("user", 42, "edit posts", None).await?);
    // True through Ada's direct grant.
    assert!(permissions.can("user", 42, "delete posts", None).await?);
    // A permission nobody granted her is false, not an error.
    assert!(!permissions.can("user", 7, "edit posts", None).await?);

    Ok(())
}
```

`permissions.has(...)` is the same check under the `has_*` name the rest of the family uses.

### Role checks

Role checks live on `Roles`, because role membership is the thing being asked about:

```rust
use laravel::resolve;
use rupirate::permission::Roles;

async fn role_checks() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;

    assert!(roles.has("user", 42, "editor", None).await?);
    assert!(!roles.has("user", 42, "admin", None).await?);

    Ok(())
}
```

Prefer permission checks in your code where you can. A role check ties the code to one role name, while a permission check keeps working when you regroup permissions into different roles.

### Any and all

`has_any` returns `true` when the model holds at least one of the listed names. `has_all` returns `true` only when the model holds every one. Both classes have both:

```rust
use laravel::resolve;
use rupirate::permission::{Permissions, Roles};

async fn any_and_all() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;
    let permissions = resolve::<Permissions>().await?;

    assert!(roles.has_any("user", 42, &["admin", "editor"], None).await?);
    assert!(!roles.has_all("user", 42, &["admin", "editor"], None).await?);

    assert!(
        permissions
            .has_any("user", 42, &["edit posts", "delete posts"], None)
            .await?
    );
    assert!(
        permissions
            .has_all("user", 42, &["edit posts", "publish posts"], None)
            .await?
    );

    Ok(())
}
```

An empty list returns `false` for both, on both classes. A check with nothing to check must never pass, so a route guarded by a dynamically built list stays guarded when that list comes back empty.

### Direct permissions

`permissions.has_direct` checks only permissions granted directly to the model. It ignores permissions inherited through roles:

```rust
use laravel::resolve;
use rupirate::permission::Permissions;

async fn direct_checks() -> laravel::Result<()> {
    let permissions = resolve::<Permissions>().await?;

    // Ada holds delete posts directly.
    assert!(permissions.has_direct("user", 42, "delete posts", None).await?);
    // She holds edit posts only through the editor role.
    assert!(!permissions.has_direct("user", 42, "edit posts", None).await?);

    Ok(())
}
```

Use it when the distinction matters, for example when you want to know whether a permission was granted personally rather than inherited.

### Listing what a model holds

`of_model` on each class lists what a model holds, and `direct_of_model` lists only the direct permissions. All three return rows ordered by name:

```rust
use laravel::resolve;
use rupirate::permission::{Permissions, Roles};

async fn listing() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;
    let permissions = resolve::<Permissions>().await?;

    let held_roles = roles.of_model("user", 42, None).await?;
    assert_eq!(held_roles.len(), 1);
    assert_eq!(held_roles[0].name, "editor");

    // Direct plus inherited: all three blog permissions.
    let granted = permissions.of_model("user", 42, None).await?;
    assert_eq!(granted.len(), 3);

    // Direct only.
    let direct = permissions.direct_of_model("user", 42, None).await?;
    assert_eq!(direct.len(), 1);
    assert_eq!(direct[0].name, "delete posts");

    Ok(())
}
```

### Guards

Every role and permission belongs to a guard, and every call is scoped to one guard. Pass the guard name to work under a guard other than the default:

```rust
use laravel::resolve;
use rupirate::permission::{Permissions, Roles};

async fn guards() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;
    let permissions = resolve::<Permissions>().await?;

    // A separate admin role for the api guard.
    roles.create("admin", Some("api")).await?;
    permissions.create("edit posts", Some("api")).await?;
    roles.assign_permission("admin", "edit posts", Some("api")).await?;
    roles.give("user", 42, "admin", Some("api")).await?;

    assert!(permissions.can("user", 42, "edit posts", Some("api")).await?);
    assert!(roles.has("user", 42, "admin", Some("api")).await?);
    // The web guard is untouched: Ada is still only an editor there.
    assert!(!roles.has("user", 42, "admin", None).await?);

    Ok(())
}
```

A role and a permission attach only within one guard, because `assign_permission` resolves both names under the guard you pass. There is no cross-guard grant to clean up later.

## Middleware

You guard routes with `RequireRole`, `RequirePermission`, or `RequireRoleOrPermission`, from `src/middleware.rs`, instead of checking `can` in every handler. Attach them after the authentication middleware, so guests never reach them. A guest that does reach them gets a `403`, not a login redirect: the redirect is the authentication middleware's job.

The middleware resolves the logged-in user through the framework's auth, so your user type must be registered with a guard (the session guard, or a request guard). Its id may be an integer or a string id.

### RequireRole and RequirePermission

`RequireRole` passes when the user holds the role. `RequirePermission` passes when the user holds the permission:

```rust
use laravel::auth::Authenticate;
use laravel::Application;
use rupirate::permission::{PermissionServiceProvider, RequirePermission, RequireRole};

use crate::models::User;

async fn admin() -> &'static str {
    "admin"
}

async fn store_post() -> &'static str {
    "stored"
}

fn build_app() -> Application {
    Application::configure()
        .with_providers(|providers| {
            providers.add(PermissionServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route
                    .middleware(Authenticate)
                    .middleware(RequireRole::<User>::new(["admin"]))
                    .group(|route| {
                        route.get("/admin", admin);
                    });
                route
                    .middleware(Authenticate)
                    .middleware(RequirePermission::<User>::new(["edit posts"]))
                    .group(|route| {
                        route.post("/posts", store_post);
                    });
            });
        })
        .create()
}
```

Ada reaches `POST /posts`, because her editor role carries `edit posts`. She does not reach `GET /admin`, because she is not an admin. A denied request is a `403` and is logged. A database error fails closed with a `500`, never a pass. An empty list denies everything: if a route needs no check, do not attach the middleware.

### RequireRoleOrPermission

`RequireRoleOrPermission` passes when the user holds any listed name as a role or as a permission. A name that is both a role and a permission passes on either:

```rust
use laravel::auth::Authenticate;
use laravel::Application;
use rupirate::permission::{PermissionServiceProvider, RequireRoleOrPermission};

use crate::models::User;

async fn dashboard() -> &'static str {
    "dashboard"
}

fn build_app() -> Application {
    Application::configure()
        .with_providers(|providers| {
            providers.add(PermissionServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route
                    .middleware(Authenticate)
                    .middleware(RequireRoleOrPermission::<User>::new([
                        "admin",
                        "edit posts",
                    ]))
                    .group(|route| {
                        route.get("/dashboard", dashboard);
                    });
            });
        })
        .create()
}
```

Ada reaches the dashboard through her `edit posts` permission, and an admin reaches it through the `admin` role.

### Middleware options

All three middleware take the same options:

| Option | Default | Effect |
|---|---|---|
| `new(["a", "b"])` | | Pass when the user holds any one of the listed names. An empty list denies everything. |
| `.all()` | off | Require every listed name instead of any one. For `RequireRoleOrPermission`, each name must pass as a role or as a permission. |
| `.model_type("team")` | `"user"` | The model type the logged-in user is stored as. |
| `.guard("api")` | the default guard | The guard to check under. |

```rust
use rupirate::permission::{RequirePermission, RequireRole};

use crate::models::User;

// Both roles required.
let both = RequireRole::<User>::new(["admin", "editor"]).all();

// Checked under the api guard.
let api = RequirePermission::<User>::new(["edit posts"]).guard("api");
```

## Wildcard Permissions

Set `PERMISSION_ENABLE_WILDCARD=true` to turn on wildcard matching on permission checks. The matching lives in `src/wildcard.rs`. A granted permission name becomes a pattern: parts are separated by dots, subparts by commas, and `*` means all, not any.

```rust
use laravel::resolve;
use rupirate::permission::Permissions;

async fn wildcards() -> laravel::Result<()> {
    let permissions = resolve::<Permissions>().await?;

    permissions.create("posts.*", None).await?;
    permissions.give("user", 42, "posts.*", None).await?;

    // All of these are now true.
    assert!(permissions.can("user", 42, "posts.create", None).await?);
    assert!(permissions.can("user", 42, "posts.edit", None).await?);
    assert!(permissions.can("user", 42, "posts.delete", None).await?);

    // A different resource is not covered, and posts.* covers things
    // under posts, not the bare name itself.
    assert!(!permissions.can("user", 42, "comments.create", None).await?);
    assert!(!permissions.can("user", 42, "posts", None).await?);

    Ok(())
}
```

The pattern forms are:

| Granted | Matches | Does not match |
|---|---|---|
| `posts.*` | `posts.create`, `posts.edit`, anything under `posts` | `posts`, `comments.create` |
| `*.create` | `posts.create`, `users.create` | `posts.edit` |
| `posts.create,edit` | `posts.create`, `posts.edit` | `posts.delete` |
| `posts,users.create,update,view` | those three actions on both resources | `users.delete` |
| `posts` | `posts`, and everything below it, such as `posts.create` | `comments.create` |
| `*` | everything | |

A granted permission implies everything below it, so granting `posts` also implies `posts.create`. Wildcards apply in `can`, `has`, `has_any`, `has_all`, `has_direct`, and the middleware. Roles never match by wildcard.

Wildcards are off by default, so checks are exact name matches unless you opt in. A granted permission with an empty part, for example `posts..create` or `posts.`, is malformed, and the check errors instead of matching silently. The matcher is also available on its own as `wildcard_implies(&granted_names, wanted)`.

**Warning:** Wildcards make grants broader than their names suggest. Granting `posts.*` grants every current and future action under `posts`, including actions you add later. Grant narrow patterns, and review what each wildcard covers.

## Teams

Set `PERMISSION_ENABLE_TEAMS=true` to scope roles and assignments per team. The team context lives in `src/teams.rs`. Teams are off by default, and with teams off the team is ignored and every row is global.

When teams are on, every assignment belongs to the team active in the current request. The active team lives in the framework's per-request context, so it never leaks between requests: each request, console command, and job starts without one. The service reads it on every call, so switching teams mid-request takes effect immediately.

### Setting the team

You set the team with the `SetTeam` middleware, attached before the role or permission middleware so the checks see the team. It reads the team id from the session, from a request header, or from a fixed id:

```rust
use laravel::auth::Authenticate;
use laravel::Application;
use rupirate::permission::{PermissionServiceProvider, RequireRole, SetTeam};

use crate::models::User;

async fn admin() -> &'static str {
    "admin"
}

fn build_app() -> Application {
    Application::configure()
        .with_providers(|providers| {
            providers.add(PermissionServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                // From a request header, for example X-Team-Id: 1.
                route
                    .middleware(SetTeam::from_header("X-Team-Id"))
                    .middleware(Authenticate)
                    .middleware(RequireRole::<User>::new(["admin"]))
                    .group(|route| {
                        route.get("/admin", admin);
                    });
                // From the session, where login stored the team id.
                route
                    .middleware(SetTeam::from_session("team_id"))
                    .middleware(Authenticate)
                    .middleware(RequireRole::<User>::new(["admin"]))
                    .group(|route| {
                        route.get("/team-admin", admin);
                    });
                // A fixed team, for a route that only serves one team.
                route
                    .middleware(SetTeam::fixed(1))
                    .middleware(Authenticate)
                    .middleware(RequireRole::<User>::new(["admin"]))
                    .group(|route| {
                        route.get("/first-team-admin", admin);
                    });
            });
        })
        .create()
}
```

A request where the source yields no team id (no session value, no header, an unparsable header) keeps whatever team was already set, usually none, so checks see only the global scope. An unparsable header value is logged and ignored. `SetTeam` never fails a request on its own: if a route requires a team, enforce that in your app.

In service code, the same context is available on either class, or through the free functions:

```rust
use laravel::resolve;
use rupirate::permission::{clear_permissions_team_id, get_permissions_team_id, set_permissions_team_id, Roles};

async fn team_in_code() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;

    roles.set_team_id(1);
    assert_eq!(roles.current_team_id(), Some(1));
    assert_eq!(get_permissions_team_id(), Some(1));

    roles.clear_team_id();
    assert_eq!(roles.current_team_id(), None);

    set_permissions_team_id(2);
    clear_permissions_team_id();

    Ok(())
}
```

### Team roles and assignments

A role created while a team is active belongs to that team. `roles.create` uses the active team, and `roles.create_in_team` takes an explicit `Option<i64>`, where `None` is a global role:

```rust
use laravel::resolve;
use rupirate::permission::Roles;

async fn team_roles() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;

    roles.set_team_id(1);
    let team_editor = roles.create("editor", None).await?; // team 1 role
    assert_eq!(team_editor.team_id, Some(1));

    let viewer = roles.create_in_team("viewer", None, Some(2)).await?; // team 2 role
    assert_eq!(viewer.team_id, Some(2));

    let admin = roles.create_in_team("admin", None, None).await?; // global role
    assert_eq!(admin.team_id, None);

    roles.clear_team_id();
    Ok(())
}
```

The same role name can exist as a global role and as a team role, and on different teams. The unique index is `(team_id, name, guard_name)`. A global role can be assigned in any team. A team role is visible only in its team. `roles.find` prefers the active team's role over the global role with the same name, and falls back to the global role when the team has none.

An assignment is scoped to the team it was made in, and the pivot team is an exact match. A role assigned in team 1 is visible only in team 1. A role assigned with no team set is visible only when no team is set. It does not apply across teams:

```rust
use laravel::resolve;
use rupirate::permission::Roles;

async fn team_assignments() -> laravel::Result<()> {
    let roles = resolve::<Roles>().await?;

    // The global admin role, assigned to Ada in team 1 only.
    roles.set_team_id(1);
    roles.give("user", 42, "admin", None).await?;
    assert!(roles.has("user", 42, "admin", None).await?);

    // In team 2, and in the global scope, she does not hold it.
    roles.set_team_id(2);
    assert!(!roles.has("user", 42, "admin", None).await?);
    roles.clear_team_id();
    assert!(!roles.has("user", 42, "admin", None).await?);

    Ok(())
}
```

**Warning:** A global assignment does not apply across teams. To give a user a role in a team, assign it in that team. A forgotten team set can never silently grant access in every team.

`roles.sync` and `permissions.sync` only touch the active team's rows. `roles.delete` removes only the role `roles.find` resolves: the active team's role when one exists, else the global role. The `permission:show` command prints the team of each role when teams are enabled.

## Caching

Permission lookups are cached in the framework's shared cache store, the store `CACHE_STORE` names, keyed per model, guard, and team. A cached list for one team is never served to another.

A revoke on one instance is visible to every other instance sharing the store. Every write bumps a shared generation counter, and a cached entry is only trusted while the generation it was stored under still matches, so a role-level write invalidates every entry without enumerating keys. A cached entry also expires after `PERMISSION_CACHE_TTL_SECONDS` (default 3600, one hour), so a stale entry cannot survive an invalidation that was missed. The generation counter lives 30 days. If it expires or is evicted, it is re-initialized to a fresh value no stored entry can carry, so every entry becomes a miss: a re-query, never a stale read, and a lost counter cannot resurrect a revoked grant.

The store must be shared and durable for this to work. Set `CACHE_STORE=database` (the default store for apps that run the framework's cache tables migration, which creates the `cache` and `cache_locks` tables) or `redis`. With the default `memory` store the cache is per-process, and a revoke on one instance does not reach the others. The package logs a warning once per process when it sees `memory` or `discard`.

A cache failure never fails a check. The database is queried instead, and the entry is simply not stored.

After out-of-band database changes, clear the cached permissions yourself:

```rust
use laravel::resolve;
use rupirate::permission::Permissions;

async fn clear_the_cache() {
    let permissions = resolve::<Permissions>().await.unwrap();
    permissions.forget_cached().await;
}
```

`forget_cached` bumps the shared generation, so every stored entry becomes a miss on its next read, on every instance sharing the store. It never flushes the whole cache store, so other data in the store is untouched. The `permission:cache-reset` command does the same from the console.

## Logging

Creates, grants, revokes, syncs, and deletes are logged at info level through the `log` facade, with the model type and id, the action, and the role or permission name. Enable a logger in your app to see them:

```text
permission: role `editor` given to user 42 (guard `web`)
permission: permission `delete posts` given to user 42 (guard `web`)
permission: role `editor` revoked from user 42 (guard `web`)
permission: roles synced for user 42 (guard `web`): admin
```

A middleware denial is logged at warn level, with the model and the names that were required. A `can` check returning `false` is not logged: it is a read, not an event. No secrets are ever logged.

## Commands

The commands live in `src/commands.rs` and are registered by the provider.

| Command | What it does |
|---|---|
| `permission:create-role <name> [--guard <guard>]` | Create a role. |
| `permission:create-permission <name> [--guard <guard>]` | Create a permission. |
| `permission:show` | List all roles and permissions, with their guards, and their team when teams are enabled. |
| `permission:cache-reset` | Clear the cached permissions on every instance sharing the store. |

```bash
cargo run -- permission:create-role editor
# Created role 'editor' (id 1).

cargo run -- permission:create-permission "edit posts"
# Created permission 'edit posts' (id 1).

cargo run -- permission:show
# Roles:
#   admin (guard: web)
#   editor (guard: web)
# Permissions:
#   delete posts (guard: web)
#   edit posts (guard: web)
#   publish posts (guard: web)

cargo run -- permission:cache-reset
# Permission cache cleared.
```

## Configuration

The config struct lives in `src/config.rs`. Every setting is an env var, read when the provider's config hook runs:

| Env var | Default | Effect |
|---|---|---|
| `PERMISSION_DEFAULT_GUARD` | `web` | Guard used when a call passes `None`. |
| `PERMISSION_CREATE_ON_ASSIGN` | `false` | When `true`, `Roles::give`, `Permissions::give`, and `Roles::assign_permission` create the named role or permission if it is missing. When `false`, a missing name errors. |
| `PERMISSION_ENABLE_WILDCARD` | `false` | When `true`, permission checks use wildcard matching. When `false`, checks are exact name matches. |
| `PERMISSION_ENABLE_TEAMS` | `false` | When `true`, roles and assignments are scoped per team. When `false`, the team is ignored and every row is global. |
| `PERMISSION_CACHE_TTL_SECONDS` | `3600` | How long a cached permission list lives in the shared cache store, in seconds. A revoke still clears it immediately. |

### Building the classes in code

You can also build each class in code instead of resolving it from the container. Both classes take the same builders, because both wrap the same config. Build both the same way, so they agree:

```rust
use std::time::Duration;

use rupirate::permission::{Permissions, Roles};

fn build_in_code() {
    let roles = Roles::new("web").with_teams(true);
    let permissions = Permissions::new("web")
        .with_wildcard(true)
        .with_teams(true)
        .with_cache_ttl(Duration::from_secs(600));

    assert!(roles.teams_enabled());
    assert!(permissions.wildcard_enabled());
    assert_eq!(permissions.default_guard(), "web");
}
```

| Builder | Effect |
|---|---|
| `Roles::new(guard)` / `Permissions::new(guard)` | Build with a default guard and every other setting at its default. |
| `with_options(guard, create_on_assign)` | Build with a default guard and the create-on-assign flag together. |
| `with_wildcard(bool)` | Turn wildcard matching on or off. |
| `with_teams(bool)` | Turn team scoping on or off. |
| `with_cache_ttl(Duration)` | Set how long a cached permission list lives. Default one hour. |
| `from_config(&PermissionConfig)` | Build from package config. This is how the provider registers the singletons. |

`wildcard_enabled()`, `teams_enabled()`, and `default_guard()` read the settings back on either class.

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

Resolve the new class next to the old one: `let roles = resolve::<Roles>().await?;`. The provider registers both as singletons. New in 0.5.0: `roles.permissions_of`, which lists what a role holds, and `permissions.direct_of_model`, which lists a model's direct permissions only.

## API Reference

Every method below is async and returns `laravel::Result<...>`, except the builders, the setting readers, the team context methods, and `forget_cached`. Model ids accept an integer or a string. The guard argument is `Option<&str>` everywhere except `find`, which takes `&str`.

### Roles

| Method | Returns | What it does |
|---|---|---|
| `create(name, guard)` | `Role` | Create a role, or return the existing one with the same name and guard. With teams on, the role belongs to the active team. |
| `create_in_team(name, guard, team_id)` | `Role` | Create a role for one team. `None` is a global role. |
| `delete(name, guard)` | `bool` | Delete a role and its pivot rows. Returns whether a row was deleted. |
| `find(name, guard)` | `Option<Role>` | The role with this name and guard, preferring the active team's role. |
| `all()` | `Vec<Role>` | Every role, all guards, ordered by name. |
| `assign_permission(role, permission, guard)` | `()` | Attach a permission to a role. Both are resolved under the same guard. |
| `revoke_permission(role, permission, guard)` | `()` | Remove a permission from a role. |
| `permissions_of(role, guard)` | `Vec<Permission>` | The permissions attached to a role, ordered by name. Errors when the role does not exist. |
| `give(model_type, model_id, role, guard)` | `()` | Give a role to a model. Giving it twice is a no-op. |
| `revoke(model_type, model_id, role, guard)` | `()` | Remove a role from a model. |
| `sync(model_type, model_id, roles, guard)` | `()` | Replace a model's roles with exactly this set, in one transaction. |
| `of_model(model_type, model_id, guard)` | `Vec<Role>` | The roles assigned to the model, ordered by name. |
| `has(model_type, model_id, role, guard)` | `bool` | Whether the model holds the role. |
| `has_any(model_type, model_id, roles, guard)` | `bool` | Whether the model holds at least one of the roles. An empty list is `false`. |
| `has_all(model_type, model_id, roles, guard)` | `bool` | Whether the model holds every role. An empty list is `false`. |
| `set_team_id(id)` / `clear_team_id()` / `current_team_id()` | | The active team for the current request. |

### Permissions

| Method | Returns | What it does |
|---|---|---|
| `create(name, guard)` | `Permission` | Create a permission, or return the existing one with the same name and guard. |
| `delete(name, guard)` | `bool` | Delete a permission and its pivot rows. Returns whether a row was deleted. |
| `find(name, guard)` | `Option<Permission>` | The permission with this name and guard, if one exists. |
| `all()` | `Vec<Permission>` | Every permission, all guards, ordered by name. |
| `give(model_type, model_id, permission, guard)` | `()` | Give a permission directly to a model. Giving it twice is a no-op. |
| `revoke(model_type, model_id, permission, guard)` | `()` | Remove a direct permission from a model. |
| `sync(model_type, model_id, permissions, guard)` | `()` | Replace a model's direct permissions with exactly this set, in one transaction. |
| `of_model(model_type, model_id, guard)` | `Vec<Permission>` | The model's permissions, direct plus inherited through roles, ordered by name. |
| `direct_of_model(model_type, model_id, guard)` | `Vec<Permission>` | The model's direct permissions only, ordered by name. |
| `can(model_type, model_id, permission, guard)` | `bool` | Whether the model holds the permission, directly or through a role. |
| `has(model_type, model_id, permission, guard)` | `bool` | The same check as `can`. |
| `has_any(model_type, model_id, permissions, guard)` | `bool` | Whether the model holds at least one of the permissions. An empty list is `false`. |
| `has_all(model_type, model_id, permissions, guard)` | `bool` | Whether the model holds every permission. An empty list is `false`. |
| `has_direct(model_type, model_id, permission, guard)` | `bool` | Whether the model holds the permission directly, ignoring roles. |
| `forget_cached()` | | Clear the cached permissions on every instance sharing the store. |
| `set_team_id(id)` / `clear_team_id()` / `current_team_id()` | | The active team for the current request. |

### Role and Permission

`Role` lives in `src/roles.rs` and `Permission` in `src/permissions.rs`. Both are plain rows you can serialize:

| Field | Type | Notes |
|---|---|---|
| `id` | `i64` | Primary key. |
| `name` | `String` | The trimmed name. |
| `guard_name` | `String` | The guard the row belongs to. |
| `team_id` | `Option<i64>` | `Role` only. `None` is a global role. Always `None` when teams are off. |
| `created_at` / `updated_at` | `Timestamp` | Row timestamps. |

## Limitations

- The migrations and the full test suite are verified on SQLite and on live Postgres 16, including a fresh install and an upgrade from the pre-uuid schema with rows preserved. MySQL runs the same schema-builder calls but has not been run live.
- The shared cache is verified on the `database` store in the test suite and on a live Redis 7.0 server, where direct and role-level revokes on one instance were visible to a second instance through the shared store. The cross-instance proof is two instances sharing one store in a test, which is the same store mechanism real instances share. No live multi-instance deployment run has been done.
- With the per-process `memory` or `discard` cache store, a revoke on one instance does not reach the others. Use a shared, durable store in production.
- The two model pivot tables have no composite primary key. The key cannot hold the nullable `model_uuid` column, and it blocked the same role in two teams. The service checks for an existing row before inserting, so a duplicate only appears when two requests assign the same role at the same instant. A duplicate row is harmless: checks are set-based, reads dedupe by id, and sync and revoke delete every matching row.
- There is no audit trail of who granted or revoked what. Creates, grants, revokes, syncs, and deletes are logged, and that log is the record.
- The package has not run in a production app yet. It is tested, not battle-tested.
- There is no typed validation error. Invalid input (a malformed name, guard, or team id, for example) and database failures surface as the framework's generic error, so a handler that propagates one with `?` answers `500`, never a `422`. Validate user input in your handler first when you need a `422`; the middleware's own answers stay `403` for a denied check and `500` for a database error, never a pass.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-permission/LICENSE).
