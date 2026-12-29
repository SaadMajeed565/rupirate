//! Deprecated: use Laravel Rust's framework tokens instead.
//!
//! `rupirate-sanctum` is retired. Laravel Rust 0.6 added framework
//! personal access tokens (issue/list/find/revoke, scopes, expiry,
//! last-used, prune, token prefix, bearer authentication) and SPA
//! cookie session API authentication, duplicating about 90% of
//! this package. Keeping a second token system would fight the
//! framework, so this final 0.8.0 release is a pointer only: it
//! carries no API, no provider, no guard, no middleware, and no
//! migrations. Code that imports `rupirate_sanctum::` (or
//! `rupirate::sanctum::` through the facade) will not compile
//! against 0.8.0; that break is deliberate, so nobody upgrades
//! into a silently empty authentication layer.
//!
//! Migrate to the framework (Laravel Rust 0.6 or newer):
//!
//! - Enable tokens with `auth.tokens()` in `with_auth`, create the
//!   framework `personal_access_tokens` table with the
//!   `laravel::auth::tokens_table!()` migration, and protect API
//!   routes with the framework `Authenticate` middleware.
//! - Abilities become scopes: `CheckAbilities` / `CheckAbility`
//!   become `RequireScopes::all` / `RequireScopes::any`, and
//!   `token.can("...")` becomes `user.token_can("...")`. The scope
//!   strings themselves can stay exactly as they are.
//! - For SPA cookie auth, use `stateful_api()` middleware config
//!   plus your own `GET /csrf-cookie` route.
//!
//! Two warnings before you switch:
//!
//! - Both systems use a table named `personal_access_tokens`, but
//!   the schemas are incompatible (`tokenable_type` /
//!   `tokenable_id` / `abilities` here, `user_id` / `scopes` in
//!   the framework). Do not enable both migrations; rename or
//!   drop the old table before creating the framework one.
//! - Existing tokens cannot migrate. The stored hashes were
//!   computed over different inputs, so no framework lookup can
//!   verify a sanctum token. Every token holder must be issued a
//!   fresh framework token; old tokens stop working at cutover.
//!
//! The full migration guide — call-by-call mapping, schema steps,
//! reissue procedure, and what has no framework equivalent — is
//! in `DOCUMENTATION.md` in this crate.
//!
//! This is the final release. After a ~90-day grace window from
//! publishing, all versions of this crate will be yanked on the
//! maintainer's word. Yanking stops new resolutions; existing
//! `Cargo.lock` files keep building. There will be no new
//! releases, fixes, or maintenance here. If you must stay on the
//! old API for now, pin `rupirate-sanctum = "=0.6.0"` (the last
//! published API release, on Laravel Rust 0.5) and plan the
//! migration; do not start new work on it.
