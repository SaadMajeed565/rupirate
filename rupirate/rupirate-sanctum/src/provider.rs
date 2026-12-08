use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::http::{Json, Request, Response, StatusCode};

use crate::config::SanctumConfig;
use crate::Sanctum;

// Laravel Rust 0.2: `migrations!` is a module-level declaration.
laravel::db::migrations!(fn migrations = "database/migrations");

/// Entry point for the sanctum package.
///
/// Install it in an application with:
///
/// ```no_run
/// use laravel::Application;
///
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_sanctum::SanctumServiceProvider);
/// });
/// ```
///
/// The provider registers the `Sanctum` singleton, the
/// `sanctum:prune-expired` command, the `personal_access_tokens`
/// table migration, and — when `routes` is on (the default) — the
/// `GET /{prefix}/csrf-cookie` endpoint for SPAs. The guard is per
/// user type, so the application registers it as a service itself
/// (see [`crate::SanctumGuard`]).
pub struct SanctumServiceProvider;

impl ServiceProvider for SanctumServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            Ok(Sanctum::new(
                app.config().section::<SanctumConfig>().clone(),
            ))
        });

        // Command structs are not auto-discovered (only
        // `#[command]` functions are), so the prune command is
        // registered explicitly.
        app.commands().add::<crate::commands::PruneExpired>();

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));

        app.migrations().add(migrations());

        let config = app.config().section::<SanctumConfig>().clone();
        if config.routes {
            // The prefix is `sanctum` by default; accept a leading
            // slash too, so `/sanctum` and `sanctum` both work.
            let prefix = config.prefix.trim_start_matches('/').to_owned();
            // A web route, so the session is started and the
            // framework's CSRF middleware sets the XSRF-TOKEN cookie
            // on the response. The handler itself only returns the
            // 204: the cookie is the point.
            app.routing().web(move |route| {
                route.get(&format!("/{prefix}/csrf-cookie"), csrf_cookie);
            });
        }
    }
}

/// The CSRF-cookie endpoint for SPAs (upstream Laravel's
/// `CsrfCookieController`). A first-party SPA calls it before
/// logging in: the response sets the `XSRF-TOKEN` cookie, and the
/// SPA sends that token back in an `X-XSRF-TOKEN` header on
/// state-changing requests. Returns an empty 204, or a JSON 204
/// when the request wants JSON.
async fn csrf_cookie(request: Request) -> Response {
    if request.wants_json() {
        Response::new(Json(serde_json::json!([]))).with_status(StatusCode::NO_CONTENT)
    } else {
        Response::new("").with_status(StatusCode::NO_CONTENT)
    }
}
