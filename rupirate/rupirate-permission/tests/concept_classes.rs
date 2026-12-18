//! Concept-class tests for the 0.5.0 API split: `Roles` owns role
//! work, `Permissions` owns permission work, and the two classes
//! share one engine. These tests attack the split itself: a write
//! through one class must be visible to checks through the other
//! (cache invalidation included), guard and team scoping must not
//! leak across the split, and the deprecated pre-0.5.0 surface on
//! `Permissions` must keep working.

use laravel::Application;
use rupirate_permission::{
    clear_permissions_team_id, set_permissions_team_id, PermissionServiceProvider, Permissions,
    Roles,
};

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

/// Same app with the shared `database` cache store, so cached
/// permission lists are real and invalidation is observable.
fn create_shared_cache() -> Application {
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

fn create_teams() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", database_url())
        .with_env("PERMISSION_ENABLE_TEAMS", "true")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PermissionServiceProvider);
        })
        .create()
}

fn create_wildcard() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", database_url())
        .with_env("PERMISSION_ENABLE_WILDCARD", "true")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PermissionServiceProvider);
        })
        .create()
}

fn create_auto() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", database_url())
        .with_env("PERMISSION_CREATE_ON_ASSIGN", "true")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PermissionServiceProvider);
        })
        .create()
}

/// The `cache` and `cache_locks` tables belong to the framework's
/// database cache store; create them like tests/shared_cache.rs does.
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
async fn roles_and_permissions_each_own_their_concept(app: Application) {
    let roles = app.resolve::<Roles>().await;
    let permissions = app.resolve::<Permissions>().await;

    let editor = roles.create("editor", None).await.unwrap();
    assert_eq!(editor.guard_name, "web");
    permissions.create("edit posts", None).await.unwrap();
    permissions.create("publish posts", None).await.unwrap();
    permissions.create("delete posts", None).await.unwrap();

    roles
        .assign_permission("editor", "edit posts", None)
        .await
        .unwrap();
    roles
        .assign_permission("editor", "publish posts", None)
        .await
        .unwrap();

    // The role-side assignment query lists exactly what the role holds.
    let held: Vec<String> = roles
        .permissions_of("editor", None)
        .await
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(held, vec!["edit posts", "publish posts"]);

    roles.give("user", 42, "editor", None).await.unwrap();
    permissions
        .give("user", 42, "delete posts", None)
        .await
        .unwrap();

    assert!(roles.has("user", 42, "editor", None).await.unwrap());
    assert!(permissions
        .can("user", 42, "edit posts", None)
        .await
        .unwrap());
    assert!(permissions
        .has("user", 42, "publish posts", None)
        .await
        .unwrap());
    assert!(permissions
        .has_direct("user", 42, "delete posts", None)
        .await
        .unwrap());
    assert!(!permissions
        .has_direct("user", 42, "edit posts", None)
        .await
        .unwrap());

    // Direct-only listing excludes inherited; full listing includes both.
    let direct: Vec<String> = permissions
        .direct_of_model("user", 42, None)
        .await
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(direct, vec!["delete posts"]);
    assert_eq!(
        permissions.of_model("user", 42, None).await.unwrap().len(),
        3
    );
    assert_eq!(roles.of_model("user", 42, None).await.unwrap().len(), 1);

    assert_eq!(roles.all().await.unwrap().len(), 1);
    assert_eq!(permissions.all().await.unwrap().len(), 3);
    assert!(roles.find("editor", "web").await.unwrap().is_some());
    assert!(permissions
        .find("edit posts", "web")
        .await
        .unwrap()
        .is_some());

    // Sync and revoke through each class.
    roles.sync("user", 42, &[], None).await.unwrap();
    assert!(!roles.has("user", 42, "editor", None).await.unwrap());
    assert!(!permissions
        .can("user", 42, "edit posts", None)
        .await
        .unwrap());
    permissions
        .sync("user", 42, &["edit posts"], None)
        .await
        .unwrap();
    assert!(permissions
        .can("user", 42, "edit posts", None)
        .await
        .unwrap());
    assert!(!permissions
        .can("user", 42, "delete posts", None)
        .await
        .unwrap());

    assert!(permissions.delete("delete posts", None).await.unwrap());
    assert!(roles.delete("editor", None).await.unwrap());
    assert!(roles.all().await.unwrap().is_empty());
}

#[laravel::test(app = create)]
async fn empty_any_and_all_checks_deny_on_both_classes(app: Application) {
    let roles = app.resolve::<Roles>().await;
    let permissions = app.resolve::<Permissions>().await;
    roles.create("editor", None).await.unwrap();
    permissions.create("edit posts", None).await.unwrap();
    roles.give("user", 1, "editor", None).await.unwrap();
    permissions
        .give("user", 1, "edit posts", None)
        .await
        .unwrap();

    // Even a fully granted model fails an empty check: nothing
    // required must never read as everything granted.
    assert!(!roles.has_any("user", 1, &[], None).await.unwrap());
    assert!(!roles.has_all("user", 1, &[], None).await.unwrap());
    assert!(!permissions.has_any("user", 1, &[], None).await.unwrap());
    assert!(!permissions.has_all("user", 1, &[], None).await.unwrap());
}

