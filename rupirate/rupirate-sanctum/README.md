# rupirate-sanctum

API-token and SPA-cookie authentication for Laravel Rust, in the spirit of laravel/sanctum.

Sanctum gives your Laravel Rust app personal access tokens with abilities and expiry, plus cookie-based auth for a first-party single-page app. It is inspired by laravel/sanctum for Laravel PHP, rebuilt natively in Rust. This package is not affiliated with Laravel or Spatie.

## Features

- Personal access tokens with abilities, expiry, and revocation.
- A bearer-token guard that is strict about the user type.
- Abilities middleware for "all of these" and "at least one of these" checks.
- Cookie-based SPA auth with stateful domains and a csrf-cookie endpoint.
- Test helpers (`acting_as`) and token hooks for custom auth.
- A `TokenAuthenticated` event and audit logging through the `log` facade.
- A `sanctum:prune-expired` command for expired tokens.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["sanctum"] }
```

```bash
# Or with cargo:
cargo add rupirate --features sanctum
```

Examples use the facade paths (`rupirate::sanctum::`). If you installed the crate directly, use `rupirate_sanctum::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-sanctum = "0.5.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-sanctum = { path = "../rupirate-sanctum" }
```

Register the provider:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::sanctum::SanctumServiceProvider);
});
```

Then run `migrate` once. The package ships 2 migration files.

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use laravel::auth::Authenticate;
use rupirate::sanctum::{CheckAbilities, Sanctum, SanctumGuard};

let sanctum = app.resolve::<Sanctum>().await;
let created = sanctum
    .create_token(&user, "laptop", &["notes:read", "notes:write"], None)
    .await?;
// Show created.plain_text_token once. It cannot be recovered later.

route
    .middleware(Authenticate::via::<SanctumGuard<User>>())
    .middleware(CheckAbilities::new(["notes:read"]))
    .group(|route| {
        route.get("/notes", list_notes);
    });
```

A request with no token, or a token the guard cannot authenticate, gets a 401. A request whose token lacks the ability the route demands gets a 403. A state-changing SPA request that fails the CSRF check gets a 403 with an `X-CSRF-Error: token-mismatch` header, the same as the framework's own CSRF middleware, so your frontend can tell the two 403s apart.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `SANCTUM_EXPIRATION` | `0` | Token lifetime in minutes (`0` = never expires) |
| `SANCTUM_REFRESH_LAST_USED_AT` | `true` | Refresh `last_used_at` on each authentication |
| `SANCTUM_STATEFUL_DOMAINS` | `localhost,localhost:3000,127.0.0.1,127.0.0.1:8000,::1` | First-party origins for SPA auth, comma-separated |
| `SANCTUM_TOKEN_PREFIX` | `` (empty) | Prefix for new token secrets |
| `SANCTUM_ROUTES` | `true` | Register the `csrf-cookie` route |
| `SANCTUM_PREFIX` | `sanctum` | URL prefix for the `csrf-cookie` route |
| `APP_URL` | `` (empty) | The app URL, used by `current_application_url_with_port` |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sanctum/DOCUMENTATION.md) for the full guide.

## Limitations

- There is no custom token model. The token model is a concrete struct, and making it generic would be a breaking change.
- The package has never run in a real app, and the migrations and tests run against SQLite only. Other databases are untested.
- The guard loads model users only. Users stored another way need their own guard built on `Sanctum::find_token`.
- A stolen bearer token is fully usable. There is no token binding, and no rate limiting on the bearer path.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sanctum/LICENSE).
