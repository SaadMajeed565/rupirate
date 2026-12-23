use laravel::http::StatusCode;
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::Application;
use rupirate_scramble::{Operation, Scramble, ScrambleServiceProvider};
use serde::Serialize;

async fn list_users() -> &'static str {
    "users"
}

async fn show_user() -> &'static str {
    "user"
}

async fn store_user() -> &'static str {
    "created"
}

/// Minimal test application: testing env, the scramble provider, and three
/// API routes (one with a path parameter).
fn create() -> Application {
    std::env::set_var("SCRAMBLE_SERVE_DOCS", "true");
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(ScrambleServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.get("/users", list_users);
                route.get("/users/{id}", show_user);
                route.post("/users", store_user);
            });
        })
        .create()
}

#[derive(Serialize, schemars::JsonSchema)]
struct Address {
    street: String,
    city: String,
}

#[derive(Serialize, schemars::JsonSchema)]
struct CreateUser {
    name: String,
    email: String,
}

#[derive(Serialize, schemars::JsonSchema)]
struct User {
    id: i64,
    name: String,
    address: Address,
}

#[laravel::test(app = create)]
async fn document_lists_every_route(app: Application) {
    let scramble = app.resolve::<Scramble>().await;
    let document = scramble.document(&app);

    assert_eq!(document.info.title, "API Documentation");
    assert!(document.paths.contains_key("/api/users"));
    assert!(document.paths.contains_key("/api/users/{id}"));
    // The framework's health route is excluded by default.
    assert!(!document.paths.contains_key("/up"));

    let show = document.paths["/api/users/{id}"].get.as_ref().unwrap();
    assert_eq!(show.parameters.len(), 1);
    assert_eq!(show.parameters[0].name, "id");
    assert!(show.operation_id.is_some());
}

#[laravel::test(app = create)]
async fn registered_metadata_enriches_the_document(app: Application) {
    let scramble = app.resolve::<Scramble>().await;
    scramble.operation(
        "package::store_user",
        Operation::new()
            .summary("Create a user")
            .tag("users")
            .request_body::<CreateUser>()
            .responds::<User>(201, "Created"),
    );
    let document = scramble.document(&app);

    let store = document.paths["/api/users"].post.as_ref().unwrap();
    assert_eq!(store.summary.as_deref(), Some("Create a user"));
    assert_eq!(store.tags, vec!["users"]);
    assert!(store.responses.contains_key("201"));

    let json = document.to_json().expect("openapi document serializes");
    // The nested `Address` schema is hoisted into components, referenced
    // from the `User` schema.
    assert!(json.contains("#/components/schemas/Address"));
    assert!(json.contains("\"title\": \"CreateUser\""));
}

#[laravel::test(app = create)]
async fn export_command_writes_the_document(app: Application) {
    let dir = std::env::temp_dir().join(format!("rupirate-scramble-export-{}", std::process::id()));
    let output = dir.join("openapi.json");
    let _ = std::fs::remove_dir_all(&dir);

    app.command(&format!("scramble:export --output {}", output.display()))
        .await
        .assert_successful();

    let text = std::fs::read_to_string(&output).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["openapi"], "3.1.0");
    assert!(value["paths"]["/api/users"].is_object());
    assert!(value["paths"]["/api/users/{id}"].is_object());

    let _ = std::fs::remove_dir_all(&dir);
}

#[laravel::test(app = create)]
async fn live_json_route_answers_503_before_a_snapshot(app: Application) {
    let response = app.get("/docs/api.json").await;
    response.assert_status(StatusCode::SERVICE_UNAVAILABLE);
    assert!(response.text().contains("snapshot"));
}

#[laravel::test(app = create)]
async fn live_ui_route_answers_503_before_a_snapshot(app: Application) {
    let response = app.get("/docs/api").await;
    response.assert_status(StatusCode::SERVICE_UNAVAILABLE);
}

#[laravel::test(app = create)]
async fn live_routes_serve_the_snapshot(app: Application) {
    let scramble = app.resolve::<Scramble>().await;
    scramble.snapshot(&app);

    let json = app.get("/docs/api.json").await;
    json.assert_successful();
    json.assert_header("content-type", "application/json");
    let value: serde_json::Value = serde_json::from_str(&json.text()).unwrap();
    assert_eq!(value["openapi"], "3.1.0");
    assert!(value["paths"]["/api/users"].is_object());
    assert!(value["paths"]["/api/users/{id}"].is_object());

    let ui = app.get("/docs/api").await;
    ui.assert_successful();
    ui.assert_header("content-type", "text/html; charset=utf-8");
    let page = ui.text();
    assert!(page.contains("type=\"application/json\""));
    assert!(page.contains("\"openapi\": \"3.1.0\""));
    assert!(page.contains("/api/users"));
}

#[laravel::test(app = create)]
async fn docs_routes_are_excluded_from_the_document(app: Application) {
    let scramble = app.resolve::<Scramble>().await;
    let document = scramble.document(&app);

    assert!(document.paths.contains_key("/api/users"));
    assert!(!document.paths.keys().any(|path| path.starts_with("/docs")));
    assert!(app
        .routes()
        .iter()
        .any(|route| route.uri == "/docs/api.json"));
    assert!(app.routes().iter().any(|route| route.uri == "/docs/api"));
}

#[laravel::test(app = create)]
async fn snapshot_refresh_picks_up_later_metadata(app: Application) {
    let scramble = app.resolve::<Scramble>().await;
    scramble.snapshot(&app);

    let before = app.get("/docs/api.json").await;
    assert!(!before.text().contains("Create a user"));

    scramble.operation(
        "package::store_user",
        Operation::new().summary("Create a user"),
    );
    scramble.snapshot(&app);

    let after = app.get("/docs/api.json").await;
    assert!(after.text().contains("Create a user"));
}

#[laravel::test(app = create)]
async fn export_ui_writes_a_docs_page(app: Application) {
    let dir = std::env::temp_dir().join(format!("rupirate-scramble-ui-{}", std::process::id()));
    let output = dir.join("openapi.json");
    let _ = std::fs::remove_dir_all(&dir);

    app.command(&format!(
        "scramble:export --output {} --ui",
        output.display()
    ))
    .await
    .assert_successful();

    let page = std::fs::read_to_string(dir.join("docs.html")).unwrap();
    assert!(page.contains("openapi.json"));
    assert!(page.contains("api-reference"));

    let _ = std::fs::remove_dir_all(&dir);
}
