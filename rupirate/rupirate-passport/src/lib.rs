//! Passport — a full OAuth2 server for Laravel Rust.
//!
//! The laravel/passport idea, in Rust: clients, authorization codes
//! (with PKCE), client credentials, refresh tokens, personal access
//! tokens, scopes, revocation, and introspection.
//!
//! ```ignore
//! use laravel::Application;
//! use rupirate_passport::PassportServiceProvider;
//!
//! // src/app.rs
//! Application::configure().with_providers(|providers| {
//!     providers.add(PassportServiceProvider);
//! });
//! ```
//!
//! Then run `migrate` once — the package ships migrations for the
//! `oauth_clients`, `oauth_access_tokens`, `oauth_refresh_tokens`, and
//! `oauth_auth_codes` tables — and create a client:
//!
//! ```bash
//! laravel passport:client --name="My App" --redirect=https://example.com/callback
//! ```
//!
//! The routes, all under `/oauth` by default:
//!
//! | Route | What it does |
//! |---|---|
//! | `GET /oauth/authorize` | The consent screen (logged-in users) |
//! | `POST /oauth/authorize` | Approve or deny the authorization |
//! | `POST /oauth/token` | Exchange a code, refresh a token, or client credentials |
//! | `POST /oauth/revoke` | Revoke a token (RFC 7009) |
//! | `POST /oauth/introspect` | Token introspection (RFC 7662) |
//!
//! Day-to-day work goes through the concept classes on the
//! `Passport` service: `passport.clients()`, `passport.tokens()`,
//! `passport.grants()`, `passport.users()`, `passport.admin()`,
//! `passport.audit()`, `passport.keys()`, and
//! `passport.registration()` (see `src/api.rs`). The old flat
//! methods on `Passport` are deprecated aliases for those classes.
//!
//! Protect an API route with the middleware, and read the token in the
//! handler:
//!
//! ```ignore
//! use laravel::http::Request;
//! use rupirate_passport::AccessToken;
//!
//! // Attach `authenticate_with_passport` to the route; the handler
//! // reads the validated token from the request extensions.
//! pub async fn me(request: Request) -> laravel::Result<String> {
//!     let Some(token) = request.extension::<AccessToken>() else {
//!         laravel::abort!(401);
//!     };
//!     // A client-credentials token has no user: never read it as
//!     // user 0. `Some(id)` is a user token, `None` is a client token.
//!     match token.user_id {
//!         Some(id) => Ok(format!("user {id}")),
//!         None => Ok(format!("client {}", token.client_id)),
//!     }
//! }
//! ```
//!
//! A resource server that only validates tokens — no database, no
//! server — depends on the crate with `default-features = false,
//! features = ["verify-only"]` and uses `verify::JwtVerifier`
//! (see `src/verify.rs`). The examples above are `ignore`, not
//! `no_run`, so they still compile-check under the `server` feature
//! without breaking a `verify-only` build, where the framework is
//! not a dependency at all.

/// The concept API: `Clients`, `Tokens`, `Grants`, `Users`,
/// `Admin`, `Audit`, `SigningKeys`, and `Registration`, reached
/// from `Passport` (for example `passport.clients().create(...)`).
#[cfg(feature = "server")]
pub mod api;
#[cfg(feature = "server")]
#[allow(deprecated)]
pub mod client_auth;
#[cfg(feature = "server")]
#[allow(deprecated)]
pub mod commands;
#[cfg(feature = "server")]
pub mod config;
#[cfg(feature = "server")]
#[allow(deprecated)]
pub mod dpop;
#[cfg(feature = "server")]
#[allow(deprecated)]
pub mod http;
#[cfg(feature = "server")]
pub mod jwt;
#[cfg(feature = "server")]
#[allow(deprecated)]
pub mod middleware;
#[cfg(feature = "server")]
pub mod models;
#[cfg(feature = "server")]
pub mod mtls;
#[cfg(feature = "server")]
#[allow(deprecated)]
pub mod passport;
#[cfg(feature = "server")]
pub mod provider;
#[cfg(feature = "server")]
pub mod saml;

/// Verify-only client for resource servers (the `verify-only`
/// Cargo feature): no database, no migrations, no server code.
#[cfg(feature = "verify-only")]
pub mod verify;

// Unit tests for crate internals live in their own file, not mixed
// into the core files. Tests that only need the public API live in
// `tests/` instead.
#[cfg(all(test, feature = "server"))]
#[allow(deprecated)]
mod tests;

#[cfg(feature = "server")]
pub use api::{Admin, Audit, Clients, Grants, Registration, SigningKeys, Tokens, Users};
#[cfg(feature = "server")]
pub use config::PassportConfig;
#[cfg(feature = "server")]
pub use dpop::{DpopProof, DPOP_IAT_FUTURE_SECONDS, DPOP_IAT_PAST_SECONDS, DPOP_JTI_TTL_SECONDS};
#[cfg(feature = "server")]
pub use http::{
    admin_audit, admin_clients, admin_stats, admin_tokens, authorize_get, authorize_post,
    authorized_app_revoke, authorized_apps, bc_authorize, check_session, consent_revoke,
    device_code, device_get, device_post, discovery, introspect, jwks, logout, oauth_metadata, par,
    register, register_delete, register_get, register_update, revoke, token, user_token_revoke,
    user_tokens, userinfo,
};
#[cfg(feature = "server")]
pub use middleware::{authenticate_with_passport, require_passport_dpop, require_passport_scope};
#[cfg(feature = "server")]
pub use models::{AccessToken, Client, Cnf, DeviceCodeResponse, TokenPair};
#[cfg(feature = "server")]
pub use passport::{
    AuditEvent, AuditFilter, AuthCodeOptions, AuthContextClaimsFn, AuthorizedClientSummary,
    CibaAuthRequest, CibaAuthenticatorFn, CibaDecision, ClientOptions, ClientRegistration,
    DeviceApproval, DynamicRegistration, Introspection, ParParams, ParResponse, Passport,
    PassportError, UserInfoClaimsFn, UserTokenSummary, UserValidatorFn,
};
#[cfg(feature = "server")]
pub use provider::PassportServiceProvider;
