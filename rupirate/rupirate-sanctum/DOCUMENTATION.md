# rupirate-sanctum

- [Introduction](#introduction)
- [Installation](#installation)
  - [Migrations](#migrations)
- [Getting Started](#getting-started)
- [Personal Access Tokens](#personal-access-tokens)
  - [What a token is](#what-a-token-is)
  - [Creating tokens](#creating-tokens)
  - [The current token](#the-current-token)
  - [Finding a token](#finding-a-token)
  - [Listing and revoking tokens](#listing-and-revoking-tokens)
- [The Guard](#the-guard)
- [Abilities and Middleware](#abilities-and-middleware)
  - [Checking abilities in code](#checking-abilities-in-code)
- [Expiry](#expiry)
- [SPA Cookie Authentication](#spa-cookie-authentication)
  - [Stateful domains](#stateful-domains)
  - [The csrf-cookie endpoint](#the-csrf-cookie-endpoint)
  - [The CSRF check](#the-csrf-check)
  - [The transient token](#the-transient-token)
- [Events](#events)
- [Token Hooks](#token-hooks)
- [Testing with acting_as](#testing-with-acting_as)
- [Pruning Expired Tokens](#pruning-expired-tokens)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Sanctum methods](#sanctum-methods)
  - [Guard and middleware](#guard-and-middleware)
  - [PersonalAccessToken](#personalaccesstoken)
  - [NewAccessToken](#newaccesstoken)
  - [Commands](#commands)
- [Troubleshooting](#troubleshooting)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Sanctum gives your Laravel Rust application two ways to authenticate API requests. The first is personal access tokens: a user creates a token, usually from a settings page, and then calls your API with that token instead of signing in each time. The second is cookie authentication for your own first-party single-page app, which signs in through the normal session login and calls the API with the session cookie.

The core pieces are:

- The **`Sanctum` service** (`src/sanctum.rs`) creates, finds, lists, revokes, and prunes tokens. It also carries the test helpers and the token hooks.
- The **guard**, `SanctumGuard<User>` (`src/guard.rs`), authenticates each request. It tries a test's `acting_as` first, then a first-party session, then the bearer token.
- The **abilities middleware**, `CheckAbilities` and `CheckAbility` (`src/middleware.rs`), checks what the current token may do. `EnsureFrontendRequestsAreStateful` in the same file starts the session for first-party SPA requests.
- The **token model**, `PersonalAccessToken` (`src/models.rs`), is the stored row. Only the hash of the token secret is stored, so a leaked database never reveals a usable token.

This guide uses one example throughout: a notes API. Its user is Ada, with id `42`. Ada creates a token named `laptop` with the abilities `notes:read` and `notes:write`, then calls the API with it. Swap in your own names and ids. The flow stays the same.

```mermaid
sequenceDiagram
    participant Client
    participant Guard as SanctumGuard
    participant Sanctum
    participant DB as personal_access_tokens
    participant Handler
    Client->>Guard: GET /api/notes, Authorization: Bearer 7|secret
    Guard->>Sanctum: find_token("7|secret")
    Sanctum->>DB: load row 7, compare SHA-256 hash
    DB-->>Sanctum: token row
    Sanctum-->>Guard: token, last_used_at refreshed
    Guard->>Handler: authenticated user, token id in context
    Handler-->>Client: 200, Ada's notes
```

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["sanctum"] }
```

```bash
cargo add rupirate --features sanctum
```

Or install the crate directly:

```toml
[dependencies]
rupirate-sanctum = "0.5.1"
```

Examples use the facade paths (`rupirate::sanctum::`). If you installed the crate directly, use `rupirate_sanctum::` instead.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::sanctum::SanctumServiceProvider);
});
```

The provider registers the `Sanctum` service as a singleton, the `sanctum:prune-expired` command, the `personal_access_tokens` migrations, and, when `SANCTUM_ROUTES` is on (the default), the `GET /{prefix}/csrf-cookie` endpoint for SPAs. The guard is per user type, so your application registers it as a service itself. See [The Guard](#the-guard).

There is no config file to publish or write. Every setting comes from an environment variable and has a default. See [Configuration](#configuration).

### Migrations

Run your application's `migrate` command once after registering the provider. The package ships two migration files:

| File | What it does |
|---|---|
| `database/migrations/2026_12_02_000000_create_personal_access_tokens_table.rs` | Creates the `personal_access_tokens` table. |
| `database/migrations/2026_12_04_000001_add_personal_access_token_indexes.rs` | Adds the index on `(tokenable_type, tokenable_id)` and the index on `expires_at`. |

The table columns are `id`, `tokenable_type`, `tokenable_id`, `name`, `token` (unique), `abilities`, `last_used_at`, `expires_at`, `created_at`, and `updated_at`. The framework's migrations are forward only, so there is no down migration.

## Getting Started

This section builds the notes API in one pass. Ada signs in, creates a token, and calls the API with it.

First, the `User` model. Sanctum works with model users, so the model carries the framework's `Authenticatable` derive:

```rust
use laravel::auth::{Authenticatable, RememberToken};
use laravel::hash::PasswordHash;
use laravel::model::model;
use laravel::time::Timestamp;

#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: i64,
    pub email: String,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
```

Next, register the provider and the guard, and protect the notes routes. The provider cannot register the guard for you, because it cannot know which model is your user. The order of the middleware matters: the guard first, then the abilities check. The guard stashes the token id in the request context, and the abilities middleware reads it back.

```rust
use laravel::Application;
use laravel::auth::{Authenticate, Authenticated};
use laravel::http::Json;
use rupirate::sanctum::{CheckAbilities, SanctumGuard};
use serde_json::json;

async fn me(Authenticated(user): Authenticated<User>) -> Json<serde_json::Value> {
    Json(json!({ "id": user.id, "email": user.email }))
}

async fn list_notes(Authenticated(user): Authenticated<User>) -> String {
    format!("notes for {}", user.email)
}

async fn store_note(Authenticated(user): Authenticated<User>) -> String {
    format!("note stored for {}", user.email)
}

Application::configure()
    .with_providers(|providers| {
        providers.add(rupirate::sanctum::SanctumServiceProvider);
    })
    .with_services(|services| {
        services.singleton(|_| async move {
            Ok(SanctumGuard::<User>::new())
        });
    })
    .with_routing(|routing, _| {
        routing.api(|route| {
            route
                .middleware(Authenticate::via::<SanctumGuard<User>>())
                .group(|route| {
                    route.get("/me", me);
                    route
                        .middleware(CheckAbilities::new(["notes:read"]))
                        .group(|route| {
                            route.get("/notes", list_notes);
                        });
                    route
                        .middleware(CheckAbilities::new(["notes:write"]))
                        .group(|route| {
                            route.post("/notes", store_note);
                        });
                });
        });
    });
```

Now create a token. This handler runs for a signed-in user, so Ada is already authenticated when it runs. It makes the token and returns the plaintext. This is the only time the plaintext exists:

```rust
use laravel::auth::Authenticated;
use laravel::container::Inject;
use laravel::http::Json;
use rupirate::sanctum::Sanctum;
use serde_json::json;

pub async fn create_token(
    sanctum: Inject<Sanctum>,
    Authenticated(user): Authenticated<User>,
) -> laravel::Result<Json<serde_json::Value>> {
    let created = sanctum
        .create_token(&user, "laptop", &["notes:read", "notes:write"], None)
        .await?;
    Ok(Json(json!({ "token": created.plain_text_token })))
}
```

Show the plaintext to Ada now, and tell her to store it somewhere safe. It cannot be recovered later. If she loses it, revoke the token and make a new one.

Ada calls the API with the token in the `Authorization` header:

```shell
curl -H "Authorization: Bearer 7|aB3dE5fG7hJ9kL2mN4pQ6rS8tU0vW1xY3zA5bC7dE9fG0hJ2" \
  http://localhost:8000/api/me
```

The response is the user:

```json
{ "id": 42, "email": "ada@example.com" }
```

A request with no token, or a token the guard cannot authenticate, gets a 401. A request whose token lacks the ability the route demands gets a 403. A token with `["*"]` grants every ability.

**Note:** Put the abilities middleware after the guard. Placed before the guard, it sees no token, and every request gets a 403, even with a valid token.

## Personal Access Tokens

### What a token is

A token's plaintext is `{id}|{secret}`. The id is the token's row id in the `personal_access_tokens` table. The secret is the configured prefix, 40 random alphanumeric characters, and an 8-character crc32b checksum. With the default empty prefix, the secret is 48 characters. The checksum is not a secret and is not verified on lookup. It only helps a human spot a truncated or mistyped token. The checksum code lives in `src/crc.rs`.

The database stores only the SHA-256 hash of the secret, never the plaintext. A leaked database never reveals a usable token, because the hash cannot be turned back into the secret, and guessing a 40-character random secret is infeasible. The lookup hashes whatever secret is presented, so a token whose secret has no checksum still authenticates.

The row also stores who the token belongs to, a human name, the abilities as a JSON array, and two timestamps. The owner is stored as a type and an id: `tokenable_type` is the model's full module path, for example `app::models::User`, and `tokenable_id` is the user's id, serialized the way the framework's session stores ids. `last_used_at` records when the token last authenticated a request. `expires_at` records when the token stops working, or it is empty when the token never expires. The token model lives in `src/models.rs`.

### Creating tokens

Create a token with `Sanctum::create_token`. The service lives in `src/sanctum.rs`. Resolve it from the container, or take it as an `Inject<Sanctum>` in a handler, as in [Getting Started](#getting-started):

```rust
use rupirate::sanctum::Sanctum;

let sanctum = app.resolve::<Sanctum>().await;
let created = sanctum
    .create_token(&user, "laptop", &["notes:read", "notes:write"], None)
    .await?;
// Show created.plain_text_token now, for example
// "7|aB3dE5fG7hJ9kL2mN4pQ6rS8tU0vW1xY3zA5bC7dE9fG0hJ2".
// It cannot be recovered later.
```

The arguments, in order, are:

| Argument | What it is |
|---|---|
| `user` | The user the token belongs to. Any model that implements `Authenticatable`. |
| `name` | A human name for the token, like `laptop` or `ci-deploy`. At most 255 characters. |
| `abilities` | The abilities the token grants, like `["notes:read", "notes:write"]`. Use `["*"]` for every ability. At most 100 abilities, each at most 255 characters and never empty. |
| `expires_at` | An explicit expiry for this one token, as a `Timestamp`. Pass `None` to use the configured default, or no expiry when the default is `0`. |

The call returns a `NewAccessToken` with two fields: `token`, the stored row, and `plain_text_token`, the `{id}|{secret}` string.

Abilities are stored verbatim. They are exact, case-sensitive strings, so `"read"`, `"Read"`, and `"read "` are three different abilities. Never pass user input through as abilities.

The call fails with a clear error when the inputs break the caps, or when a configured expiry is out of range. The expiry math is checked end to end, so a bad value fails the call instead of panicking the request.

When a token is created, an info log line records the token id, the user type, the user id, and the name. No log line ever carries a token or secret value.

### The current token

Inside a request the guard authenticated, `current_token()` returns the token that authenticated it. Use it when a handler needs the token itself, for example to show which token made the call, or to check an ability the route did not demand:

```rust
use laravel::container::Inject;
use laravel::http::Json;
use rupirate::sanctum::Sanctum;
use serde_json::json;

pub async fn token_info(
    sanctum: Inject<Sanctum>,
) -> laravel::Result<Json<serde_json::Value>> {
    let token = sanctum.current_token().await?;
    Ok(Json(json!({
        "id": token.as_ref().map(|token| token.id),
        "name": token.as_ref().map(|token| token.name.clone()),
        "abilities": token.as_ref().map(|token| token.abilities_list()),
        "is_transient": token.as_ref().map(|token| token.is_transient()),
    })))
}
```

For a session-authenticated SPA request, or a test's `acting_as`, the current token is the transient token described in [The transient token](#the-transient-token). `current_token()` re-checks expiry on every call, so a handler is never handed a token that expired after the request started. `Sanctum::current_token_id()` returns just the id from the request context, where `0` means a transient token.

### Finding a token

`find_token` looks a token up by its plaintext. It returns `None` when the id is unknown, the secret does not match, or the token has expired. A found token's `last_used_at` is refreshed, unless the refresh config is off. Use it when building your own guard, or when checking a token outside a request:

```rust
use rupirate::sanctum::Sanctum;

let sanctum = app.resolve::<Sanctum>().await;
let found = sanctum
    .find_token("7|aB3dE5fG7hJ9kL2mN4pQ6rS8tU0vW1xY3zA5bC7dE9fG0hJ2")
    .await?;
match found {
    Some(token) => println!("token {} ({}) is valid", token.id, token.name),
    None => println!("the token is unknown, wrong, or expired"),
}
```

**Note:** A plaintext longer than 256 characters plus the configured prefix length is rejected before hashing and before any database lookup. Send the full `{id}|{secret}` string, and nothing longer.

### Listing and revoking tokens

A token is revoked by deleting its row. Once the row is gone, the token stops working at once, because every authentication looks the row up. There is no cache to wait for. These methods live on the service in `src/sanctum.rs`.

When a token leaks, find it first. `list_tokens_for` returns a user's tokens, oldest first. The rows carry only the stored hash, never the plaintext, so they are safe to show to the user. Show the list on a settings page, let Ada pick the leaked token by its name and creation date, and revoke that one:

```rust
use rupirate::sanctum::Sanctum;

let sanctum = app.resolve::<Sanctum>().await;
let tokens = sanctum.list_tokens_for(&user).await?;
for token in &tokens {
    println!("{}: {} (created {})", token.id, token.name, token.created_at);
}

// Revoke the one token Ada picked, by id. The call is scoped to
// the user, so it cannot touch another user's token. It returns
// whether a token was revoked.
let revoked = sanctum.revoke_for_user(&user, tokens[0].id).await?;
println!("revoked: {revoked}");
```

Revoke one token when you already have the row:

```rust
sanctum.revoke(token).await?;
```

Revoking a transient token is a no-op. Nothing is stored, so there is nothing to delete.

Revoke every token belonging to a user, for example when they sign out everywhere or their account is compromised. The call returns how many tokens were revoked:

```rust
let count = sanctum.revoke_all_for(&user).await?;
println!("revoked {count} token(s)");
```

Tokens can be orphaned. The owner is stored as a type name plus an id, and the type name is the model's full module path. Two things orphan a token: the user is deleted while their tokens still exist, or the model moves to another module, so the stored type name no longer matches the model's current path. `revoke_all_for` then matches nothing for the old tokens. The escape hatch is `revoke_all_for_type`, which revokes by the stored type name and id directly:

```rust
let count = sanctum
    .revoke_all_for_type("app::models::User", "42")
    .await?;
println!("revoked {count} orphaned token(s)");
```

Prefer `revoke_all_for` when the user object still exists. Call it before deleting a user, so their tokens die with the account. Use `revoke_all_for_type` only for tokens already orphaned.

Every revocation is logged at info with the token id, so the audit trail shows what was taken back and when.

## The Guard

Protect a route with the guard. The guard lives in `src/guard.rs`. Register it as a service for your user model, then attach it to routes with `Authenticate::via`:

```rust
use laravel::Application;
use laravel::auth::{Authenticate, Authenticated};
use rupirate::sanctum::SanctumGuard;

async fn me(Authenticated(user): Authenticated<User>) -> String {
    user.email.clone()
}

Application::configure()
    .with_services(|services| {
        services.singleton(|_| async move {
            Ok(SanctumGuard::<User>::new())
        });
    })
    .with_routing(|routing, _| {
        routing.api(|route| {
            route
                .middleware(Authenticate::via::<SanctumGuard<User>>())
                .group(|route| {
                    route.get("/me", me);
                });
        });
    });
```

The guard authenticates in three ways, in this order:

1. **A test's `acting_as`.** When a test called `Sanctum::acting_as`, and the acting-as type matches this guard's user type, the user is loaded and a transient token with the given abilities is stashed. See [Testing with acting_as](#testing-with-acting_as).
2. **A first-party session.** Only when the request comes from a stateful domain, the guard loads the session user and stashes a transient token with `["*"]`. A request from anywhere else never consults the session, so a third-party site cannot ride a logged-in user's session. See [SPA Cookie Authentication](#spa-cookie-authentication).
3. **The bearer token.** The guard reads the `Authorization: Bearer {id}|{secret}` header, or the token a retrieval callback returns. It looks the token up, checks the secret against the stored hash in constant time, rejects expired tokens, and loads the owning user.

The guard only loads the user when the token belongs to the guard's user type. A token minted for `User` never authenticates as `Admin`, even when both are id `1`. The check runs before the token id is stashed and before the user id is parsed, so a cross-type token also cannot crash the request through a key type mismatch. There is no opt-out.

Inside a handler, the signed-in user is available as an `Authenticated<User>` extractor, the same as with session auth. A handler that takes `Authenticated<User>` only runs when the guard authenticated a user.

A request the guard cannot authenticate gets a 401. That covers a missing header, an unknown token id, a wrong secret, and an expired token. Each failure is logged as a warning with the token id and the reason, never the secret, so a leaked token being probed is detectable. A successful authentication logs at debug, so normal traffic stays quiet.

The guard loads the user with the model's own query, so it works for model users. Users stored some other way need their own guard built on `Sanctum::find_token`. See [Finding a token](#finding-a-token).

## Abilities and Middleware

Abilities say what a token may do. The middleware lives in `src/middleware.rs`. There are two middleware, one for "all of these" and one for "at least one of these". Both run after the guard.

`CheckAbilities` requires every listed ability. Ada's `laptop` token can read and write, so it passes both of these routes. A read-only token passes the first and gets a 403 on the second:

```rust
use laravel::auth::Authenticate;
use rupirate::sanctum::{CheckAbilities, SanctumGuard};

route
    .middleware(Authenticate::via::<SanctumGuard<User>>())
    .middleware(CheckAbilities::new(["notes:read"]))
    .group(|route| {
        route.get("/notes", list_notes);
    });

route
    .middleware(Authenticate::via::<SanctumGuard<User>>())
    .middleware(CheckAbilities::new(["notes:read", "notes:write"]))
    .group(|route| {
        route.post("/notes", store_note);
    });
```

`CheckAbility` requires at least one listed ability:

```rust
use laravel::auth::Authenticate;
use rupirate::sanctum::{CheckAbility, SanctumGuard};

route
    .middleware(Authenticate::via::<SanctumGuard<User>>())
    .middleware(CheckAbility::new(["notes:read", "notes:admin"]))
    .group(|route| {
        route.get("/notes", list_notes);
    });
```

Both take any list of strings. A token with `["*"]` grants everything. A request with no token, or a token missing an ability, gets a 403.

An empty ability list denies. `CheckAbilities::new([])` lets nothing through, and `CheckAbility` with an empty list also denies. If a route needs no ability check, do not attach the middleware at all.

### Checking abilities in code

You can also check abilities on the token row itself. The `PersonalAccessToken` model lives in `src/models.rs` and has `can`, `cant`, `can_all`, and `can_any`:

```rust
use laravel::container::Inject;
use rupirate::sanctum::Sanctum;

pub async fn delete_note(
    sanctum: Inject<Sanctum>,
) -> laravel::Result<&'static str> {
    let token = sanctum.current_token().await?;
    match token {
        Some(token) if token.can("notes:delete") => Ok("note deleted"),
        Some(token) if token.cant("notes:delete") => {
            Ok("this token may not delete notes")
        }
        _ => Ok("no token on this request"),
    }
}
```

`cant` is the inverse of `can`. `can` checks one ability, with `*` granting everything. `can_all` checks every ability in the list and is false for an empty list. `can_any` checks at least one. `abilities_list` parses the stored JSON array. When the stored JSON is corrupt, it logs a warning and yields no abilities, so a broken row fails closed instead of granting anything.

## Expiry

Tokens never expire by default. `SANCTUM_EXPIRATION` is `0`, which means no expiry. Set it to a number of minutes to give new tokens a lifetime:

```ini
SANCTUM_EXPIRATION=43200
```

That gives new tokens 30 days. The setting only affects tokens created after it is set. Existing tokens keep the expiry they were created with.

Pass an explicit expiry to `create_token` to override the default for one token. Here Ada gets a one-hour token for a single job:

```rust
use laravel::time::{Timestamp, ToSpan};
use rupirate::sanctum::Sanctum;

let sanctum = app.resolve::<Sanctum>().await;
let expires = Timestamp::now() + 1i64.hours();
let created = sanctum
    .create_token(&user, "one-hour", &["notes:read"], Some(expires))
    .await?;
println!("expires at {:?}", created.token.expires_at);
```

`is_expired` tells whether a token has expired. A token without an expiry never expires. The guard rejects expired tokens at auth time, and `current_token()` re-checks expiry on every call, so a handler is never handed a token that expired after the request started.

Every successful authentication refreshes the token's `last_used_at`, unless `SANCTUM_REFRESH_LAST_USED_AT` is off. That refresh is a database write per request. On a read-heavy API, or on SQLite where concurrent requests serialize on the token row's write lock, turn it off:

```ini
SANCTUM_REFRESH_LAST_USED_AT=false
```

With it off, `last_used_at` stops updating, but authentication keeps working and stops paying a write per request. A failed refresh never rejects a valid token. See [Configuration](#configuration).

## SPA Cookie Authentication

A first-party single-page app signs in through the application's normal session login and then calls the API with the session cookie. The SPA and the API share the same top-level domain. They may be different subdomains, for example the SPA at `app.example` and the API at `api.example`, but not different domains. That is the first-party rule, and it is what keeps a third-party site from riding a logged-in user's session.

The flow has four parts:

1. Tell Sanctum which origins are first-party, with `SANCTUM_STATEFUL_DOMAINS`.
2. The SPA gets a CSRF cookie from `GET /sanctum/csrf-cookie` before logging in.
3. The SPA logs in through the application's normal session login, a web route. Later requests carry the session cookie.
4. The API routes run the stateful middleware and the guard.

On API routes, attach `EncryptCookies` and `EnsureFrontendRequestsAreStateful` before the guard. The middleware lives in `src/middleware.rs`:

```rust
use laravel::Application;
use laravel::auth::{Authenticate, Authenticated};
use laravel::cookie::EncryptCookies;
use rupirate::sanctum::{EnsureFrontendRequestsAreStateful, SanctumGuard};

async fn me(Authenticated(user): Authenticated<User>) -> String {
    user.email.clone()
}

Application::configure()
    .with_services(|services| {
        services.singleton(|_| async move {
            Ok(SanctumGuard::<User>::new())
        });
    })
    .with_routing(|routing, _| {
        routing.api(|route| {
            route
                .middleware(EncryptCookies::default())
                .middleware(EnsureFrontendRequestsAreStateful)
                .middleware(Authenticate::via::<SanctumGuard<User>>())
                .group(|route| {
                    route.get("/me", me);
                });
        });
    });
```

`EncryptCookies` is required. The session cookie is encrypted, and the session cannot be read from an encrypted cookie. Without it, first-party requests silently get a fresh empty session and a 401. The web group already includes `EncryptCookies` and `StartSession`, so API routes in the web group do not need this middleware for the session. The guard's first-party check still applies there.

`EnsureFrontendRequestsAreStateful` passes every non-first-party request through untouched, with no session, no cookies, and no CSRF. A third-party API client is never given a session it did not ask for. A bearer token still works on the same routes, with or without an `Origin` header.

### Stateful domains

Set `SANCTUM_STATEFUL_DOMAINS` to a comma-separated list of `host` or `host:port` values:

```ini
SANCTUM_STATEFUL_DOMAINS=localhost,localhost:3000,app.example
```

The default is the localhost list, for local development. The application URL is not added automatically. Add the production domain explicitly. An empty list disables SPA mode entirely, and the guard then only accepts bearer tokens.

The first-party check is `Sanctum::from_frontend`, in `src/sanctum.rs`. It reads the `Referer` header, else the `Origin` header. When neither is present, the request is not from a frontend, and the session is never consulted. When one is present, its scheme is stripped, a trailing `/` is ensured, and it is matched against each stateful domain as a `{domain}/*` glob. `*` matches any run of characters, so `*.example.com` covers every subdomain. The placeholder `__SANCTUM_CURRENT_REQUEST_HOST__` in a stateful domain is replaced by the request's own host before matching.

**Warning:** The stateful list is the only thing that decides which origins may use the session. Do not add a wildcard for all hosts, or a domain you do not own.

### The csrf-cookie endpoint

The endpoint lives in `src/provider.rs`. The provider registers it as a web route, so the session is started and the framework's CSRF middleware sets the `XSRF-TOKEN` cookie on the response. The handler itself only returns the 204. The cookie is the point.

The login flow in the SPA is:

```shell
# 1. Get the XSRF-TOKEN cookie.
curl -c cookies.txt http://localhost:8000/sanctum/csrf-cookie

# 2. Log in through the normal session login, sending the cookie
#    value back in the X-XSRF-TOKEN header.
curl -b cookies.txt -c cookies.txt \
  -H "X-XSRF-TOKEN: <value of the XSRF-TOKEN cookie>" \
  -H "Referer: http://localhost:3000/" \
  -X POST http://localhost:8000/login

# 3. Call the API with the session cookie. State-changing
#    requests send the X-XSRF-TOKEN header too.
curl -b cookies.txt \
  -H "Referer: http://localhost:3000/" \
  http://localhost:8000/api/me
```

Turn the route off with `SANCTUM_ROUTES=false` when the application registers the route itself, or when the API has no SPA at all. Change its prefix with `SANCTUM_PREFIX`. A leading slash in the prefix is accepted, so `/sanctum` and `sanctum` both work.

### The CSRF check

A state-changing session request, anything but GET, HEAD, or OPTIONS, must pass a CSRF check. The `Sec-Fetch-Site: same-origin` header vouches for the request, so it passes. Otherwise the token must match the session's CSRF token, in constant time, from the `X-CSRF-TOKEN` header (the plain token) or the `X-XSRF-TOKEN` header (the encrypted `XSRF-TOKEN` cookie value, as JavaScript sends it). An empty `X-CSRF-TOKEN` header counts as no token, so it does not block the `X-XSRF-TOKEN` fallback. The `_token` form field is not read, so form clients send the token in a header.

A failed CSRF check returns a 403 with an `X-CSRF-Error: token-mismatch` header. A plain 403 without that header is an authorization denial, for example a missing ability. Your frontend branches on the header: on a token mismatch, refresh the CSRF cookie or send the user to login. Bearer-token requests are not CSRF-checked.

### The transient token

A session-authenticated request gets a transient token with `["*"]`. It is an in-memory token with id `0`, never written to the database, so `current_token()` returns a token and `can` is true for any ability. The same applies to a test's `acting_as`, with the abilities the test passed. Use `is_transient()` to tell a session-authenticated request apart from a bearer-token one:

```rust
use laravel::container::Inject;
use rupirate::sanctum::Sanctum;

pub async fn whoami(sanctum: Inject<Sanctum>) -> laravel::Result<String> {
    let token = sanctum.current_token().await?;
    Ok(match token {
        Some(token) if token.is_transient() => {
            "signed in through the session".to_owned()
        }
        Some(token) => format!("signed in with token {}", token.name),
        None => "not signed in".to_owned(),
    })
}
```

A transient token has no stored hash and no expiry, and revoking it is a no-op. `PersonalAccessToken::transient(type, id, abilities)` builds one by hand when your own code needs the same shape.

## Events

A successful bearer-token authentication fires a `TokenAuthenticated` event. The event lives in `src/events.rs`. Listen to it to record the token's last-seen IP, alert on a new device, or feed an audit trail:

```rust
use laravel::Application;
use laravel::event::Event;
use rupirate::sanctum::TokenAuthenticated;

async fn on_token_authenticated(event: Event<TokenAuthenticated>) {
    // The token row carries only the stored hash, never the
    // plaintext, so it is safe to log or pass to a listener.
    println!("token {} authenticated", event.token.id);
}

Application::configure().with_events(|events, _| {
    events.listen(on_token_authenticated);
});
```

Session-authenticated SPA requests and `acting_as` do not fire the event. Those are not token authentications. An event with no listeners dispatches successfully, so an application that does not listen for it pays nothing. A listener that fails does not fail the request. The guard logs the failure and continues.

## Token Hooks

Two hooks let the application change how tokens are found and whether they authenticate. They live in `src/sanctum.rs`. Set them on the resolved service, usually once at boot.

A retrieval callback finds the token somewhere other than the `Authorization` header. It receives the request and returns the plaintext token (`{id}|{secret}`), or `None` to fall back to the bearer header:

```rust
use rupirate::sanctum::Sanctum;

let sanctum = app.resolve::<Sanctum>().await;
sanctum.set_token_retrieval_callback(|request| {
    request.header("x-api-token").map(str::to_owned)
});
```

Use it when tokens arrive somewhere else: a cookie, a query parameter, a custom header. The returned string still goes through the token lookup and the hash check, so a garbage value authenticates nothing.

**Warning:** Never accept a token from a place an attacker can set without the user knowing, such as a query parameter on a GET that a browser follows.

An authentication callback decides whether a token authenticates, after Sanctum's own checks. It receives the token and whether the token passed Sanctum's checks: known id, matching secret, right user type, not expired. Returning `false` refuses a valid token. Returning `true` cannot admit an invalid one. A token that failed Sanctum's checks never authenticates, whatever the callback says:

```rust
use rupirate::sanctum::Sanctum;

let sanctum = app.resolve::<Sanctum>().await;
sanctum.set_token_authentication_callback(|token, valid| {
    valid && token.name != "suspended"
});
```

The `with_*` variants, `with_token_retrieval_callback` and `with_token_authentication_callback`, register the same hooks while building the service by hand with `Sanctum::new(config)`. The callback types are exported as `TokenRetrievalCallback` and `TokenAuthenticationCallback`.

## Testing with acting_as

Authenticate as a user in a feature test without issuing a real token. `Sanctum::acting_as` lives in `src/sanctum.rs`:

```rust
use rupirate::sanctum::Sanctum;

let sanctum = app.resolve::<Sanctum>().await;
sanctum.acting_as(&user, &["notes:read"]);
// Requests are now authenticated as this user, with a transient
// token carrying ["notes:read"]. Routes that demand notes:write
// still answer 403.
sanctum.stop_acting_as();
// Requests are guests again, unless they carry a bearer token
// or a session.
```

The guard loads the user itself from the acting-as id, so a test that deletes the user mid-test gets a guest, not a stale user. The acting-as type is checked exactly like a bearer token's type: acting as a `User` never authenticates as an `Admin`. The state lives on the service until `stop_acting_as` or the application is dropped. It never touches the database, so no token is issued that could leak anywhere. Use `&["*"]` to grant every ability.

**Warning:** `acting_as` is for tests only. Production code that calls it authenticates every later request as that user. Do not call it in a handler or a command.

## Pruning Expired Tokens

Expired tokens sit in the table until they are deleted. They cannot authenticate, but they take up space. The command lives in `src/commands.rs`:

```shell
cargo run -- sanctum:prune-expired
cargo run -- sanctum:prune-expired --hours 48
```

```console
Pruned 3 token(s) expired for more than 48 hour(s).
```

By default only tokens that expired more than 24 hours ago are deleted. A token that expired minutes ago is kept, so the auth-failure log still says "expired" for it instead of "unknown token id", and an operator can still see it in the audit log. Pass `--hours 0` to delete every expired token. When `SANCTUM_EXPIRATION` is set, tokens created more than `expiration + hours` ago are deleted too, even when they have no expiry of their own. Run the command on a schedule so the table stays small.

The same work is available in code. `prune_expired_older_than` is what the command runs. `prune_expired` deletes every expired token at once, with no grace period. Both return how many tokens were deleted:

```rust
use rupirate::sanctum::Sanctum;

let sanctum = app.resolve::<Sanctum>().await;

// What the command does with its default --hours 24:
let pruned = sanctum.prune_expired_older_than(24).await?;
println!("pruned {pruned} token(s)");

// Every expired token, right now:
let pruned = sanctum.prune_expired().await?;
println!("pruned {pruned} token(s)");
```

Pruning is logged at info with the count. Tokens without an expiry are never pruned by the default run.

## Configuration

Every setting comes from an environment variable and has a default. There is no config file to publish. The config struct, `SanctumConfig`, lives in `src/config.rs`, and the application can override the section in `src/config/` like any other section.

| Env var | Field | Default | Effect |
|---|---|---|---|
| `SANCTUM_EXPIRATION` | `expiration_minutes` | `0` | Lifetime of new tokens in minutes. `0` means tokens never expire unless an explicit expiry is passed to `create_token`. |
| `SANCTUM_REFRESH_LAST_USED_AT` | `refresh_last_used_at` | `true` | Refresh `last_used_at` on each successful authentication. Turn it off on read-heavy APIs or on SQLite. |
| `SANCTUM_STATEFUL_DOMAINS` | `stateful_domains` | `localhost,localhost:3000,127.0.0.1,127.0.0.1:8000,::1` | First-party origins that may use cookie authentication, comma-separated `host` or `host:port` values. An empty list disables SPA mode. |
| `SANCTUM_TOKEN_PREFIX` | `token_prefix` | `` (empty) | Prefix added to every new token secret, before the random part. |
| `SANCTUM_ROUTES` | `routes` | `true` | Register the `GET /{prefix}/csrf-cookie` endpoint. |
| `SANCTUM_PREFIX` | `prefix` | `sanctum` | URL prefix for the `csrf-cookie` endpoint. |
| `APP_URL` | `app_url` | `` (empty) | The application URL, used by `current_application_url_with_port`. It is not added to the stateful list automatically. |

`SANCTUM_TOKEN_PREFIX` is part of the secret that gets hashed, so it is not a secret itself. It is a label, useful when one application issues tokens for several services and an operator wants to tell them apart at a glance. Changing it does not invalidate tokens already issued.

Read the current config from the service:

```rust
use rupirate::sanctum::Sanctum;

let sanctum = app.resolve::<Sanctum>().await;
let config = sanctum.config();
println!("expiry: {} minutes", config.expiration_minutes);
println!("refresh last used: {}", config.refresh_last_used_at);
println!("stateful domains: {:?}", config.stateful_domains);
```

`Sanctum::current_application_url_with_port()` builds the application URL from `APP_URL`. A URL without a port gets `:80` for `http` and `:443` for `https`. It returns an empty string when the application does not set `APP_URL`. `Sanctum::current_request_host(request)` returns the request's host, the value substituted for the `__SANCTUM_CURRENT_REQUEST_HOST__` placeholder in stateful domains.

**Note:** `SanctumConfig` implements `Default`. When you build it by hand, set the fields you need and fill the rest with `..Default::default()`, so a new field in a later version does not break your code.

## API Reference

### Sanctum methods

| Method | What it does |
|---|---|
| `Sanctum::new(config)` | Build the service from a `SanctumConfig`. The provider does this for you. |
| `config()` | The service's configuration. |
| `Sanctum::current_token_id()` | The current request's token id from the context, if the guard authenticated one. `Some(0)` for a transient token. |
| `current_token()` | The current request's token, if the guard authenticated one. Re-checks expiry on every call. Rebuilds a transient token when the id is `0`. |
| `create_token(user, name, abilities, expires_at)` | Create a token. Returns `NewAccessToken` with the row and the plaintext shown once. |
| `find_token(plain_text_token)` | Find the token a plaintext token names, or `None` when unknown, wrong, or expired. |
| `revoke(token)` | Revoke one token by deleting its row. A transient token is a no-op. |
| `revoke_all_for(user)` | Revoke every token belonging to a user. Returns the count. |
| `list_tokens_for(user)` | A user's tokens, oldest first. Rows carry only the stored hash. |
| `revoke_for_user(user, token_id)` | Revoke one of a user's tokens by id. Returns whether a token was revoked. |
| `revoke_all_for_type(type, id)` | Revoke every token stored under a type name and id. The escape hatch for orphaned tokens. |
| `prune_expired()` | Delete every expired token. Returns the count. |
| `prune_expired_older_than(hours)` | Delete tokens expired more than `hours` ago. Returns the count. |
| `acting_as(user, abilities)` | Authenticate tests as a user, with a transient token. Test-only. |
| `stop_acting_as()` | Clear `acting_as`. Requests are guests again. |
| `set_token_retrieval_callback(cb)` / `with_token_retrieval_callback(cb)` | Find the token somewhere other than the `Authorization` header. |
| `set_token_authentication_callback(cb)` / `with_token_authentication_callback(cb)` | Decide whether a valid token authenticates. Cannot admit an invalid one. |
| `from_frontend(request)` | Whether a request comes from a stateful, first-party origin. |
| `Sanctum::current_request_host(request)` | The request's host, as `from_frontend` sees it. |
| `current_application_url_with_port()` | The application URL from config, with a port appended when it has none. |

The context keys the guard uses are exported as `SANCTUM_TOKEN_ID_KEY` (`"sanctum_token_id"`) and `SANCTUM_TRANSIENT_TOKEN_KEY` (`"sanctum_transient_token"`).

### Guard and middleware

| Item | What it does |
|---|---|
| `SanctumServiceProvider` | Registers the service, the prune command, the migrations, and the `csrf-cookie` route. |
| `SanctumGuard::<User>::new()` | A request guard for model users. Tries `acting_as`, then a first-party session, then the bearer token. Strict about the user type. |
| `EnsureFrontendRequestsAreStateful` | Middleware. Starts a session for requests from a stateful domain. Put `EncryptCookies` before it on API routes. |
| `CheckAbilities::new([...])` | Middleware. Lets through only requests whose token grants every listed ability. An empty list denies. |
| `CheckAbility::new([...])` | Middleware. Lets through only requests whose token grants at least one listed ability. An empty list denies. |
| `TokenAuthenticated` | Event fired on a successful bearer-token authentication. Carries the token row. |

### PersonalAccessToken

| Field | What it holds |
|---|---|
| `id` | The token's row id. Also the id part of the plaintext. `0` for a transient token. |
| `tokenable_type` | The owning user type, for example `app::models::User`. |
| `tokenable_id` | The owning user's id, serialized. |
| `name` | A human name, for example `laptop`. At most 255 characters. |
| `token` | The SHA-256 hex of the secret. Skipped by serde, so it never leaves the server in a JSON response. |
| `abilities` | Abilities as a JSON array, for example `["notes:read","notes:write"]` or `["*"]`. |
| `last_used_at` | When the token last authenticated a request. Empty when never used. |
| `expires_at` | When the token stops working. Empty when it never expires. |
| `created_at`, `updated_at` | Timestamps. |

| Method | What it does |
|---|---|
| `abilities_list()` | The token's abilities, parsed from JSON. Corrupt JSON logs a warning and yields none. |
| `can(ability)` | Whether the token grants one ability. `*` grants everything. |
| `cant(ability)` | The inverse of `can`. |
| `can_all(&[String])` | Whether the token grants every listed ability. False for an empty list. |
| `can_any(&[String])` | Whether the token grants at least one listed ability. |
| `is_expired()` | Whether the token has expired. Tokens without an expiry never do. |
| `is_transient()` | Whether the token is a transient token, id `0`. |
| `PersonalAccessToken::transient(type, id, abilities)` | Build an in-memory transient token for a user type and id. |

**Warning:** Never print a token with `{:?}` into a log line. The stored hash is skipped by serde, so it cannot leak into a JSON response, but the derived `Debug` output includes it.

### NewAccessToken

| Field | What it holds |
|---|---|
| `token` | The stored token row. |
| `plain_text_token` | The `{id}|{secret}` plaintext. Show it once. It cannot be recovered later. |

### Commands

| Command | What it does |
|---|---|
| `cargo run -- sanctum:prune-expired` | Delete every token expired more than 24 hours ago. Prints how many were pruned. |
| `cargo run -- sanctum:prune-expired --hours 48` | Delete every token expired more than 48 hours ago. `--hours 0` deletes every expired token. |

## Troubleshooting

**Every request gets a 401.** The guard cannot authenticate the token. Check the logs. An unknown token id, a wrong secret, or an expired token each logs a warning with the id and the reason. Check that the header is `Authorization: Bearer {id}|{secret}`, with the `|` between the id and the secret. Check that the token was not revoked. Check that the token belongs to the guard's user type: a token minted for another model logs a cross-type warning and gets a 401.

**Every request gets a 403, even with a valid token.** The abilities middleware is probably placed before the guard. The guard stashes the token id, and the middleware reads it back, so the guard must run first. When the order is right, a 403 means the token lacks the ability the route demands, or the ability list is empty, which denies. Check the token's abilities with `list_tokens_for`.

**A token stopped working after a model move.** Moving a model to another module changes its stored type name. Old tokens still carry the old name, so the guard rejects them and `revoke_all_for` matches nothing. Use `revoke_all_for_type` with the old type name and id to clean them up, then re-issue tokens.

**Concurrent requests are slow on SQLite.** Every successful authentication writes the token's `last_used_at`, and concurrent requests serialize on the token row's write lock. Set `SANCTUM_REFRESH_LAST_USED_AT=false` to stop the write.

**The table keeps growing.** Expired tokens are not deleted on their own. Run `sanctum:prune-expired` on a schedule. Tokens without an expiry are never pruned by the default run.

**A user lost their token.** The plaintext cannot be recovered. Revoke the lost token and create a new one.

**A first-party SPA request gets a 401.** The guard never consulted the session. Check that the request carries a `Referer` or `Origin` matching a stateful domain: a missing header, or a domain not in `SANCTUM_STATEFUL_DOMAINS`, means the request is not from a frontend. Check that the session cookie is present. Check that `EncryptCookies` runs before `EnsureFrontendRequestsAreStateful` on the route: without it, the session cookie cannot be read and every request gets a fresh empty session. Check that the login ran on a route that starts a session. The web group starts one. A plain API route does not.

**A state-changing SPA request gets a 403 with `X-CSRF-Error: token-mismatch`.** The CSRF check failed. The request needs a token in `X-CSRF-TOKEN` or `X-XSRF-TOKEN`, or a `Sec-Fetch-Site: same-origin` header. The `XSRF-TOKEN` cookie comes from `GET /sanctum/csrf-cookie`, so call that endpoint before logging in. GET, HEAD, and OPTIONS requests do not need a token.

**`GET /sanctum/csrf-cookie` is a 404.** The provider only registers the route when `SANCTUM_ROUTES` is on. The prefix is `SANCTUM_PREFIX`, `sanctum` by default, so the path is `/sanctum/csrf-cookie` unless the application changed it.

## Limitations

- There is no custom token model. `PersonalAccessToken` is a concrete struct, and making the crate generic over it would be a breaking change. The token hooks, a retrieval callback and an authentication callback, are the way to customise token authentication.
- There is no setting to choose which session guards to try. The framework has one session guard per application, so the guard checks the session for its own user type.
- There is no built-in endpoint for creating or revoking tokens. Sanctum registers exactly one route, `GET /{prefix}/csrf-cookie`, and only when `SANCTUM_ROUTES` is on. Your application writes the token handlers, like the one in [Getting Started](#getting-started), using the `Sanctum` service.
- There is no rate limiting on the bearer path, and no token binding. A stolen bearer token is fully usable until it expires or is revoked. Rate-limit bearer-guarded routes in your application, set an expiry, watch the auth-failure logs, and revoke on suspicion. Treat tokens like passwords.
- The guard loads model users only. Users stored some other way need their own guard built on `Sanctum::find_token`.
- Tokens never expire by default, because `SANCTUM_EXPIRATION` defaults to `0`. Set a real lifetime in production, or pass an explicit expiry to `create_token` for short-lived tokens.
- Whether a token id exists is observable by timing: a known id costs a hash and a write, an unknown id costs one lookup. Knowing an id exists is useless without its 40-character random secret.
- The migrations and the test suite run against SQLite. Other databases are untested.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sanctum/LICENSE).
