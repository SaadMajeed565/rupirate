#![allow(deprecated)] // the deprecated flat shims stay covered by these tests
use laravel::container::Inject;
use laravel::event::Event;
use laravel::model::{create, model, update, Changes, Created, Deleted, Updated};
use laravel::testing::MakesConsoleRequests;
use laravel::Application;
use rupirate_activitylog::{ActivityLogServiceProvider, ActivityLogger, LogOptions, LogsActivity};
use serde_json::{json, Map, Value};

/// Minimal test application: testing env, in-memory SQLite, and the
/// activity log provider.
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

/// Same app with logging switched off at config level.
fn create_disabled() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("ACTIVITYLOG_ENABLED", "false")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(ActivityLogServiceProvider);
        })
        .create()
}

/// A model for the end-to-end listener test. Its table is created by
/// raw DDL inside the test, not by a shipped migration.
#[model]
pub struct TestPost {
    pub id: i64,
    pub title: String,
    pub body: String,
    pub views: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl LogsActivity for TestPost {
    fn activity_subject_id(&self) -> i64 {
        self.id
    }

    fn activity_options(&self) -> LogOptions {
        LogOptions::defaults()
            .log_only(["title", "body", "views"])
            .log_only_dirty()
            .dont_submit_empty_logs()
    }
}

/// A model whose options record only deletes, for suppression tests.
#[model]
pub struct QuietPost {
    pub id: i64,
    pub title: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl LogsActivity for QuietPost {
    fn activity_subject_id(&self) -> i64 {
        self.id
    }

    fn activity_options(&self) -> LogOptions {
        LogOptions::defaults().record_events(["deleted"])
    }
}

fn test_post(id: i64, title: &str) -> TestPost {
    TestPost {
        id,
        title: title.to_string(),
        body: "body".to_string(),
        views: 0,
        created_at: laravel::time::Timestamp::UNIX_EPOCH,
        updated_at: laravel::time::Timestamp::UNIX_EPOCH,
        __connection: Default::default(),
    }
}

fn quiet_post(id: i64) -> QuietPost {
    QuietPost {
        id,
        title: "quiet".to_string(),
        created_at: laravel::time::Timestamp::UNIX_EPOCH,
        updated_at: laravel::time::Timestamp::UNIX_EPOCH,
        __connection: Default::default(),
    }
}

async fn log_test_post_created(
    event: Event<Created<TestPost>>,
    logger: Inject<ActivityLogger>,
) -> laravel::Result<()> {
    logger
        .log_model_created(&event.model, Some(("user", 1)))
        .await?;
    Ok(())
}

async fn log_test_post_updated(
    event: Event<Updated<TestPost>>,
    logger: Inject<ActivityLogger>,
) -> laravel::Result<()> {
    logger
        .log_model_updated(&event.model, &event.changes, Some(("user", 1)))
        .await?;
    Ok(())
}

async fn log_test_post_deleted(
    event: Event<Deleted<TestPost>>,
    logger: Inject<ActivityLogger>,
) -> laravel::Result<()> {
    logger
        .log_model_deleted(&event.model, Some(("user", 1)))
        .await?;
    Ok(())
}

/// The listener test app: the three model-event listeners are
/// registered explicitly (no discovery in a test crate).
fn create_with_listeners() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(ActivityLogServiceProvider);
        })
        .with_events(|events, _| {
            events.listen(log_test_post_created);
            events.listen(log_test_post_updated);
            events.listen(log_test_post_deleted);
        })
        .create()
}

async fn create_test_posts_table() {
    laravel::db::query!(
        "CREATE TABLE IF NOT EXISTS test_posts (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, body TEXT NOT NULL, views INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)"
    )
    .statement()
    .await
    .unwrap();
}

#[laravel::test(app = create)]
async fn log_and_query_activities(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;

    let activity = logger
        .log("updated post")
        .performed_on("post", 7)
        .caused_by("user", 3)
        .with_properties(json!({ "attributes": { "title": "New" }, "old": { "title": "Old" } }))
        .event("updated")
        .save()
        .await
        .unwrap();

    assert_eq!(activity.description, "updated post");
    assert_eq!(activity.log_name.as_deref(), Some("default"));
    assert_eq!(activity.subject_type.as_deref(), Some("post"));
    assert_eq!(activity.subject_id, Some(7));
    assert_eq!(activity.causer_type.as_deref(), Some("user"));
    assert_eq!(activity.causer_id, Some(3));
    assert_eq!(activity.event.as_deref(), Some("updated"));
    assert_eq!(activity.attributes().unwrap()["title"], json!("New"));
    assert_eq!(activity.old().unwrap()["title"], json!("Old"));
    assert_eq!(activity.batch_uuid, None);

    assert_eq!(logger.activities_for("post", 7, 10).await.unwrap().len(), 1);
    assert_eq!(logger.activities_for("post", 8, 10).await.unwrap().len(), 0);
    assert_eq!(logger.activities_by("user", 3, 10).await.unwrap().len(), 1);
    assert_eq!(logger.all(10).await.unwrap().len(), 1);
}

