# rupirate-sanctum

[![crates.io](https://img.shields.io/crates/v/rupirate-sanctum.svg)](https://crates.io/crates/rupirate-sanctum)
[![downloads](https://img.shields.io/crates/d/rupirate-sanctum.svg)](https://crates.io/crates/rupirate-sanctum)
[![license](https://img.shields.io/crates/l/rupirate-sanctum.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sanctum/LICENSE)
[![docs.rs](https://docs.rs/rupirate-sanctum/badge.svg)](https://docs.rs/rupirate-sanctum)

Sanctum gives your Laravel Rust application personal access tokens and first-party SPA cookie authentication. A user creates a token with named abilities and an optional expiry, shows it once, and then calls your API with it as a bearer token. Your own single-page app signs in through the normal session login and calls the same API with the session cookie. Only the hash of each token secret is stored, so a leaked database never reveals a usable token.

## Features

- Personal access tokens with abilities, expiry, listing, and revocation.
- A bearer-token guard that only authenticates the user type a token was minted for.
- Abilities middleware for "all of these" and "at least one of these" checks.
- Cookie-based SPA authentication for first-party origins, with a `csrf-cookie` endpoint and a CSRF check on state-changing requests.
- A transient token for session-authenticated requests, so ability checks work the same way in both modes.
- Token hooks for custom token retrieval and custom authentication decisions.
- A `TokenAuthenticated` event and audit logging through the `log` facade.
- `acting_as` test helpers that authenticate a test without issuing a real token.
- A `sanctum:prune-expired` command for deleting expired tokens.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["sanctum"] }
```

```bash
cargo add rupirate --features sanctum
```

Or install the crate directly:

```toml
[dependencies]
rupirate-sanctum = "0.6.0"
```

Examples use the facade paths (`rupirate::sanctum::`). If you installed the crate directly, use `rupirate_sanctum::` instead.

Register the provider:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::sanctum::SanctumServiceProvider);
});
```

Then run your application's `migrate` command once. The package ships two migrations: one creates the `personal_access_tokens` table, and one adds its indexes. There is no config file to write. Every setting comes from an environment variable and has a default.

## Quick Start

Register the guard for your user model, and protect a route with the guard and an abilities check:

```rust
use laravel::Application;
use laravel::auth::{Authenticate, Authenticated};
use rupirate::sanctum::{CheckAbilities, SanctumGuard};

async fn list_notes(Authenticated(user): Authenticated<User>) -> String {
    format!("notes for {}", user.email)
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
                .middleware(CheckAbilities::new(["notes:read"]))
                .group(|route| {
                    route.get("/notes", list_notes);
                });
        });
    });
```

Create a token for a signed-in user. The plaintext is shown once and cannot be recovered later:

```rust
use rupirate::sanctum::Sanctum;

let sanctum = app.resolve::<Sanctum>().await;
let created = sanctum
    .create_token(&user, "laptop", &["notes:read", "notes:write"], None)
    .await?;
// Show created.plain_text_token to the user now, for example
// "7|aB3dE5fG7hJ9kL2mN4pQ6rS8tU0vW1xY3zA5bC7dE9fG0hJ2".
```

The client sends the token as a bearer token:

```shell
curl -H "Authorization: Bearer 7|aB3dE5fG7hJ9kL2mN4pQ6rS8tU0vW1xY3zA5bC7dE9fG0hJ2" \
  http://localhost:8000/api/notes
```

A request with no token, or a token the guard cannot authenticate, gets a 401. A request whose token lacks the ability the route demands gets a 403. A state-changing SPA request that fails the CSRF check gets a 403 with an `X-CSRF-Error: token-mismatch` header, so your frontend can tell the two 403 responses apart.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `SANCTUM_EXPIRATION` | `0` | Token lifetime in minutes for new tokens. `0` means tokens never expire. |
| `SANCTUM_REFRESH_LAST_USED_AT` | `true` | Refresh `last_used_at` on each successful authentication. |
| `SANCTUM_STATEFUL_DOMAINS` | `localhost,localhost:3000,127.0.0.1,127.0.0.1:8000,::1` | First-party origins for SPA authentication, comma-separated. |
| `SANCTUM_TOKEN_PREFIX` | `` (empty) | Prefix added to every new token secret. |
| `SANCTUM_ROUTES` | `true` | Register the `csrf-cookie` route. |
| `SANCTUM_PREFIX` | `sanctum` | URL prefix for the `csrf-cookie` route. |
| `APP_URL` | `` (empty) | The application URL, used by `current_application_url_with_port`. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sanctum/DOCUMENTATION.md) for the full guide: tokens, abilities, expiry, SPA authentication, the guard, middleware, events, hooks, testing, and pruning.

## Limitations

- There is no custom token model. `PersonalAccessToken` is a concrete struct. The token hooks are the way to customise token authentication.
- The guard loads model users only. Users stored another way need their own guard built on `Sanctum::find_token`.
- There is no rate limiting on the bearer path and no token binding. A stolen bearer token is fully usable until it expires or is revoked.
- The migrations and the test suite run against SQLite. Other databases are untested.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sanctum/LICENSE).
