//! Queue operations (the former rupirate-horizon) inside pulse:
//! throughput metrics, the failed-job dashboard endpoints, retry
//! and delete, and queue depths, all behind the one pulse gate.
#![cfg(feature = "queues")]

use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_pulse::{Pulse, PulseServiceProvider};

const TOKEN: &str = "test-pulse-token-123456";
const WRITE_TOKEN: &str = "test-pulse-write-token-123456";

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SESSION_DRIVER", "memory")
        .with_env("PULSE_DASHBOARD_ENABLED", "true")
        .with_env("PULSE_ACCESS_TOKEN", TOKEN)
        .with_env("PULSE_DASHBOARD_WRITE_TOKEN", WRITE_TOKEN)
        .with_env("PULSE_RETRY_CONNECTION", "database")
        .with_env("PULSE_QUEUES", "database:default,database:emails")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PulseServiceProvider);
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

async fn create_queue_tables() {
    laravel::db::query!(
        "CREATE TABLE IF NOT EXISTS jobs (id INTEGER PRIMARY KEY AUTOINCREMENT, queue VARCHAR(255) NOT NULL, payload TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, reserved_at DATETIME, available_at DATETIME NOT NULL, created_at DATETIME NOT NULL)"
    )
    .statement()
    .await
    .unwrap();
    laravel::db::query!(
        "CREATE TABLE IF NOT EXISTS failed_jobs (id INTEGER PRIMARY KEY AUTOINCREMENT, job_id VARCHAR(255) NOT NULL, connection VARCHAR(255) NOT NULL, queue VARCHAR(255) NOT NULL, payload TEXT NOT NULL, error TEXT NOT NULL, failed_at DATETIME NOT NULL)"
    )
    .statement()
    .await
    .unwrap();
}

async fn seed_failed_job(id: &str, connection: &str, queue: &str) {
    let payload = r#"{"job":"SendInvoice","data":{"invoice_id":42,"email":"ada@example.com","secret":"hunter2"}}"#;
    let error = "<script>alert(1)</script> invoice failed for ada@example.com";
    laravel::db::query!(
        "INSERT INTO failed_jobs (job_id, connection, queue, payload, error, failed_at) VALUES ({id}, {connection}, {queue}, {payload}, {error}, CURRENT_TIMESTAMP)"
    )
    .insert()
    .await
    .unwrap();
}

#[laravel::test(app = create)]
async fn metrics_record_aggregate_and_prune(app: Application) {
    let pulse = app.resolve::<Pulse>().await;
    let now = rupirate_pulse::aggregates::now();
    for _ in 0..3 {
        pulse
            .job_metrics()
            .record_attempt("database", "emails", "SendInvoice", "succeeded", 120, now)
            .await
            .unwrap();
    }
    pulse
        .job_metrics()
        .record_attempt("database", "emails", "SendInvoice", "failed", 300, now)
        .await
        .unwrap();
    // An old bucket past retention.
    pulse
        .job_metrics()
        .record_attempt(
            "database",
            "emails",
            "SendInvoice",
            "succeeded",
            10,
            now - 30 * 86_400,
        )
        .await
        .unwrap();

    let summary = pulse.job_metrics().summary(3600).await.unwrap();
    assert_eq!(summary.totals.attempts, 4);
    assert_eq!(summary.totals.succeeded, 3);
    assert_eq!(summary.totals.failed, 1);
    assert_eq!(summary.queues["database:emails"].attempts, 4);
    assert_eq!(summary.jobs["SendInvoice"].max_duration_ms, 300);

    let pruned = pulse.job_metrics().prune().await.unwrap();
    assert_eq!(pruned, 1);
}