#[laravel::test(app = create)]
async fn log_with_changes_diff(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    let old = json!({ "title": "Old", "views": 1 })
        .as_object()
        .unwrap()
        .clone();
    let new = json!({ "title": "New", "views": 1 })
        .as_object()
        .unwrap()
        .clone();

    let activity = logger
        .log("updated post")
        .performed_on("post", 1)
        .with_changes(&old, &new)
        .save()
        .await
        .unwrap();

    assert_eq!(activity.attributes().unwrap()["title"], json!("New"));
    assert_eq!(activity.old().unwrap()["title"], json!("Old"));
    assert!(!activity.attributes().unwrap().contains_key("views"));
}

#[laravel::test(app = create)]
async fn aliases_and_single_property(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;

    let activity = logger
        .log("edited post")
        .on("post", 5)
        .by("user", 9)
        .with_properties(json!({ "ip": "127.0.0.1" }))
        .with_property("reason", json!("typo fix"))
        .save()
        .await
        .unwrap();

    assert_eq!(activity.subject_type.as_deref(), Some("post"));
    assert_eq!(activity.causer_id, Some(9));
    assert_eq!(activity.property("ip"), Some(&json!("127.0.0.1")));
    assert_eq!(activity.property("reason"), Some(&json!("typo fix")));
    assert_eq!(activity.property("missing"), None);

    // Anonymous causer: no causer stored, like upstream's causedByAnonymous.
    let anonymous = logger
        .log("system cleanup")
        .by_anonymous()
        .save()
        .await
        .unwrap();
    assert_eq!(anonymous.causer_type, None);
    assert_eq!(anonymous.causer_id, None);

    // `with_property` on a non-object properties value keeps the
    // caller's object instead of replacing it.
    let scalar = logger
        .log("scalar props")
        .with_properties(json!("just a string"))
        .with_property("key", json!("value"))
        .save()
        .await
        .unwrap();
    assert_eq!(scalar.properties, Some(json!("just a string")));
}

#[laravel::test(app = create)]
async fn log_filters_find_and_delete(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;

    let first = logger
        .log("created post")
        .in_log("posts")
        .event("created")
        .save()
        .await
        .unwrap();
    logger
        .log("deleted post")
        .in_log("posts")
        .event("deleted")
        .save()
        .await
        .unwrap();
    logger
        .log("user logged in")
        .in_log("auth")
        .event("login")
        .save()
        .await
        .unwrap();

    assert_eq!(logger.in_log("posts", 10).await.unwrap().len(), 2);
    assert_eq!(logger.in_log("auth", 10).await.unwrap().len(), 1);
    assert_eq!(logger.in_log("missing", 10).await.unwrap().len(), 0);
    assert_eq!(logger.for_event("deleted", 10).await.unwrap().len(), 1);
    assert_eq!(logger.for_event("login", 10).await.unwrap().len(), 1);

    assert_eq!(logger.find(first.id).await.unwrap().unwrap().id, first.id);
    assert_eq!(logger.find(999_999).await.unwrap(), None);
    assert!(logger.delete(first.id).await.unwrap());
    assert!(!logger.delete(first.id).await.unwrap());
    assert_eq!(logger.all(10).await.unwrap().len(), 2);
}

#[laravel::test(app = create)]
async fn batch_groups_entries(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;

    let batch = ActivityLogger::start_batch();
    assert_ne!(batch, ActivityLogger::start_batch());
    logger
        .log("first in batch")
        .in_batch(&batch)
        .save()
        .await
        .unwrap();
    logger
        .log("second in batch")
        .in_batch(&batch)
        .save()
        .await
        .unwrap();
    logger.log("outside batch").save().await.unwrap();

    let grouped = logger.activities_in_batch(&batch, 10).await.unwrap();
    assert_eq!(grouped.len(), 2);
    assert!(grouped
        .iter()
        .all(|a| a.batch_uuid.as_deref() == Some(batch.as_str())));
    assert_eq!(
        logger
            .activities_in_batch("no-such-batch", 10)
            .await
            .unwrap()
            .len(),
        0
    );
}