#[laravel::test(app = create_shared_cache)]
async fn role_writes_invalidate_cached_permission_checks(app: Application) {
    ensure_cache_tables().await;
    let roles = app.resolve::<Roles>().await;
    let permissions = app.resolve::<Permissions>().await;
    // A second, hand-built pair: invalidation must cross instances
    // and classes, not just objects.
    let other_roles = Roles::new("web");
    let other_permissions = Permissions::new("web");

    roles.create("editor", None).await.unwrap();
    permissions.create("edit posts", None).await.unwrap();
    roles
        .assign_permission("editor", "edit posts", None)
        .await
        .unwrap();
    roles.give("user", 1, "editor", None).await.unwrap();

    // Cache the granted list through Permissions.
    assert!(permissions
        .can("user", 1, "edit posts", None)
        .await
        .unwrap());
    assert!(other_permissions
        .can("user", 1, "edit posts", None)
        .await
        .unwrap());

    // Revoking the permission from the role through Roles must
    // invalidate the cached list everywhere.
    other_roles
        .revoke_permission("editor", "edit posts", None)
        .await
        .unwrap();
    assert!(!permissions
        .can("user", 1, "edit posts", None)
        .await
        .unwrap());
    assert!(!other_permissions
        .can("user", 1, "edit posts", None)
        .await
        .unwrap());

    // Re-assigning through Roles is equally visible.
    roles
        .assign_permission("editor", "edit posts", None)
        .await
        .unwrap();
    assert!(permissions
        .can("user", 1, "edit posts", None)
        .await
        .unwrap());

    // Deleting the role through Roles drops the inherited grant.
    assert!(roles.delete("editor", None).await.unwrap());
    assert!(!permissions
        .can("user", 1, "edit posts", None)
        .await
        .unwrap());
}

#[laravel::test(app = create)]
async fn guard_scoping_does_not_leak_across_the_split(app: Application) {
    let roles = app.resolve::<Roles>().await;
    let permissions = app.resolve::<Permissions>().await;

    roles.create("editor", Some("web")).await.unwrap();
    roles.create("editor", Some("api")).await.unwrap();
    permissions.create("edit posts", Some("web")).await.unwrap();
    permissions.create("edit posts", Some("api")).await.unwrap();

    // Grant only under web, through both classes.
    roles
        .assign_permission("editor", "edit posts", Some("web"))
        .await
        .unwrap();
    roles.give("user", 1, "editor", Some("web")).await.unwrap();

    assert!(roles.has("user", 1, "editor", Some("web")).await.unwrap());
    assert!(!roles.has("user", 1, "editor", Some("api")).await.unwrap());
    assert!(permissions
        .can("user", 1, "edit posts", Some("web"))
        .await
        .unwrap());
    assert!(!permissions
        .can("user", 1, "edit posts", Some("api"))
        .await
        .unwrap());
    assert!(roles
        .permissions_of("editor", Some("api"))
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        roles
            .permissions_of("editor", Some("web"))
            .await
            .unwrap()
            .len(),
        1
    );

    // A cross-guard attach cannot be expressed: the permission does
    // not exist under the other guard.
    permissions.create("web only", Some("web")).await.unwrap();
    assert!(roles
        .assign_permission("editor", "web only", Some("api"))
        .await
        .is_err());
}

#[laravel::test(app = create_teams)]
async fn team_scoping_does_not_leak_across_the_split(app: Application) {
    let roles = app.resolve::<Roles>().await;
    let permissions = app.resolve::<Permissions>().await;

    set_permissions_team_id(1);
    roles.create("editor", None).await.unwrap();
    permissions.create("edit posts", None).await.unwrap();
    roles
        .assign_permission("editor", "edit posts", None)
        .await
        .unwrap();
    roles.give("user", 1, "editor", None).await.unwrap();
    assert!(roles.has("user", 1, "editor", None).await.unwrap());
    assert!(permissions
        .can("user", 1, "edit posts", None)
        .await
        .unwrap());
    assert_eq!(roles.permissions_of("editor", None).await.unwrap().len(), 1);

    // Team 2 sees neither the assignment nor the team role itself.
    set_permissions_team_id(2);
    assert!(!roles.has("user", 1, "editor", None).await.unwrap());
    assert!(!permissions
        .can("user", 1, "edit posts", None)
        .await
        .unwrap());
    assert!(roles.permissions_of("editor", None).await.is_err());
    assert!(roles.find("editor", "web").await.unwrap().is_none());

    clear_permissions_team_id();
    assert!(!roles.has("user", 1, "editor", None).await.unwrap());
}

