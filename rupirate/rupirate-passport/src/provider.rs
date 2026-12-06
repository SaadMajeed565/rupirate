//! Entry point for the passport package.
//!
//! Install it in an application with:
//!
//! ```no_run
//! use laravel::Application;
//! use rupirate_passport::PassportServiceProvider;
//!
//! Application::configure().with_providers(|providers| {
//!     providers.add(PassportServiceProvider);
//! });
//! ```
//!
//! Then resolve [`Passport`] from the
//! container, run `migrate` once so the `oauth_*` tables exist, and
//! protect routes with
//! [`authenticate_with_passport`](crate::middleware::authenticate_with_passport).

use laravel::auth::Authenticate;
use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::http::middleware::Throttle;

use crate::commands::{CreateClient, CreateToken};
use crate::config::PassportConfig;
use crate::passport::Passport;

/// Install the passport package: register the config section, the
/// [`Passport`] service, the `/oauth` routes (unless `routes` is
/// false), the migrations, and the `passport:*` commands.
pub struct PassportServiceProvider;

/// Apply the rate-limit throttle to a route, when one is configured.
/// The machine routes are listed once and throttled conditionally,
/// instead of once per throttle branch.
fn apply_throttle(route: &mut laravel::routing::Route, throttle: Option<&Throttle>) {
    if let Some(throttle) = throttle {
        route.middleware(throttle.clone());
    }
}

