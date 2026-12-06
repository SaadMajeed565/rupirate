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
[dependencies]
rupirate-passport = "0.1.6"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-passport = { path = "../rupirate-passport" }
```

Register the provider:

```rust
use laravel::Application;
use rupirate_passport::PassportServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PassportServiceProvider);
});
```

Then run `migrate` once. The package ships 18 migration files for 13 tables.

## Quick Start

```rust
use laravel::http::Request;
use rupirate_passport::{authenticate_with_passport, AccessToken};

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

Create a client first, then send users to the authorize URL. See [DOCUMENTATION.md](DOCUMENTATION.md) for the full flow.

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
| `PASSPORT_REFRESH_REUSE_REVOKES_FAMILY` | `true` | Whether replaying a rotated refresh token revokes the whole token family |
| `PASSPORT_TOKEN_RATE_LIMIT_PER_MINUTE` | `60` | Requests per minute on the token and other machine endpoints; `0` disables it |
| `PASSPORT_ISSUER` | `http://localhost:8000` | Issuer of ID tokens and JWT access tokens |
| `PASSPORT_JWT_PRIVATE_KEY_PEM` | empty | RSA private key (PKCS#8 or PKCS#1) signing ID tokens and JWTs |
| `PASSPORT_JWT_PUBLIC_KEY_PEM` | empty | RSA public key to verify tokens; only when the private key lives elsewhere |
| `PASSPORT_JWT_ADDITIONAL_PUBLIC_KEYS_PEM` | empty | Extra public keys to publish in the JWKS during key rotation |
| `PASSPORT_SECRET_ENCRYPTION_KEY` | empty | Base64 32-byte key encrypting client secrets so `client_secret_jwt` works |
| `PASSPORT_DEFAULT_SCOPES` | empty | Scopes granted when a token request asks for none |
| `PASSPORT_ACCESS_TOKEN_FORMAT` | `opaque` | `opaque` (random strings) or `jwt` (RS256 JWTs) |
| `PASSPORT_DEVICE_CODE_MINUTES` | `10` | Device authorization lifetime, in minutes |
| `PASSPORT_DEVICE_VERIFICATION_URI` | `{prefix}/device` | Verification URI shown during the device flow |
| `PASSPORT_PAR_REQUEST_SECONDS` | `60` | Pushed authorization request lifetime, in seconds |
| `PASSPORT_SUBJECT_TYPE` | `public` | OIDC subject type: `public` or `pairwise` |
| `PASSPORT_SCOPE_DESCRIPTIONS` | empty | `scope=description` pairs shown on the consent screen |
| `PASSPORT_ALLOWED_RESOURCES` | empty | Resource indicators clients may ask for, comma-separated |
| `PASSPORT_REGISTRATION_REQUIRES_TOKEN` | `false` | Whether dynamic registration needs a bearer token |
| `PASSPORT_REGISTRATION_TOKEN` | empty | Bearer token gating dynamic registration |
| `PASSPORT_ADMIN_API` | `false` | Whether the admin API is enabled (also needs `PASSPORT_ADMIN_TOKEN`) |
| `PASSPORT_ADMIN_TOKEN` | empty | Bearer token gating the admin API |

## Documentation

See [DOCUMENTATION.md](DOCUMENTATION.md) for the full guide.

## Limitations

- This package has never run in a real app. It is tested, not proven in production.
- Passport has not been validated against the OpenID conformance suite, so no conformance is claimed.
- No mTLS (RFC 8705) and no SAML2 bearer grant (RFC 7522). Both are documented as blocked, not implemented.
- The migrations are verified on SQLite only. Other databases have not been run live.

## License

MIT. See [LICENSE](LICENSE).