#[laravel::test(app = create)]
async fn tap_and_custom_created_at(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;

    let activity = logger
        .log("before tap")
        .created_at(laravel::time::Timestamp::from_second(1_000_000).unwrap())
        .tap(|draft| {
            draft.description = "after tap".to_string();
            draft.properties = Some(json!({ "tapped": true }));
            draft.created_at = Some(laravel::time::Timestamp::from_second(2_000_000).unwrap());
        })
        .save()
        .await
        .unwrap();

    assert_eq!(activity.description, "after tap");
    assert_eq!(activity.property("tapped"), Some(&json!(true)));
    // The tap runs after the earlier builder calls, so it wins on created_at.
    assert_eq!(
        activity.created_at,
        laravel::time::Timestamp::from_second(2_000_000).unwrap()
    );
    assert!(activity.updated_at > activity.created_at);
}

#[laravel::test(app = create)]
async fn query_limits_are_clamped(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    logger.log("one").save().await.unwrap();
    logger.log("two").save().await.unwrap();

    // Zero and negative limits read one row, not zero rows or everything.
    assert_eq!(logger.all(0).await.unwrap().len(), 1);
    assert_eq!(logger.all(-5).await.unwrap().len(), 1);
    assert_eq!(logger.all(5_000).await.unwrap().len(), 2);
}

#[laravel::test(app = create)]
async fn clean_command_removes_old_entries(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    logger.log("recent").save().await.unwrap();
    // Nothing is older than the 365-day retention, so nothing is removed.
    app.command("activitylog:clean").await.assert_successful();
    assert_eq!(logger.all(10).await.unwrap().len(), 1);
    assert_eq!(logger.clean().await.unwrap(), 0);
}

#[laravel::test(app = create)]
async fn clean_deletes_rows_older_than_retention(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    logger.log("recent").save().await.unwrap();

    // Insert a row whose created_at is well past the default 365-day retention.
    let ancient = laravel::time::Timestamp::from_second(1_000_000).unwrap();
    laravel::db::query!(
        "INSERT INTO activity_log (log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at) VALUES ('default', 'ancient', NULL, NULL, NULL, NULL, NULL, NULL, NULL, {ancient}, {ancient})"
    )
    .insert()
    .await
    .unwrap();

    assert_eq!(logger.all(10).await.unwrap().len(), 2);
    assert_eq!(logger.clean().await.unwrap(), 1);
    let remaining = logger.all(10).await.unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].description, "recent");
}

#[laravel::test(app = create)]
async fn clean_command_days_option_overrides_retention(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    logger.log("recent").save().await.unwrap();

    // A row 10 days old survives the 365-day default but not `--days 1`.
    let ten_days_ago =
        laravel::time::Timestamp::from_second(laravel::now().timestamp().as_second() - 10 * 86_400)
            .unwrap();
    laravel::db::query!(
        "INSERT INTO activity_log (log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at) VALUES ('default', 'ten days old', NULL, NULL, NULL, NULL, NULL, NULL, NULL, {ten_days_ago}, {ten_days_ago})"
    )
    .insert()
    .await
    .unwrap();

    app.command("activitylog:clean --days 365")
        .await
        .assert_successful();
    assert_eq!(logger.all(10).await.unwrap().len(), 2);
    app.command("activitylog:clean --days 1")
        .await
        .assert_successful();
    let remaining = logger.all(10).await.unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].description, "recent");
    assert_eq!(logger.clean_older_than(1).await.unwrap(), 0);
}

#[laravel::test(app = create)]
async fn runtime_toggle_blocks_manual_saves(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    assert!(logger.logging_enabled());
    logger.set_logging_enabled(false);
    assert!(!logger.logging_enabled());
    let error = logger.log("blocked").save().await.unwrap_err();
    assert!(error.to_string().contains("disabled"));
    logger.set_logging_enabled(true);
    logger.log("allowed again").save().await.unwrap();
    assert_eq!(logger.all(10).await.unwrap().len(), 1);
}

#[laravel::test(app = create_disabled)]
async fn disabled_config_blocks_logging(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    assert!(!logger.logging_enabled());
    let error = logger.log("blocked").save().await.unwrap_err();
    assert!(error.to_string().contains("disabled"));
    // Automatic model-event logging skips silently instead of failing.
    let logged = logger
        .log_model_created(&test_post(1, "Nope"), None)
        .await
        .unwrap();
    assert!(logged.is_none());
    assert_eq!(logger.all(10).await.unwrap().len(), 0);
}