impl ServiceProvider for PassportServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            Ok(Passport::new(
                app.config().section::<PassportConfig>().clone(),
            ))
        });

        app.migrations()
            .add(laravel::db::migrations!("database/migrations"));

        let config = app.config().section::<PassportConfig>().clone();
        if config.routes {
            let prefix = config.prefix.clone();
            // The authorize routes run behind the framework's
            // `Authenticate` middleware (R-H3): it validates the
            // session — including the fingerprint — before the
            // handlers ever read it, so a password change invalidates
            // the session at the authorize screen, exactly as it does
            // at any other protected route. Apps that register the
            // routes themselves (`routes = false`) must add this
            // middleware too.
            app.routing().web(move |route| {
                route
                    .get(&format!("{prefix}/authorize"), crate::http::authorize_get)
                    .middleware(Authenticate);
                route
                    .post(&format!("{prefix}/authorize"), crate::http::authorize_post)
                    .middleware(Authenticate);
                // The device verification page is a web route too:
                // the user types the code in a browser, behind the
                // same session auth as the authorize page.
                route
                    .get(&format!("{prefix}/device"), crate::http::device_get)
                    .middleware(Authenticate);
                route
                    .post(&format!("{prefix}/device"), crate::http::device_post)
                    .middleware(Authenticate);
                // RP-initiated logout (OIDC) needs no session auth:
                // the id_token_hint identifies the session. The
                // session-management iframe needs the session cookie,
                // so it lives in the web group too, without
                // `Authenticate`. Consent revocation is a session
                // action, like the authorize page.
                route.get(&format!("{prefix}/logout"), crate::http::logout);
                route.get(
                    &format!("{prefix}/check_session"),
                    crate::http::check_session,
                );
                route
                    .post(
                        &format!("{prefix}/consent/revoke"),
                        crate::http::consent_revoke,
                    )
                    .middleware(Authenticate);
                // User-facing token management (session auth, JSON
                // API — the app builds its settings UI on top of
                // it): the user's own tokens and authorized apps.
                route
                    .get(&format!("{prefix}/tokens"), crate::http::user_tokens)
                    .middleware(Authenticate);
                route
                    .post(
                        &format!("{prefix}/tokens/{{id}}/revoke"),
                        crate::http::user_token_revoke,
                    )
                    .middleware(Authenticate);
                route
                    .get(
                        &format!("{prefix}/authorized-apps"),
                        crate::http::authorized_apps,
                    )
                    .middleware(Authenticate);
                route
                    .post(
                        &format!("{prefix}/authorized-apps/{{client_id}}/revoke"),
                        crate::http::authorized_app_revoke,
                    )
                    .middleware(Authenticate);
            });
            let prefix = config.prefix.clone();
            let rate_limit = config.token_rate_limit_per_minute;
            let throttle = if rate_limit > 0 {
                Some(Throttle::per_minute(rate_limit))
            } else {
                None
            };
            // The token endpoints take no middleware group: they are
            // machine-to-machine routes, with no session and no CSRF
            // check. (The `api` group would prefix them with `/api`.)
            // They are throttled per client (by IP address) so a
            // stolen client id cannot be brute-forced without limit
            // (A-M4). A limit of 0 disables the throttle.
            app.routing().routes(move |route| {
                apply_throttle(
                    route.post(&format!("{prefix}/token"), crate::http::token),
                    throttle.as_ref(),
                );
                apply_throttle(
                    route.post(&format!("{prefix}/revoke"), crate::http::revoke),
                    throttle.as_ref(),
                );
                apply_throttle(
                    route.post(&format!("{prefix}/introspect"), crate::http::introspect),
                    throttle.as_ref(),
                );
                // The device code endpoint is client-authenticated
                // like the token endpoint, and throttled the same
                // way (a stolen client id cannot mint device
                // codes without limit).
                apply_throttle(
                    route.post(&format!("{prefix}/device/code"), crate::http::device_code),
                    throttle.as_ref(),
                );
                // The pushed authorization request endpoint
                // (RFC 9126) is client-authenticated like the
                // token endpoint, and throttled the same way.
                apply_throttle(
                    route.post(&format!("{prefix}/par"), crate::http::par),
                    throttle.as_ref(),
                );
            });
            // The JWKS lives at the app root, not under the package
            // prefix: `/.well-known/jwks.json` is the standard
            // location (RFC 8414 §3). It is public metadata — no
            // authentication, no throttle. The RFC 8414 metadata
            // lives next to the OIDC discovery document.
            app.routing().routes(|route| {
                route.get("/.well-known/jwks.json", crate::http::jwks);
                route.get("/.well-known/openid-configuration", crate::http::discovery);
                route.get(
                    "/.well-known/oauth-authorization-server",
                    crate::http::oauth_metadata,
                );
            });
            // UserInfo is a bearer-authenticated API route, like the
            // token endpoints: no session, no CSRF check. It answers
            // both GET and POST (OIDC Core §5.3).
            let prefix = config.prefix.clone();
            app.routing().routes(move |route| {
                route.get(&format!("{prefix}/userinfo"), crate::http::userinfo);
                route.post(&format!("{prefix}/userinfo"), crate::http::userinfo);
            });
            // Dynamic registration (RFC 7591/7592) and CIBA
            // (CIBA Core §7.1) are client-authenticated API routes,
            // throttled like the token endpoint. The admin API is
            // gated by its own token (see `admin_gate`); it is a
            // JSON API, not an HTML dashboard.
            let prefix = config.prefix.clone();
            let rate_limit = config.token_rate_limit_per_minute;
            let throttle = if rate_limit > 0 {
                Some(Throttle::per_minute(rate_limit))
            } else {
                None
            };
            app.routing().routes(move |route| {
                apply_throttle(
                    route.post(&format!("{prefix}/register"), crate::http::register),
                    throttle.as_ref(),
                );
                apply_throttle(
                    route.post(&format!("{prefix}/bc-authorize"), crate::http::bc_authorize),
                    throttle.as_ref(),
                );
                // The per-client registration routes (RFC 7592)
                // are client-authenticated like the register
                // endpoint, and throttled the same way — a
                // stolen registration token must not let an
                // attacker read or delete the client without
                // limit.
                apply_throttle(
                    route.get(
                        &format!("{prefix}/register/{{client_id}}"),
                        crate::http::register_get,
                    ),
                    throttle.as_ref(),
                );
                apply_throttle(
                    route.put(
                        &format!("{prefix}/register/{{client_id}}"),
                        crate::http::register_update,
                    ),
                    throttle.as_ref(),
                );
                apply_throttle(
                    route.delete(
                        &format!("{prefix}/register/{{client_id}}"),
                        crate::http::register_delete,
                    ),
                    throttle.as_ref(),
                );
                // The admin API is gated by its own token (see
                // `admin_gate`), but it is still throttled like the
                // other client-authenticated endpoints so a stolen
                // admin token cannot be exercised without limit.
                apply_throttle(
                    route.get(
                        &format!("{prefix}/admin/clients"),
                        crate::http::admin_clients,
                    ),
                    throttle.as_ref(),
                );
                apply_throttle(
                    route.get(&format!("{prefix}/admin/tokens"), crate::http::admin_tokens),
                    throttle.as_ref(),
                );
                apply_throttle(
                    route.get(&format!("{prefix}/admin/stats"), crate::http::admin_stats),
                    throttle.as_ref(),
                );
                apply_throttle(
                    route.get(&format!("{prefix}/admin/audit"), crate::http::admin_audit),
                    throttle.as_ref(),
                );
            });
        }

        app.views()
            .namespace("passport", laravel::embed!("resources/views"));

        app.commands().add::<CreateClient>().add::<CreateToken>();

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}
