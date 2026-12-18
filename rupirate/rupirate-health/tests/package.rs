use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_health::{CheckOutcome, CustomCheck, Health, HealthServiceProvider, Status};

const TOKEN: &str = "test-health-token-123456";

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SESSION_DRIVER", "memory")
        .with_env("HEALTH_ACCESS_TOKEN", TOKEN)
        .with_env("HEALTH_CHECKS", "database,cache,queue,disk,environment")
        .with_env("HEALTH_ENV_VARS", "PATH,RUPIRATE_HEALTH_MISSING_VAR")
        .with_env("HEALTH_CACHE_SECONDS", "0")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(HealthServiceProvider);
        })
        .create()
}

fn create_endpoint_off() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SESSION_DRIVER", "memory")
        .with_env("HEALTH_ENDPOINT_ENABLED", "false")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(HealthServiceProvider);
        })
        .create()
}

#[laravel::test(app = create)]
async fn built_in_checks_run_against_the_framework(app: Application) {
    let health = app.resolve::<Health>().await;
    assert_eq!(
        health.check_names(),
        ["database", "cache", "queue", "disk", "environment"]
    );
    let report = health.run().await;
    assert_eq!(report.result("database").unwrap().status, Status::Ok);
    assert_eq!(report.result("cache").unwrap().status, Status::Ok);
    assert_eq!(report.result("disk").unwrap().status, Status::Ok);
    // The missing variable is named; its (absent) value and the
    // present variable's value never appear.
    let environment = report.result("environment").unwrap();
    assert_eq!(environment.status, Status::Failed);
    assert_eq!(
        environment.meta.get("missing").map(String::as_str),
        Some("RUPIRATE_HEALTH_MISSING_VAR")
    );
    // Queue depth may warn when the driver cannot count; it must
    // never silently pass without a verdict.
    assert!(report.result("queue").is_some());
}

#[laravel::test(app = create)]
async fn endpoint_is_redacted_by_default_and_detailed_with_token(app: Application) {
    let public = app.get("/health").await;
    public.assert_status(503);
    let body = public.text();
    assert!(body.contains("\"database\""), "{body}");
    assert!(body.contains("\"failed\""), "{body}");
    assert!(!body.contains("message"), "{body}");
    assert!(!body.contains("duration"), "{body}");
    assert!(!body.contains("RUPIRATE_HEALTH_MISSING_VAR"), "{body}");

    let wrong = app
        .get("/health")
        .header("x-health-token", "wrong-token-value-1234")
        .await;
    assert!(!wrong.text().contains("message"), "{}", wrong.text());

    let detailed = app.get("/health").header("x-health-token", TOKEN).await;
    detailed.assert_status(503);
    let body = detailed.text();
    assert!(body.contains("duration_ms"), "{body}");
    assert!(body.contains("RUPIRATE_HEALTH_MISSING_VAR"), "{body}");
}

#[laravel::test(app = create_endpoint_off)]
async fn endpoint_can_be_disabled(app: Application) {
    app.get("/health").await.assert_status(404);
}

#[laravel::test(app = create)]
async fn results_are_stored_read_back_and_pruned(app: Application) {
    let health = app.resolve::<Health>().await;
    health
        .register(CustomCheck::new("custom", |_| async {
            CheckOutcome::failed("custom failure")
        }))
        .unwrap();
    let report = health.run().await;
    health.results().record(&report).await.unwrap();

    let latest = health.results().latest().await.unwrap();
    assert_eq!(latest["custom"].status(), Status::Failed);
    assert_eq!(latest["database"].status(), Status::Ok);

    let history = health.results().history("custom", 10).await.unwrap();
    assert_eq!(history.len(), 1);
    let failures = health
        .results()
        .failure_count("custom", report.checked_at - 60)
        .await
        .unwrap();
    assert_eq!(failures, 1);

    // Nothing is old enough to prune yet.
    assert_eq!(health.results().prune().await.unwrap(), 0);
}
