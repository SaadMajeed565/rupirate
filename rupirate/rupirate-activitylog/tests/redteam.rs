//! Red-team tests: hostile inputs against the public API.
//!
//! SQL metacharacters must round-trip literally (the query macro
//! binds them), oversized properties must not break the write path,
//! and extreme retention values must fail safe (delete nothing).
#![allow(deprecated)] // the deprecated flat shims stay covered by these tests
use laravel::Application;
use rupirate_activitylog::{ActivityLogServiceProvider, ActivityLogger};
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
async fn sql_injection_strings_are_stored_literally(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    let evil = "x'); DROP TABLE activity_log; --";
    logger
        .log(evil)
        .in_log(evil)
        .performed_on(evil, 1)
        .caused_by(evil, 1)
        .in_batch(evil)
        .event(evil)
        .save()
        .await
        .unwrap();
    // The table still exists and the row round-trips literally.
    let all = logger.all(10).await.unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].description, evil);
    assert_eq!(logger.in_log(evil, 10).await.unwrap().len(), 1);
    assert_eq!(logger.for_event(evil, 10).await.unwrap().len(), 1);
    assert_eq!(logger.activities_in_batch(evil, 10).await.unwrap().len(), 1);
    assert_eq!(logger.activities_for(evil, 1, 10).await.unwrap().len(), 1);
}

#[laravel::test(app = create)]
async fn huge_properties_and_nested_diff(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    // 1 MiB property value: no cap, stores fine on SQLite.
    let big = "x".repeat(1024 * 1024);
    let activity = logger
        .log("big")
        .with_property("blob", json!(big))
        .save()
        .await
        .unwrap();
    assert_eq!(
        activity.property("blob").unwrap().as_str().unwrap().len(),
        1024 * 1024
    );

    // Nested objects compare shallowly: the whole value is replaced.
    let old = json!({ "meta": { "a": 1 } }).as_object().unwrap().clone();
    let new = json!({ "meta": { "a": 2 } }).as_object().unwrap().clone();
    let activity = logger
        .log("nested")
        .with_changes(&old, &new)
        .save()
        .await
        .unwrap();
    assert_eq!(activity.attributes().unwrap()["meta"], json!({ "a": 2 }));
    assert_eq!(activity.old().unwrap()["meta"], json!({ "a": 1 }));

    // with_property merges into a diff object instead of replacing it.
    let activity = logger
        .log("merged")
        .with_changes(&old, &new)
        .with_property("ip", json!("10.0.0.1"))
        .save()
        .await
        .unwrap();
    assert_eq!(activity.property("ip"), Some(&json!("10.0.0.1")));
    assert!(activity.attributes().is_some());
}

#[laravel::test(app = create)]
async fn clean_with_max_days_deletes_nothing(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    logger.log("keep me").save().await.unwrap();
    // u32::MAX days underflows the cutoff computation; the fallback is
    // the Unix epoch, so nothing is older and nothing is deleted.
    assert_eq!(logger.clean_older_than(u32::MAX).await.unwrap(), 0);
    assert_eq!(logger.all(10).await.unwrap().len(), 1);
}

#[laravel::test(app = create)]
async fn empty_strings_and_tap_clearing_description(app: Application) {
    let logger = app.resolve::<ActivityLogger>().await;
    let activity = logger
        .log("will be cleared")
        .tap(|draft| draft.description = String::new())
        .in_log("")
        .save()
        .await
        .unwrap();
    assert_eq!(activity.description, "");
    assert_eq!(logger.in_log("", 10).await.unwrap().len(), 1);
    assert_eq!(
        logger.find(activity.id).await.unwrap().unwrap().id,
        activity.id
    );
    assert!(logger.delete(activity.id).await.unwrap());
    assert!(logger.find(activity.id).await.unwrap().is_none());
}
