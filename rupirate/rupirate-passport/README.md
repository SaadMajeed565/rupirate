# rupirate-passport

A full OAuth2 authorization server for Laravel Rust: authorization codes with PKCE, refresh tokens, personal access tokens, scopes, revocation, and introspection.

Inspired by laravel/passport, rebuilt natively in Rust. Your app is the authorization server: another app asks your users for permission, and your app hands it tokens. This package is not affiliated with Laravel or Spatie.

## Features

- Authorization code flow with PKCE, client credentials, refresh tokens, and personal access tokens.
- OpenID Connect: ID tokens, UserInfo, discovery, and pairwise subjects.
- Device flow (RFC 8628), pushed authorization requests (RFC 9126), and DPoP (RFC 9449).
- Token exchange (RFC 8693), JWT client auth (RFC 7523), and dynamic client registration (RFC 7591).
- JWT or opaque access tokens, with signing key rotation.
- Scopes with wildcards, per-client limits, and per-scope consent.
- Admin API, audit trail, and a verify-only feature for resource servers.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["passport"] }
```

```bash
# Or with cargo:
cargo add rupirate --features passport
```

Examples use the facade paths (`rupirate::passport::`). If you installed the crate directly, use `rupirate_passport::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-passport = "0.4.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-passport = { path = "../rupirate-passport" }
```

Register the provider:

```rust
use laravel::Application;
use rupirate::passport::PassportServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PassportServiceProvider);
});
```

Then run `migrate` once. The package ships 19 migration files. Run `migrate` again after upgrading: 0.4.0 adds the client-auth lockout table.

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use laravel::http::Request;
use rupirate::passport::{authenticate_with_passport, AccessToken};

route
    .get("/api/notes", list_notes)
    .middleware(authenticate_with_passport);

pub async fn list_notes(request: Request) -> laravel::Result<String> {
    let token = request.extension::<AccessToken>().unwrap();
    match token.user_id {
        Some(id) => Ok(format!("notes for user {id}")),
        None => Ok(format!("notes for client {}", token.client_id)),
    }
}
```

Work with the server through its concept classes: `passport.clients()`, `passport.tokens()`, `passport.grants()`, `passport.users()`, `passport.admin()`, `passport.audit()`, `passport.keys()`, and `passport.registration()`. Create a client first, then send users to the authorize URL:

```rust
let (client, secret) = passport
    .clients()
    .create("My App", None, &["https://app.example/callback".to_string()], false)
    .await?;
let pair = passport.tokens().personal_access(42, client.id, "api", &[]).await?;
```

The old flat methods on `Passport` (`create_client`, `revoke_token`, and friends) still work but are deprecated aliases for the concept classes. See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-passport/DOCUMENTATION.md) for the full flow.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `PASSPORT_ROUTES` | `true` | Register the package routes under the prefix |
| `PASSPORT_PREFIX` | `/oauth` | URL prefix of the package routes |
| `PASSPORT_LOGIN_URL` | `/login` | Where the authorize screen sends guests to log in |
| `PASSPORT_ACCESS_TOKEN_MINUTES` | `60` | Access token lifetime, in minutes |
| `PASSPORT_REFRESH_TOKEN_MINUTES` | `20160` | Refresh token lifetime, in minutes (14 days) |
| `PASSPORT_AUTH_CODE_MINUTES` | `10` | Authorization code lifetime, in minutes |
| `PASSPORT_PERSONAL_TOKEN_MINUTES` | `525600` | Personal access token lifetime, in minutes (1 year) |
| `PASSPORT_SCOPES` | empty | Scopes tokens may carry, comma-separated |
| `PASSPORT_PKCE_MODE` | `public` | Which clients must use PKCE: `public`, `all`, or `off` |
| `PASSPORT_REFRESH_REUSE_GRACE_SECONDS` | `10` | Grace window where a rotated refresh token still rotates |
| `PASSPORT_TOKEN_RATE_LIMIT_PER_MINUTE` | `60` | Requests per minute on the token endpoints; `0` disables it |
| `PASSPORT_ISSUER` | `http://localhost:8000` | Issuer of ID tokens and JWT access tokens |
| `PASSPORT_JWT_PRIVATE_KEY_PEM` | empty | RSA private key (PKCS#8 or PKCS#1) signing ID tokens and JWTs |
| `PASSPORT_ACCESS_TOKEN_FORMAT` | `opaque` | `opaque` (random strings) or `jwt` (RS256 JWTs) |
| `PASSPORT_DEVICE_CODE_MINUTES` | `10` | Device authorization lifetime, in minutes |
| `PASSPORT_PAR_REQUEST_SECONDS` | `60` | Pushed authorization request lifetime, in seconds |
| `PASSPORT_SUBJECT_TYPE` | `public` | OIDC subject type: `public` or `pairwise` |
| `PASSPORT_REGISTRATION_REQUIRES_TOKEN` | `false` | Whether dynamic registration needs a bearer token |
| `PASSPORT_ADMIN_API` | `false` | Whether the admin API is enabled (also needs `PASSPORT_ADMIN_TOKEN`) |
| `PASSPORT_CLIENT_AUTH_MAX_FAILURES` | `10` | Failed client authentications in the window before the client is locked out; `0` disables the lockout |
| `PASSPORT_CLIENT_AUTH_FAILURE_WINDOW_SECONDS` | `900` | Window over which client-auth failures are counted |
| `PASSPORT_CLIENT_AUTH_LOCKOUT_SECONDS` | `900` | How long a locked-out client stays locked |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-passport/DOCUMENTATION.md) for the full guide.

## Limitations

- This package has never run in a real app. It is tested, not proven in production.
- Passport has not been validated against the OpenID conformance suite, so no conformance is claimed.
- No mTLS (RFC 8705): the framework does not expose the TLS peer certificate to handlers (re-verified against laravel-rust 0.4). No SAML2 bearer grant (RFC 7522): no vetted XMLDSig dependency has been adopted yet. Both are documented as blocked in `src/mtls.rs` and `src/saml.rs`, not implemented.
- The full suite runs on SQLite. On PostgreSQL 16 the refresh, concurrent-exchange/refresh, and grace-0 reuse tests pass live (13 tests, 2026-12-15), so the atomic token claims are proven there; the rest of the suite has not been run on PostgreSQL, and MySQL has not been run live.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-passport/LICENSE).
