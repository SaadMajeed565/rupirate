# rupirate-passport

[![crates.io](https://img.shields.io/crates/v/rupirate-passport.svg)](https://crates.io/crates/rupirate-passport)
[![downloads](https://img.shields.io/crates/d/rupirate-passport.svg)](https://crates.io/crates/rupirate-passport)
[![license](https://img.shields.io/crates/l/rupirate-passport.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-passport/LICENSE)
[![docs.rs](https://docs.rs/rupirate-passport/badge.svg)](https://docs.rs/rupirate-passport)

Passport is a full OAuth2 authorization server for your Laravel Rust application. Your app becomes the authorization server: another app asks your users for permission, and your app hands it tokens. It covers the authorization code flow with PKCE, refresh tokens with rotation and reuse detection, personal access tokens, scopes, revocation, and introspection, plus OpenID Connect ID tokens and UserInfo on top. Only the SHA-256 of each token is stored, so a leaked database never reveals a usable token.

## Features

- Authorization code flow with PKCE, client credentials, refresh tokens, and personal access tokens. No password grant and no implicit grant, by design.
- OpenID Connect: ID tokens, UserInfo, discovery, JWKS, pairwise subjects, RP-initiated, front-channel, and back-channel logout.
- Device flow (RFC 8628), pushed authorization requests (RFC 9126), DPoP sender-constrained tokens (RFC 9449), and CIBA backchannel authentication.
- Token exchange (RFC 8693), JWT client authentication (RFC 7523), and dynamic client registration (RFC 7591).
- Opaque or JWT access tokens, with signing key rotation. Revocation works for both formats.
- Scopes with wildcards, per-client limits, per-scope consent, and remembered consent.
- Refresh-token families: reuse outside the grace window revokes the whole family.
- Client-auth lockout, per-IP token endpoint throttling, an audit trail, and a read-only admin API.
- A `verify-only` feature for resource servers that only validate tokens, with no database and no framework.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["passport"] }
```

```bash
cargo add rupirate --features passport
```

Or install the crate directly:

```toml
[dependencies]
rupirate-passport = "0.5.0"
```

Examples use the facade paths (`rupirate::passport::`). If you installed the crate directly, use `rupirate_passport::` instead.

Register the provider:

```rust
use laravel::Application;
use rupirate::passport::PassportServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PassportServiceProvider);
});
```

Then run your application's `migrate` command once. The package ships 19 migration files creating 14 tables, including `oauth_clients`, `oauth_access_tokens`, `oauth_refresh_tokens`, and `oauth_auth_codes`. Run `migrate` again after upgrading to 0.4.0, which adds the client-auth lockout table.

Set a signing key and your issuer before production. Without `PASSPORT_JWT_PRIVATE_KEY_PEM`, an ephemeral RSA key is generated on first use and changes on every restart, which invalidates outstanding ID tokens and JWTs.

## Quick Start

Create a client for the app that will ask your users for access:

```bash
laravel passport:client --name "My App" --redirect https://app.example/callback --show-secret
```

The secret prints once. Only its hash is stored. Then protect an API route with the middleware and read the validated token in the handler:

```rust
use laravel::http::Request;
use rupirate::passport::{authenticate_with_passport, AccessToken};

pub async fn list_notes(request: Request) -> laravel::Result<String> {
    let token = request
        .extension::<AccessToken>()
        .expect("middleware guarantees a token");
    match token.user_id {
        Some(id) => Ok(format!("notes for user {id}")),
        None => Ok(format!("notes for client {}", token.client_id)),
    }
}
```

Attach `authenticate_with_passport` to the route with the framework's `.middleware(...)`. A client-credentials token has no user, so `user_id` is `None`. Never read it as user `0`.

Work with the server through its concept classes: `passport.clients()`, `passport.tokens()`, `passport.grants()`, `passport.users()`, `passport.admin()`, `passport.audit()`, `passport.keys()`, and `passport.registration()`. For a script or a test, issue a personal access token from code:

```rust
use laravel::container::Inject;
use rupirate::passport::Passport;

pub async fn issue(passport: Inject<Passport>) -> laravel::Result<String> {
    let pair = passport
        .tokens()
        .personal_access(42, 1, "api", &[])
        .await
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    Ok(pair.access_token)
}
```

This mints a token for user `42` from client `1`, named `api`, with no scopes. It lasts one year by default. The client sends it as a bearer token, and your API sees user `42`.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `PASSPORT_ROUTES` | `true` | Register the package routes under the prefix. |
| `PASSPORT_PREFIX` | `/oauth` | URL prefix of the package routes. |
| `PASSPORT_LOGIN_URL` | `/login` | Where the authorize screen sends guests to log in. |
| `PASSPORT_ACCESS_TOKEN_MINUTES` | `60` | Access token lifetime, in minutes. |
| `PASSPORT_REFRESH_TOKEN_MINUTES` | `20160` | Refresh token lifetime, in minutes (14 days). |
| `PASSPORT_AUTH_CODE_MINUTES` | `10` | Authorization code lifetime, in minutes. |
| `PASSPORT_PERSONAL_TOKEN_MINUTES` | `525600` | Personal access token lifetime, in minutes (1 year). |
| `PASSPORT_SCOPES` | `` (empty) | Scopes tokens may carry, comma-separated. Empty means tokens carry no scopes. |
| `PASSPORT_DEFAULT_SCOPES` | `` (empty) | Scopes granted when a token request asks for none. |
| `PASSPORT_SCOPE_DESCRIPTIONS` | `` (empty) | `scope=description` pairs shown on the consent screen. |
| `PASSPORT_PKCE_MODE` | `public` | Which clients must use PKCE: `public`, `all`, or `off`. |
| `PASSPORT_REFRESH_REUSE_GRACE_SECONDS` | `10` | Grace window where a rotated refresh token still returns the issued pair. `0` is strict. |
| `PASSPORT_REFRESH_REUSE_REVOKES_FAMILY` | `true` | Whether refresh-token reuse revokes the whole token family. |
| `PASSPORT_TOKEN_RATE_LIMIT_PER_MINUTE` | `60` | Requests per minute on the token endpoints, keyed by IP. `0` disables it. |
| `PASSPORT_ISSUER` | `http://localhost:8000` | Issuer of ID tokens and JWT access tokens. Set your base URL in production. |
| `PASSPORT_JWT_PRIVATE_KEY_PEM` | `` (empty) | RSA private key (PKCS#8 or PKCS#1) signing ID tokens and JWTs. Empty means an ephemeral key. |
| `PASSPORT_JWT_PUBLIC_KEY_PEM` | `` (empty) | RSA public key verifying tokens, when the private key lives elsewhere. |
| `PASSPORT_JWT_ADDITIONAL_PUBLIC_KEYS_PEM` | `` (empty) | Extra public keys published in the JWKS for key rotation. |
| `PASSPORT_SECRET_ENCRYPTION_KEY` | `` (empty) | Base64 32-byte key encrypting client secrets at rest, enabling `client_secret_jwt`. |
| `PASSPORT_ACCESS_TOKEN_FORMAT` | `opaque` | `opaque` random strings or `jwt` RS256 JWTs. Revocation works for both. |
| `PASSPORT_DEVICE_CODE_MINUTES` | `10` | Device authorization lifetime, in minutes. |
| `PASSPORT_DEVICE_VERIFICATION_URI` | `{prefix}/device` | Verification URI shown during the device flow. |
| `PASSPORT_PAR_REQUEST_SECONDS` | `60` | Pushed authorization request lifetime, in seconds. |
| `PASSPORT_SUBJECT_TYPE` | `public` | OIDC subject type: `public` or `pairwise`. |
| `PASSPORT_ALLOWED_RESOURCES` | `` (empty) | Resource indicators clients may ask for. Empty rejects any `resource` parameter. |
| `PASSPORT_REGISTRATION_REQUIRES_TOKEN` | `false` | Whether dynamic client registration needs a bearer token. |
| `PASSPORT_REGISTRATION_TOKEN` | `` (empty) | Bearer token gating dynamic registration. |
| `PASSPORT_ADMIN_API` | `false` | Whether the read-only admin API is enabled. Also needs `PASSPORT_ADMIN_TOKEN`. |
| `PASSPORT_ADMIN_TOKEN` | `` (empty) | Bearer token gating the admin API. |
| `PASSPORT_CLIENT_AUTH_MAX_FAILURES` | `10` | Failed client authentications in the window before lockout. `0` disables the lockout. |
| `PASSPORT_CLIENT_AUTH_FAILURE_WINDOW_SECONDS` | `900` | Window over which client-auth failures are counted. |
| `PASSPORT_CLIENT_AUTH_LOCKOUT_SECONDS` | `900` | How long a locked-out client stays locked. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-passport/DOCUMENTATION.md) for the full guide: every grant, OpenID Connect, protecting your API, client management, dynamic registration, logout, the admin API, JWT tokens, key rotation, hooks, security, and the route and error reference.

## Limitations

- OpenID Connect support is implemented from the specifications and covered by this package's own tests. It has not been validated against the OpenID conformance suite, and no OpenID conformance is claimed.
- No mTLS (RFC 8705). The framework does not expose the TLS peer certificate to handlers, so there is no certificate to check and `tls_client_auth` is not advertised. The reason is recorded in `src/mtls.rs`.
- No SAML2 bearer grant (RFC 7522). No vetted XML canonicalization and XMLDSig dependency has been adopted, and hand-rolled canonicalization risks accepting forgeries. The reason is recorded in `src/saml.rs`.
- The full test suite runs on SQLite. The atomic token claims are proven live on PostgreSQL 16 for the refresh and reuse paths. The rest of the suite has not run on PostgreSQL, and MySQL has not run live.
- The consent and device pages are views the package renders. There is no hook to customize them. Turn the package routes off and write your own authorize handlers if you need your own screens.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-passport/LICENSE).