#[laravel::test(app = create)]
async fn dashboard_requires_token_and_redacts_payloads(app: Application) {
    create_queue_tables().await;
    seed_failed_job("job-1", "database", "emails").await;

    let refused = app.get("/pulse/api/failed").await;
    refused.assert_status(403);
    let wrong = app
        .get("/pulse/api/failed")
        .header("x-pulse-token", "wrong-token-value-1234")
        .await;
    wrong.assert_status(403);

    let allowed = app
        .get("/pulse/api/failed")
        .header("x-pulse-token", TOKEN)
        .await;
    allowed.assert_ok();
    let body = allowed.text();
    assert!(body.contains("SendInvoice"), "{body}");
    assert!(body.contains("invoice_id"), "{body}");
    assert!(!body.contains("hunter2"), "{body}");
    assert!(!body.contains("ada@example.com"), "{body}");

    let summary = app
        .get("/pulse/api/summary")
        .header("x-pulse-token", TOKEN)
        .await;
    summary.assert_ok();
    assert!(summary.text().contains("database"), "{}", summary.text());
}

#[laravel::test(app = create)]
async fn dashboard_page_escapes_job_data(app: Application) {
    create_queue_tables().await;
    seed_failed_job("job-xss", "database", "emails").await;
    let page = app.get("/pulse").header("x-pulse-token", TOKEN).await;
    page.assert_ok();
    let body = page.text();
    assert!(!body.contains("<script>alert(1)</script>"), "{body}");
    assert!(body.contains("&lt;script&gt;"), "{body}");
}

#[laravel::test(app = create_dashboard_off)]
async fn dashboard_is_absent_by_default(app: Application) {
    let response = app.get("/pulse").header("x-pulse-token", TOKEN).await;
    response.assert_status(404);
}

#[laravel::test(app = create)]
async fn failed_job_retry_and_delete(app: Application) {
    create_queue_tables().await;
    seed_failed_job("job-retry", "database", "emails").await;
    seed_failed_job("job-redis", "redis", "emails").await;
    let pulse = app.resolve::<Pulse>().await;

    // A connection that is not the retry connection is refused.
    assert!(pulse.failed_jobs().retry("job-redis").await.is_err());
    assert!(pulse.failed_jobs().retry("missing").await.is_err());

    pulse.failed_jobs().retry("job-retry").await.unwrap();
    assert!(pulse
        .failed_jobs()
        .find("job-retry")
        .await
        .unwrap()
        .is_none());
    let queued: Vec<(String, i64)> = laravel::db::query!("SELECT queue, attempts FROM jobs")
        .select_as()
        .await
        .unwrap();
    assert_eq!(queued, vec![("emails".to_owned(), 0)]);

    // Retry through the dashboard endpoint, then delete. The read
    // token alone must not authorize either mutation.
    seed_failed_job("job-http", "database", "default").await;
    app.post("/pulse/api/failed/job-http/retry")
        .header("x-pulse-token", TOKEN)
        .form([("x", "y")])
        .await
        .assert_status(403);
    let retried = app
        .post("/pulse/api/failed/job-http/retry")
        .header("x-pulse-token", TOKEN)
        .header("x-pulse-write-token", WRITE_TOKEN)
        .form([("x", "y")])
        .await;
    retried.assert_ok();
    let deleted = app
        .delete("/pulse/api/failed/job-redis")
        .header("x-pulse-token", TOKEN)
        .header("x-pulse-write-token", WRITE_TOKEN)
        .await;
    deleted.assert_ok();
    assert_eq!(pulse.failed_jobs().count().await.unwrap(), 0);
}

#[laravel::test(app = create)]
async fn queue_depths_come_from_the_framework(app: Application) {
    create_queue_tables().await;
    let pulse = app.resolve::<Pulse>().await;
    let depths = pulse.queues().depths().await;
    assert_eq!(depths.len(), 2);
    assert_eq!(depths[0].connection, "database");
    assert_eq!(depths[0].pending, Some(0));
}

#[laravel::test(app = create)]
async fn failed_job_retry_rolls_back_when_insert_fails(app: Application) {
    create_queue_tables().await;
    seed_failed_job("job-rollback", "database", "emails").await;
    laravel::db::query!("DROP TABLE jobs")
        .statement()
        .await
        .unwrap();
    let pulse = app.resolve::<Pulse>().await;
    assert!(pulse.failed_jobs().retry("job-rollback").await.is_err());
    // Claim and insert are one transaction: the failed row survives.
    assert!(pulse
        .failed_jobs()
        .find("job-rollback")
        .await
        .unwrap()
        .is_some());
}
