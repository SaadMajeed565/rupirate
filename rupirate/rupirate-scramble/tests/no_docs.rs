//! The provider with live docs switched off. A separate test binary so
//! the environment variable cannot leak into other tests.

use laravel::http::StatusCode;
use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_scramble::ScrambleServiceProvider;

async fn list_users() -> &'static str {
    "users"
}

fn create() -> Application {
    std::env::set_var("SCRAMBLE_SERVE_DOCS", "false");
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(ScrambleServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.get("/users", list_users);
            });
        })
        .create()
}

#[laravel::test(app = create)]
async fn no_docs_routes_are_registered_when_serving_is_off(app: Application) {
    assert!(!app
        .routes()
        .iter()
        .any(|route| route.uri == "/docs/api.json"));
    assert!(!app.routes().iter().any(|route| route.uri == "/docs/api"));

    let response = app.get("/docs/api.json").await;
    response.assert_status(StatusCode::NOT_FOUND);
}

#[laravel::test(app = create)]
async fn the_api_still_works_with_docs_off(app: Application) {
    let response = app.get("/api/users").await;
    response.assert_successful();
    assert_eq!(response.text(), "users");
}
