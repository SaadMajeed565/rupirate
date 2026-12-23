//! Concept-class API tests (query / cleaner / batch / builder /
//! model events) and the Phase A hostile fixes: bounded fields,
//! subject/causer pair validation, and the `--days 0` force guard.
#![allow(deprecated)] // the deprecated flat shims stay covered by these tests

use laravel::testing::MakesConsoleRequests;
use laravel::Application;
use rupirate_activitylog::{ActivityLogConfig, ActivityLogServiceProvider, ActivityLogger};
use serde_json::json;

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(ActivityLogServiceProvider);
        })
        .create()
}

#[laravel::test(app = create)]
async fn query_combines_filters(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    logger
        .log("updated post")
        .performed_on("post", 7)
        .caused_by("user", 3)
        .event("updated")
        .in_log("moderation")
        .save()
        .await
        .unwrap();
    logger
        .log("updated post again")
        .performed_on("post", 7)
        .caused_by("user", 4)
        .event("updated")
        .save()
        .await
        .unwrap();
    logger
        .log("nightly cleanup")
        .event("cleanup")
        .by_anonymous()
        .save()
        .await
        .unwrap();

    // Combined filters AND together.
    let found = logger
        .query()
        .subject("post", 7)
        .causer("user", 3)
        .event("updated")
        .in_log("moderation")
        .get()
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].description, "updated post");

    assert_eq!(logger.query().subject("post", 7).count().await.unwrap(), 2);
    assert_eq!(
        logger
            .query()
            .subject("post", 7)
            .first()
            .await
            .unwrap()
            .unwrap()
            .description,
        "updated post again"
    );
    assert_eq!(
        logger
            .query()
            .subject("post", 7)
            .oldest_first()
            .first()
            .await
            .unwrap()
            .unwrap()
            .description,
        "updated post"
    );
    // Paging: newest first, skip one.
    let page = logger
        .query()
        .subject("post", 7)
        .limit(1)
        .offset(1)
        .get()
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].description, "updated post");
    // Anonymous causer filter.
    let anonymous = logger.query().anonymous_causer().get().await.unwrap();
    assert_eq!(anonymous.len(), 1);
    assert_eq!(anonymous[0].description, "nightly cleanup");
}

#[laravel::test(app = create)]
async fn batch_groups_and_reads_back(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    let batch = logger.batch();
    batch
        .log("created post")
        .performed_on("post", 7)
        .save()
        .await
        .unwrap();
    batch
        .log("notified author")
        .caused_by("user", 3)
        .save()
        .await
        .unwrap();
    logger.log("outside").save().await.unwrap();

    assert_eq!(batch.activities(25).await.unwrap().len(), 2);
    assert_eq!(batch.query().count().await.unwrap(), 2);
    let reopened = logger.batch_with_id(batch.uuid());
    assert_eq!(reopened.activities(25).await.unwrap().len(), 2);
}

#[laravel::test(app = create)]
async fn builder_and_cleaner(app: Application) {
    let _ = app;
    let logger = ActivityLogger::builder()
        .default_log("blog")
        .retention_days(90)
        .enabled(true)
        .build();
    assert_eq!(logger.cleaner().retention_days(), 90);
    let activity = logger.log("hello").save().await.unwrap();
    assert_eq!(activity.log_name.as_deref(), Some("blog"));
    assert_eq!(logger.cleaner().older_than_retention().await.unwrap(), 0);
    assert_eq!(logger.cleaner().older_than(0).await.unwrap(), 1);

    let config = ActivityLogConfig {
        default_log: "audit".to_string(),
        retention_days: 30,
        enabled: true,
    };
    let logger = ActivityLogger::from_config(&config);
    assert_eq!(logger.retention_days(), 30);
    let activity = logger.log("from config").save().await.unwrap();
    assert_eq!(activity.log_name.as_deref(), Some("audit"));
}

#[laravel::test(app = create)]
async fn hostile_entries_are_bounded(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;

    // Names fit their string columns (varchar 255 where enforced).
    let long_name = "x".repeat(256);
    assert!(logger.log("x").in_log(&long_name).save().await.is_err());
    assert!(logger
        .log("x")
        .performed_on(&long_name, 1)
        .save()
        .await
        .is_err());
    assert!(logger.log("x").event(&long_name).save().await.is_err());
    assert!(logger.log("x").in_batch(&long_name).save().await.is_err());

    // Description is bounded.
    assert!(logger.log("x".repeat(10_001)).save().await.is_err());

    // Properties are bounded as serialized JSON.
    let huge = "x".repeat(4 * 1024 * 1024 + 1);
    assert!(logger
        .log("x")
        .with_property("blob", json!(huge))
        .save()
        .await
        .is_err());

    // A tap cannot leave half a subject or causer pair.
    assert!(logger
        .log("x")
        .performed_on("post", 7)
        .tap(|draft| draft.subject_id = None)
        .save()
        .await
        .is_err());
    assert!(logger
        .log("x")
        .caused_by("user", 3)
        .tap(|draft| draft.causer_type = None)
        .save()
        .await
        .is_err());

    // Log injection: control characters and empty names never store.
    assert!(logger
        .log("x")
        .in_log("audit\nforged")
        .save()
        .await
        .is_err());
    assert!(logger.log("x").event("").save().await.is_err());
    // A description's control characters (newline, escape) are
    // stripped to spaces instead of forging a second log line.
    let stripped = logger
        .log("bad\u{1b}[31mred\nforged entry")
        .save()
        .await
        .unwrap();
    assert!(!stripped.description.chars().any(|c| c.is_control()));
    assert!(logger
        .log("x")
        .with_property("key\nforged", json!(1))
        .save()
        .await
        .is_err());
    // Deeply nested properties are refused before serialization.
    let mut nested = json!(1);
    for _ in 0..40 {
        nested = json!({ "a": nested });
    }
    assert!(logger
        .log("x")
        .with_properties(nested)
        .save()
        .await
        .is_err());

    // Nothing hostile was stored beyond the stripped description.
    assert_eq!(logger.query().count().await.unwrap(), 1);
}

#[laravel::test(app = create)]
async fn clean_command_zero_days_needs_force(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    logger.log("keep me").save().await.unwrap();

    // --days 0 deletes the whole log: refused without --force.
    app.command("activitylog:clean --days 0")
        .await
        .assert_failed();
    assert_eq!(logger.query().count().await.unwrap(), 1);

    app.command("activitylog:clean --days 0 --force")
        .await
        .assert_successful();
    assert_eq!(logger.query().count().await.unwrap(), 0);
}
