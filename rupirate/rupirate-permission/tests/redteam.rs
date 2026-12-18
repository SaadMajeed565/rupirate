//! Red-team tests: attacks against the permission service. Each test
//! is an attack that must fail.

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
/// (see [`database_url`]), and the permission provider.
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

#[laravel::test(app = create)]
async fn cross_guard_assignment_fails_both_ways(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    let roles = app.resolve::<Roles>().await;
    roles.create("admin", Some("web")).await.unwrap();
    permissions.create("billing", Some("api")).await.unwrap();

    // The web role and the api permission share no guard: assigning
    // under `web` fails because the permission does not exist there,
    // and under `api` it fails because the role does not exist there.
    let err = roles
        .assign_permission("admin", "billing", Some("web"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("does not exist"), "got {err}");
    let err = roles
        .assign_permission("admin", "billing", Some("api"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("does not exist"), "got {err}");

    // Nothing was attached either way.
    assert!(!permissions
        .has("user", 1, "billing", Some("api"))
        .await
        .unwrap());
}

#[laravel::test(app = create)]
async fn sync_with_duplicates_and_unknown_name_keeps_existing_roles(app: Application) {
    let roles = app.resolve::<Roles>().await;
    roles.create("editor", None).await.unwrap();
    roles.create("viewer", None).await.unwrap();
    roles.give("user", 1, "viewer", None).await.unwrap();

    // Duplicates are deduped, but an unknown name still fails, and
    // it fails before anything is deleted, so the existing role set
    // survives intact.
    let err = roles
        .sync("user", 1, &["editor", "editor", "nope"], None)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("does not exist"), "got {err}");
    let held_roles = roles.of_model("user", 1, None).await.unwrap();
    assert_eq!(held_roles.len(), 1);
    assert_eq!(held_roles[0].name, "viewer");
}

#[laravel::test(app = create)]
async fn empty_list_denies_even_for_a_user_holding_everything(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    let roles = app.resolve::<Roles>().await;
    roles.create("admin", None).await.unwrap();
    permissions.create("edit posts", None).await.unwrap();
    roles
        .assign_permission("admin", "edit posts", None)
        .await
        .unwrap();
    roles.give("user", 1, "admin", None).await.unwrap();

    // The user holds every role and permission in the system, but a
    // check with no required names still denies: an empty required
    // list must never open a route.
    assert!(!roles.has_all("user", 1, &[], None).await.unwrap());
    assert!(!permissions.has_all("user", 1, &[], None).await.unwrap());
}

#[laravel::test(app = create)]
async fn out_of_band_revoke_stays_stale_until_reset(app: Application) {
    use laravel::db;
    let permissions = app.resolve::<Permissions>().await;
    permissions.create("deploy", None).await.unwrap();
    permissions.give("user", 1, "deploy", None).await.unwrap();
    assert!(permissions.can("user", 1, "deploy", None).await.unwrap());

    // Another process (or raw SQL) removes the permission out of band.
    // This process's shared cache still grants it until the reset
    // bumps the generation: the reset is what closes the window.
    let model_type = "user";
    let model_id: i64 = 1;
    db::query!(
        "DELETE FROM model_has_permissions WHERE model_type = {model_type} AND model_id = {model_id}"
    )
    .delete()
    .await
    .unwrap();
    assert!(permissions.can("user", 1, "deploy", None).await.unwrap());
    permissions.forget_cached().await;
    assert!(!permissions.can("user", 1, "deploy", None).await.unwrap());
}