#[laravel::test(app = create_wildcard)]
async fn wildcard_grant_through_roles_matches_in_permissions(app: Application) {
    let roles = app.resolve::<Roles>().await;
    let permissions = app.resolve::<Permissions>().await;
    roles.create("editor", None).await.unwrap();
    permissions.create("posts.*", None).await.unwrap();
    roles
        .assign_permission("editor", "posts.*", None)
        .await
        .unwrap();
    roles.give("user", 1, "editor", None).await.unwrap();

    assert!(permissions
        .can("user", 1, "posts.create", None)
        .await
        .unwrap());
    assert!(permissions
        .has_all("user", 1, &["posts.create", "posts.edit"], None)
        .await
        .unwrap());
    assert!(!permissions
        .can("user", 1, "comments.create", None)
        .await
        .unwrap());
    // Wildcards never apply to role names.
    assert!(!roles.has("user", 1, "edit*", None).await.unwrap());

    // A malformed granted name errors instead of matching silently,
    // whichever class granted it.
    permissions.create("posts..create", None).await.unwrap();
    roles
        .assign_permission("editor", "posts..create", None)
        .await
        .unwrap();
    assert!(permissions
        .can("user", 1, "posts.create", None)
        .await
        .is_err());
}

#[laravel::test(app = create_auto)]
async fn permissions_of_missing_role_errors_without_creating_it(app: Application) {
    let roles = app.resolve::<Roles>().await;
    // Even with create-on-assign on, a read must not create the role
    // it was asked about, and a typo must not read as "grants nothing".
    assert!(roles.permissions_of("edtior", None).await.is_err());
    assert!(roles.find("edtior", "web").await.unwrap().is_none());
    assert!(roles.all().await.unwrap().is_empty());
}

#[laravel::test(app = create)]
async fn string_model_ids_work_through_roles(app: Application) {
    let roles = app.resolve::<Roles>().await;
    let permissions = app.resolve::<Permissions>().await;
    roles.create("editor", None).await.unwrap();
    permissions.create("edit posts", None).await.unwrap();
    roles
        .assign_permission("editor", "edit posts", None)
        .await
        .unwrap();
    let uuid = "550e8400-e29b-41d4-a716-446655440000";
    roles.give("user", uuid, "editor", None).await.unwrap();
    assert!(roles.has("user", uuid, "editor", None).await.unwrap());
    assert!(permissions
        .can("user", uuid, "edit posts", None)
        .await
        .unwrap());
    // The integer 42 and the string "42" are different models.
    roles.give("user", 42, "editor", None).await.unwrap();
    assert!(!roles.has("user", "42", "editor", None).await.unwrap());
}

#[laravel::test(app = create)]
#[allow(deprecated)]
async fn deprecated_pre_050_surface_still_works(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    let roles = app.resolve::<Roles>().await;

    permissions.create_role("editor", None).await.unwrap();
    permissions
        .create_permission("edit posts", None)
        .await
        .unwrap();
    permissions
        .assign_permission_to_role("editor", "edit posts", None)
        .await
        .unwrap();
    permissions
        .give_role("user", 1, "editor", None)
        .await
        .unwrap();
    permissions
        .give_permission("user", 1, "edit posts", None)
        .await
        .unwrap();

    assert!(permissions
        .has_role("user", 1, "editor", None)
        .await
        .unwrap());
    assert!(permissions
        .has_any_role("user", 1, &["editor"], None)
        .await
        .unwrap());
    assert!(permissions
        .has_all_roles("user", 1, &["editor"], None)
        .await
        .unwrap());
    assert!(permissions
        .has_permission("user", 1, "edit posts", None)
        .await
        .unwrap());
    assert!(permissions
        .has_any_permission("user", 1, &["edit posts"], None)
        .await
        .unwrap());
    assert!(permissions
        .has_all_permissions("user", 1, &["edit posts"], None)
        .await
        .unwrap());
    assert!(permissions
        .has_direct_permission("user", 1, "edit posts", None)
        .await
        .unwrap());
    assert_eq!(permissions.roles().await.unwrap().len(), 1);
    assert_eq!(permissions.permissions().await.unwrap().len(), 1);
    assert_eq!(
        permissions.roles_of("user", 1, None).await.unwrap().len(),
        1
    );
    assert_eq!(
        permissions
            .permissions_of("user", 1, None)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(permissions
        .find_role("editor", "web")
        .await
        .unwrap()
        .is_some());
    assert!(permissions
        .find_permission("edit posts", "web")
        .await
        .unwrap()
        .is_some());

    // Shim writes and new-class reads see the same state.
    assert!(roles.has("user", 1, "editor", None).await.unwrap());
    permissions.sync_roles("user", 1, &[], None).await.unwrap();
    assert!(!roles.has("user", 1, "editor", None).await.unwrap());
    permissions
        .sync_permissions("user", 1, &[], None)
        .await
        .unwrap();
    permissions.forget_cached_permissions().await;
    permissions
        .revoke_permission_from_role("editor", "edit posts", None)
        .await
        .unwrap();
    assert!(permissions.delete_role("editor", None).await.unwrap());
    assert!(permissions
        .delete_permission("edit posts", None)
        .await
        .unwrap());
}
