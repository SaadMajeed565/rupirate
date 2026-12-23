//! Shared cache tests: a revoke on one `Permissions` instance must
//! be visible to another instance sharing the framework's cache
//! store. These tests run against the `database` cache store, so the
//! two instances share a real store (the same test database the
//! permission tables live in).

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

/// Test application with the database cache store, so the cache is
/// shared (not the per-process `memory` store).
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", database_url())
        .with_env("CACHE_STORE", "database")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PermissionServiceProvider);
        })
        .create()
}

/// The `cache` and `cache_locks` tables belong to the framework's
/// database cache store, not the package, so the tests create them
/// themselves (the same columns the framework's `cache_tables`
/// migration creates).
async fn ensure_cache_tables() {
    let connection = laravel::db::default_connection().unwrap();
    if !connection.schema().has_table("cache").await.unwrap() {
        connection
            .schema()
            .create("cache", |table| {
                table.string("key").primary();
                table.medium_text("value");
                table.timestamp("expiration").index();
            })
            .await
            .unwrap();
    }
    if !connection.schema().has_table("cache_locks").await.unwrap() {
        connection
            .schema()
            .create("cache_locks", |table| {
                table.string("key").primary();
                table.string("owner");
                table.timestamp("expiration").index();
            })
            .await
            .unwrap();
    }
}

#[laravel::test(app = create)]
async fn revoke_on_one_instance_is_visible_to_another(app: Application) {
    ensure_cache_tables().await;
    // Instance A is the app's service; instance B is a second,
    // distinct `Permissions` built by hand. Both use the same
    // framework cache store, so they share it.
    let a = app.resolve::<Permissions>().await;
    let b = Permissions::new("web");

    a.create("deploy", None).await.unwrap();
    a.give("user", 1, "deploy", None).await.unwrap();

    // B sees the grant (it loads from the shared cache or the
    // database), and caches the list.
    assert!(b.can("user", 1, "deploy", None).await.unwrap());

    // A revokes. B must see the revoke without any reset: the revoke
    // bumped the shared generation, so B's cached entry is a
    // mismatch and B re-queries.
    a.revoke("user", 1, "deploy", None).await.unwrap();
    assert!(!b.can("user", 1, "deploy", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn role_level_change_is_visible_to_another_instance(app: Application) {
    ensure_cache_tables().await;
    let a = app.resolve::<Permissions>().await;
    let a_roles = app.resolve::<Roles>().await;
    let b = Permissions::new("web");

    a_roles.create("editor", None).await.unwrap();
    a.create("edit posts", None).await.unwrap();
    a_roles
        .assign_permission("editor", "edit posts", None)
        .await
        .unwrap();
    a_roles.give("user", 1, "editor", None).await.unwrap();

    // B caches the inherited permission.
    assert!(b.can("user", 1, "edit posts", None).await.unwrap());

    // A removes the permission from the role. That is a role-level
    // write, so it only bumps the generation (it cannot enumerate the
    // affected models), and B must still see the change.
    a_roles
        .revoke_permission("editor", "edit posts", None)
        .await
        .unwrap();
    assert!(!b.can("user", 1, "edit posts", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn out_of_band_change_stays_stale_until_reset(app: Application) {
    ensure_cache_tables().await;
    let a = app.resolve::<Permissions>().await;
    let b = Permissions::new("web");

    a.create("deploy", None).await.unwrap();
    a.give("user", 1, "deploy", None).await.unwrap();
    assert!(b.can("user", 1, "deploy", None).await.unwrap());

    // Raw SQL removes the permission out of band: no service wrote,
    // so the generation did not move and B keeps granting it.
    let model_type = "user";
    let model_id: i64 = 1;
    laravel::db::query!(
        "DELETE FROM model_has_permissions WHERE model_type = {model_type} AND model_id = {model_id}"
    )
    .delete()
    .await
    .unwrap();
    assert!(b.can("user", 1, "deploy", None).await.unwrap());

    // The reset bumps the generation, so B re-queries and the grant
    // is gone.
    b.forget_cached().await;
    assert!(!b.can("user", 1, "deploy", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn lost_generation_counter_does_not_resurrect_a_revoked_grant(app: Application) {
    ensure_cache_tables().await;
    let a = app.resolve::<Permissions>().await;
    let b = Permissions::new("web");

    a.create("deploy", None).await.unwrap();
    a.give("user", 1, "deploy", None).await.unwrap();

    // Simulate the counter expiring/evicting before B caches:
    // B's entry is then stored under whatever a missing counter
    // reads as.
    laravel::cache::forget("permission:generation")
        .await
        .unwrap();
    assert!(b.can("user", 1, "deploy", None).await.unwrap());

    // The grant is removed out of band, and the counter is lost
    // again. A missing counter must not read back as the
    // generation B's stale entry was stamped with.
    let model_type = "user";
    let model_id: i64 = 1;
    laravel::db::query!(
        "DELETE FROM model_has_permissions WHERE model_type = {model_type} AND model_id = {model_id}"
    )
    .delete()
    .await
    .unwrap();
    laravel::cache::forget("permission:generation")
        .await
        .unwrap();
    assert!(
        !b.can("user", 1, "deploy", None).await.unwrap(),
        "a lost generation counter resurrected a revoked grant"
    );
}
