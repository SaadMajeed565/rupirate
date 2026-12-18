//! String model ids: a UUID (or ULID, or any string key) identifies a
//! model just like an integer id, and the two id forms never collide.

use laravel::Application;
use rupirate_permission::{PermissionServiceProvider, Permissions, Roles};

/// Database for the test app: in-memory SQLite by default, or the
/// database named by `PERMISSION_TEST_DATABASE_URL` (for example a
/// throwaway Postgres) so the whole suite can run against Postgres.
/// Point it at a throwaway database only: refresh recreates tables
/// in numbered copies of it.
fn database_url() -> String {
    std::env::var("PERMISSION_TEST_DATABASE_URL")
        .ok()
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "sqlite::memory:".to_string())
}

/// Minimal test application: testing env, the test database
/// (see [`database_url`]), and the permission provider. Teams are off here.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", database_url())
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PermissionServiceProvider);
        })
        .create()
}

const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";
const OTHER_UUID: &str = "6ba7b810-9dad-11d1-80b4-00c04fd430c8";

#[laravel::test(app = create)]
async fn uuid_model_assign_and_check_round_trip(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    let roles = app.resolve::<Roles>().await;
    roles.create("editor", None).await.unwrap();
    permissions.create("edit posts", None).await.unwrap();
    roles
        .assign_permission("editor", "edit posts", None)
        .await
        .unwrap();

    roles.give("user", UUID, "editor", None).await.unwrap();
    assert!(roles.has("user", UUID, "editor", None).await.unwrap());
    // Inherited through the role.
    assert!(permissions
        .can("user", UUID, "edit posts", None)
        .await
        .unwrap());

    permissions
        .give("user", UUID, "edit posts", None)
        .await
        .unwrap();
    assert!(permissions
        .has_direct("user", UUID, "edit posts", None)
        .await
        .unwrap());

    permissions
        .revoke("user", UUID, "edit posts", None)
        .await
        .unwrap();
    assert!(!permissions
        .has_direct("user", UUID, "edit posts", None)
        .await
        .unwrap());
    // The role still grants it.
    assert!(permissions
        .can("user", UUID, "edit posts", None)
        .await
        .unwrap());

    roles.revoke("user", UUID, "editor", None).await.unwrap();
    assert!(!roles.has("user", UUID, "editor", None).await.unwrap());
    assert!(!permissions
        .can("user", UUID, "edit posts", None)
        .await
        .unwrap());
}

#[laravel::test(app = create)]
async fn uuid_and_integer_ids_never_collide(app: Application) {
    let roles = app.resolve::<Roles>().await;
    roles.create("editor", None).await.unwrap();
    roles.create("viewer", None).await.unwrap();

    // The integer 42 and the string "42" are different models.
    roles.give("user", 42, "editor", None).await.unwrap();
    roles.give("user", "42", "viewer", None).await.unwrap();

    assert!(roles.has("user", 42, "editor", None).await.unwrap());
    assert!(!roles.has("user", 42, "viewer", None).await.unwrap());
    assert!(roles.has("user", "42", "viewer", None).await.unwrap());
    assert!(!roles.has("user", "42", "editor", None).await.unwrap());

    // Two different UUIDs are different models too.
    roles.give("user", UUID, "editor", None).await.unwrap();
    assert!(!roles.has("user", OTHER_UUID, "editor", None).await.unwrap());

    // Revoking one leaves the other alone.
    roles.revoke("user", "42", "viewer", None).await.unwrap();
    assert!(roles.has("user", 42, "editor", None).await.unwrap());
    assert!(!roles.has("user", "42", "viewer", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn uuid_sync_replaces_only_that_model(app: Application) {
    let roles = app.resolve::<Roles>().await;
    roles.create("editor", None).await.unwrap();
    roles.create("viewer", None).await.unwrap();
    roles.create("admin", None).await.unwrap();

    roles.give("user", UUID, "editor", None).await.unwrap();
    roles.give("user", 7, "admin", None).await.unwrap();

    roles.sync("user", UUID, &["viewer"], None).await.unwrap();
    assert!(roles.has("user", UUID, "viewer", None).await.unwrap());
    assert!(!roles.has("user", UUID, "editor", None).await.unwrap());
    // The integer model is untouched.
    assert!(roles.has("user", 7, "admin", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn uuid_give_is_idempotent(app: Application) {
    let roles = app.resolve::<Roles>().await;
    roles.create("editor", None).await.unwrap();

    roles.give("user", UUID, "editor", None).await.unwrap();
    roles.give("user", UUID, "editor", None).await.unwrap();

    // One role, not two: the duplicate assign is a no-op.
    let held_roles = roles.of_model("user", UUID, None).await.unwrap();
    assert_eq!(held_roles.len(), 1);
}

#[laravel::test(app = create)]
async fn uuid_cache_does_not_leak_to_integer_id(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    permissions.create("deploy", None).await.unwrap();

    // The string model "42" gets the permission and caches the list.
    permissions
        .give("user", "42", "deploy", None)
        .await
        .unwrap();
    assert!(permissions.can("user", "42", "deploy", None).await.unwrap());

    // The integer model 42 must not see it, even though the string
    // model's list is cached: the cache keys differ (`42` vs
    // `text:42`).
    assert!(!permissions.can("user", 42, "deploy", None).await.unwrap());
}
