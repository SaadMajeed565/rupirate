//! Hostile-caller tests for rupirate-scramble: hostile route tables,
//! hostile metadata, hostile titles, and collisions with the docs routes.
//! Local code and local test data only; nothing here touches a real app.

use std::collections::HashMap;

use laravel::Application;
use rupirate_scramble::document::{Operation, Parameter};
use rupirate_scramble::generator::{generate, DocumentedRoute};
use rupirate_scramble::{ScrambleConfig, ScrambleServiceProvider};

fn config() -> ScrambleConfig {
    ScrambleConfig {
        title: "Test API".to_owned(),
        version: "1.0.0".to_owned(),
        description: String::new(),
        servers: String::new(),
        output_path: "openapi.json".to_owned(),
        exclude_paths: "/docs,/docs/*,/up".to_owned(),
        bearer_auth: false,
        ui_title: "Test API".to_owned(),
        serve_docs: true,
        docs_json_path: "/docs/api.json".to_owned(),
        docs_ui_path: "/docs/api".to_owned(),
    }
}

fn route(methods: &[&str], uri: &str, handler: &str) -> DocumentedRoute {
    DocumentedRoute {
        methods: methods.iter().map(|m| m.to_string()).collect(),
        uri: uri.to_owned(),
        handler: handler.to_owned(),
        domain: None,
        middleware: Vec::new(),
    }
}

#[test]
fn a_huge_route_table_generates_without_blowing_up() {
    let routes: Vec<DocumentedRoute> = (0..500)
        .map(|n| {
            route(
                &["GET", "POST"],
                &format!("/api/things/{n}/{{id}}"),
                "things::show",
            )
        })
        .collect();
    let document = generate(&routes, &HashMap::new(), &config());

    assert_eq!(document.paths.len(), 500);
}

#[test]
fn many_optional_parameters_on_many_routes_stay_valid() {
    let routes: Vec<DocumentedRoute> = (0..200)
        .map(|n| {
            route(
                &["GET"],
                &format!("/api/t{n}/{{a?}}/{{b?}}/{{c?}}"),
                "things::show",
            )
        })
        .collect();
    let document = generate(&routes, &HashMap::new(), &config());

    assert_eq!(document.paths.len(), 200 * 8);
    assert!(!document.paths.keys().any(|path| path.contains("?}")));
    let json = document.to_json().unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["openapi"], "3.1.0");
}

#[test]
fn duplicate_custom_operation_ids_are_disambiguated() {
    let routes = [
        route(&["GET"], "/api/a", "a::show"),
        route(&["GET"], "/api/b", "b::show"),
    ];
    let mut operations = HashMap::new();
    operations.insert("a::show".to_owned(), Operation::new().operation_id("show"));
    operations.insert("b::show".to_owned(), Operation::new().operation_id("show"));
    let document = generate(&routes, &operations, &config());

    let first = document.paths["/api/a"].get.as_ref().unwrap();
    let second = document.paths["/api/b"].get.as_ref().unwrap();
    assert_eq!(first.operation_id.as_deref(), Some("show"));
    assert_eq!(second.operation_id.as_deref(), Some("show__2"));
}

#[test]
fn an_exclude_prefix_does_not_swallow_a_longer_name() {
    let routes = [
        route(&["GET"], "/docs", "docs::index"),
        route(&["GET"], "/docsx", "docsx::index"),
        route(&["GET"], "/api/docs", "api::docs"),
    ];
    let document = generate(&routes, &HashMap::new(), &config());

    assert!(!document.paths.contains_key("/docs"));
    assert!(document.paths.contains_key("/docsx"));
    assert!(document.paths.contains_key("/api/docs"));
}

#[test]
fn an_operation_that_requires_bearer_auth_adds_the_scheme() {
    let routes = [route(&["GET"], "/api/users", "users::index")];
    let mut operations = HashMap::new();
    operations.insert(
        "users::index".to_owned(),
        Operation::new().requires_bearer_auth(),
    );
    let document = generate(&routes, &operations, &config());

    let operation = document.paths["/api/users"].get.as_ref().unwrap();
    assert_eq!(operation.security.len(), 1);
    assert!(document
        .components
        .as_ref()
        .unwrap()
        .security_schemes
        .contains_key("bearerAuth"));
    assert!(document.security.is_empty());
}

#[test]
fn a_hostile_title_cannot_break_out_of_the_inline_docs_page() {
    let json = serde_json::json!({
        "openapi": "3.1.0",
        "info": { "title": "</script><script>alert(1)</script>", "version": "1.0.0" },
        "paths": {}
    })
    .to_string();
    let page = rupirate_scramble::ui::docs_page_inline(&json, "</script><script>alert(1)</script>");

    // Only the two real closing tags (the script tag and the page's own
    // script include) may appear; the embedded document must not close
    // the tag early.
    assert_eq!(page.matches("</script>").count(), 2);
    assert!(!page.contains("alert(1)</script>"));

    // The embedded document still parses as JSON.
    let start = page.find("type=\"application/json\">").unwrap() + 24;
    let end = page[start..].find("</script>").unwrap() + start;
    let embedded: serde_json::Value = serde_json::from_str(&page[start..end]).unwrap();
    assert_eq!(
        embedded["info"]["title"],
        "</script><script>alert(1)</script>"
    );
}

#[test]
fn the_export_ui_page_escapes_a_hostile_title_and_file_name() {
    let page = rupirate_scramble::ui::docs_page(
        "\"><script>alert(1)</script>",
        "\"><script>alert(1)</script>",
    );

    assert!(!page.contains("<script>alert(1)</script>"));
    assert!(page.contains("&quot;&gt;&lt;script&gt;"));
}

#[test]
fn a_query_parameter_cannot_shadow_a_path_parameter() {
    let routes = [route(&["GET"], "/api/users/{id}", "users::show")];
    let mut operations = HashMap::new();
    operations.insert(
        "users::show".to_owned(),
        Operation::new().parameter(Parameter::query::<String>("id")),
    );
    let document = generate(&routes, &operations, &config());

    let operation = document.paths["/api/users/{id}"].get.as_ref().unwrap();
    assert_eq!(operation.parameters.len(), 2);
    assert!(operation
        .parameters
        .iter()
        .any(|p| p.name == "id" && p.location == "path" && p.required));
    assert!(operation
        .parameters
        .iter()
        .any(|p| p.name == "id" && p.location == "query"));
}

async fn my_docs() -> &'static str {
    "app docs"
}

#[test]
fn an_app_route_on_the_docs_path_fails_at_startup() {
    std::env::set_var("SCRAMBLE_SERVE_DOCS", "true");
    let error = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(ScrambleServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route| {
                route.get("/docs/api.json", my_docs);
            });
        })
        .try_create()
        .unwrap_err();
    let message = error.to_string();

    assert!(
        message.contains("registered twice"),
        "expected a duplicate-route error, got: {message}"
    );
    assert!(message.contains("/docs/api.json"), "{message}");
}

#[test]
fn an_app_route_on_the_docs_ui_path_fails_at_startup() {
    std::env::set_var("SCRAMBLE_SERVE_DOCS", "true");
    let error = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(ScrambleServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route| {
                route.get("/docs/api", my_docs);
            });
        })
        .try_create()
        .unwrap_err();

    assert!(error.to_string().contains("registered twice"));
}
