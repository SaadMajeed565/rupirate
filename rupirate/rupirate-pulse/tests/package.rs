#[cfg(feature = "requests")]
use laravel::http::{Response, StatusCode};
#[cfg(feature = "requests")]
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::Application;
#[cfg(feature = "requests")]
use rupirate_pulse::record_pulse;
use rupirate_pulse::{Pulse, PulseServiceProvider};

const TOKEN: &str = "test-pulse-token-123456";

#[cfg(feature = "requests")]
async fn page() -> &'static str {
    "ok"
}

#[cfg(feature = "requests")]
async fn boom() -> Response {
    Response::new("broken").with_status(StatusCode::INTERNAL_SERVER_ERROR)
}

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SESSION_DRIVER", "memory")
        .with_env("PULSE_DASHBOARD_ENABLED", "true")
        .with_env("PULSE_ACCESS_TOKEN", TOKEN)
        .with_env("PULSE_SLOW_ROUTE_MS", "1")
        .with_env("PULSE_SLOW_QUERY_MS", "1")
        .with_env("PULSE_FLUSH_SECONDS", "0")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PulseServiceProvider);
        })
        .with_routing(|routing, _| {
            #[cfg(feature = "requests")]
            routing.routes(|route: &mut Router| {
                route.get("/dashboard", page).middleware(record_pulse);
                route.get("/users/{id}", page).middleware(record_pulse);
                route.get("/boom", boom).middleware(record_pulse);
            });
            #[cfg(not(feature = "requests"))]
            let _ = routing;
        })
        .create()
}

fn create_dashboard_off() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SESSION_DRIVER", "memory")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PulseServiceProvider);
        })
        .create()
}

#[cfg(feature = "requests")]
#[laravel::test(app = create)]
async fn middleware_records_usage_slow_routes_and_exceptions(app: Application) {
    app.get("/dashboard").await.assert_ok();
    app.get("/users/42").await.assert_ok();
    app.get("/users/43").await.assert_ok();
    app.get("/boom").await.assert_status(500);

    let pulse = app.resolve::<Pulse>().await;
    let summary = pulse.summary(3600).await.unwrap();
    assert_eq!(summary.total_requests, 4);
    assert_eq!(summary.total_exceptions, 1);
    // Identifier segments collapse: both user requests aggregate
    // under one normalized key, and no raw ID is stored.
    let users = summary
        .routes
        .iter()
        .find(|totals| totals.key.contains("/users/"))
        .unwrap();
    assert_eq!(users.key, "GET /users/{id}");
    assert_eq!(users.count, 2);
    assert!(summary
        .exceptions
        .iter()
        .any(|totals| totals.key == "GET /boom 500"));
    assert!(!summary.slow_routes.is_empty());
}

#[cfg(feature = "queries")]
#[laravel::test(app = create)]
async fn slow_queries_record_by_fingerprint_without_literals(app: Application) {
    // A recursive CTE that takes real time, with a literal that
    // must not reach storage.
    let rows: Vec<(i64,)> = laravel::db::query!(
        "WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt WHERE x < 200000) SELECT count(*) FROM cnt WHERE x != 424242"
    )
    .select_as()
    .await
    .unwrap();
    assert_eq!(rows[0].0, 200_000);

    let pulse = app.resolve::<Pulse>().await;
    let summary = pulse.summary(3600).await.unwrap();
    assert!(
        summary
            .slow_queries
            .iter()
            .any(|totals| totals.key.contains("RECURSIVE")),
        "{:?}",
        summary.slow_queries
    );
    for totals in &summary.slow_queries {
        assert!(!totals.key.contains("424242"), "{}", totals.key);
        assert!(!totals.key.contains("200000"), "{}", totals.key);
    }
}

#[laravel::test(app = create)]
async fn dashboard_requires_token(app: Application) {
    app.get("/pulse").await.assert_status(403);
    app.get("/pulse")
        .header("x-pulse-token", "wrong-token-value-1234")
        .await
        .assert_status(403);
    app.get("/pulse")
        .header("x-pulse-token", TOKEN)
        .await
        .assert_ok();
    let summary = app
        .get("/pulse/api/summary")
        .header("x-pulse-token", TOKEN)
        .await;
    summary.assert_ok();
    assert!(summary.text().contains("queues"), "{}", summary.text());
    assert!(summary.text().contains("server"), "{}", summary.text());
}

#[laravel::test(app = create_dashboard_off)]
async fn dashboard_is_absent_by_default(app: Application) {
    app.get("/pulse")
        .header("x-pulse-token", TOKEN)
        .await
        .assert_status(404);
}

#[laravel::test(app = create)]
async fn aggregates_prune_by_retention(app: Application) {
    let pulse = app.resolve::<Pulse>().await;
    pulse.push(
        rupirate_pulse::aggregates::kind::ROUTE,
        "GET /dashboard".to_owned(),
        5,
    );
    pulse.flush().await.unwrap();
    assert_eq!(pulse.aggregates().prune().await.unwrap(), 0);
    let summary = pulse.summary(3600).await.unwrap();
    assert_eq!(summary.total_requests, 1);
}
