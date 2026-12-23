//! Security audit 2026-12-23 (group G): docs routes must not be
//! served by default. Own test binary so the env var is untouched
//! by other tests.

use laravel::Application;
use rupirate_scramble::ScrambleServiceProvider;

// --- Security audit 2026-12-23 (group G) ---

#[laravel::test(app = audit_create_app)]
async fn audit_docs_routes_are_not_served_by_default(app: Application) {
    assert!(
        !app.routes()
            .iter()
            .any(|route| route.uri == "/docs/api.json"),
        "docs JSON route registered by default"
    );
    assert!(
        !app.routes().iter().any(|route| route.uri == "/docs/api"),
        "docs UI route registered by default"
    );
}

fn audit_create_app() -> Application {
    std::env::remove_var("SCRAMBLE_SERVE_DOCS");
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(ScrambleServiceProvider);
        })
        .create()
}