#[laravel::test(app = create)]
async fn model_event_helpers_log_created_updated_deleted(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;

    let created = logger
        .log_model_created(&test_post(11, "Hello"), Some(("user", 2)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(created.description, "created");
    assert_eq!(created.event.as_deref(), Some("created"));
    assert_eq!(created.subject_type.as_deref(), Some("test_post"));
    assert_eq!(created.subject_id, Some(11));
    assert_eq!(created.causer_id, Some(2));
    assert_eq!(created.attributes().unwrap()["title"], json!("Hello"));
    assert!(created.old().unwrap().is_empty());

    // Only the title changed: with log_only_dirty the entry holds just it.
    let old: Map<String, Value> = json!({ "title": "Hello", "body": "body", "views": 0 })
        .as_object()
        .unwrap()
        .clone();
    let new: Map<String, Value> = json!({ "title": "Hello 2", "body": "body", "views": 0 })
        .as_object()
        .unwrap()
        .clone();
    let updated = logger
        .log_model_updated_with_maps(&test_post(11, "Hello 2"), &old, &new, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated.description, "updated");
    assert_eq!(updated.attributes().unwrap()["title"], json!("Hello 2"));
    assert_eq!(updated.old().unwrap()["title"], json!("Hello"));
    assert!(!updated.attributes().unwrap().contains_key("body"));

    let deleted = logger
        .log_model_deleted(&test_post(11, "Hello 2"), None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(deleted.description, "deleted");
    assert_eq!(deleted.attributes().unwrap()["title"], json!("Hello 2"));

    assert_eq!(logger.all(10).await.unwrap().len(), 3);
}

#[laravel::test(app = create)]
async fn model_event_options_can_suppress_entries(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;

    // QuietPost records only deletes.
    assert!(logger
        .log_model_created(&quiet_post(1), None)
        .await
        .unwrap()
        .is_none());
    let mut old: Map<String, Value> = Map::new();
    old.insert("title".to_string(), json!("a"));
    let mut new: Map<String, Value> = Map::new();
    new.insert("title".to_string(), json!("b"));
    assert!(logger
        .log_model_updated_with_maps(&quiet_post(1), &old, &new, None)
        .await
        .unwrap()
        .is_none());
    assert!(logger
        .log_model_deleted(&quiet_post(1), None)
        .await
        .unwrap()
        .is_some());
    assert_eq!(logger.all(10).await.unwrap().len(), 1);
}

#[laravel::test(app = create_with_listeners)]
async fn model_events_logged_end_to_end(app: Application) {
    create_test_posts_table().await;
    let logger = app.resolve::<ActivityLogger>().await;

    let mut post = create!(TestPost {
        title: "First".to_string(),
        body: "Body".to_string(),
        views: 0,
    })
    .await
    .unwrap();

    let created = logger.all(10).await.unwrap();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].description, "created");
    assert_eq!(created[0].subject_type.as_deref(), Some("test_post"));
    assert_eq!(created[0].subject_id, Some(post.id));
    assert_eq!(created[0].causer_id, Some(1));
    assert_eq!(created[0].attributes().unwrap()["title"], json!("First"));

    update!(post {
        title: "Second".to_string()
    })
    .await
    .unwrap();
    let updated = logger
        .activities_for("test_post", post.id, 10)
        .await
        .unwrap();
    assert_eq!(updated.len(), 2);
    assert_eq!(updated[0].description, "updated");
    assert_eq!(updated[0].attributes().unwrap()["title"], json!("Second"));
    assert_eq!(updated[0].old().unwrap()["title"], json!("First"));
    assert!(!updated[0].attributes().unwrap().contains_key("body"));

    post.delete().await.unwrap();
    let all = logger.all(10).await.unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].description, "deleted");
    assert_eq!(all[0].attributes().unwrap()["title"], json!("Second"));
}

/// Red team: a `Changes` value built from two models converts cleanly,
/// and a queued listener's names-only changes are documented to panic
/// on value reads rather than silently logging nulls.
#[test]
fn changes_iter_panics_for_names_only_changes() {
    let names_only: Changes<TestPost> = Changes::columns_only(vec!["title"]);
    let result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| names_only.iter().count()));
    assert!(result.is_err());
}
