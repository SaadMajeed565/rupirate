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

/// Test application with Spatie-style wildcard matching enabled.
fn create() -> Application {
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

/// Same app, but wildcards off (the default): checks are exact name
/// matches.
fn create_plain() -> Application {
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
async fn wildcard_grant_matches_concrete_permissions(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    permissions.create("posts.*", None).await.unwrap();
    permissions.give("user", 1, "posts.*", None).await.unwrap();

    assert!(permissions
        .can("user", 1, "posts.create", None)
        .await
        .unwrap());
    assert!(permissions
        .can("user", 1, "posts.edit", None)
        .await
        .unwrap());
    assert!(permissions
        .can("user", 1, "posts.delete", None)
        .await
        .unwrap());
    assert!(permissions
        .can("user", 1, "posts.create.1", None)
        .await
        .unwrap());
}

#[laravel::test(app = create)]
async fn wildcard_does_not_over_grant(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    permissions.create("posts.*", None).await.unwrap();
    permissions.give("user", 1, "posts.*", None).await.unwrap();

    // A different resource is not covered.
    assert!(!permissions
        .can("user", 1, "comments.create", None)
        .await
        .unwrap());
    // `posts.*` covers things under posts, not the bare name itself.
    assert!(!permissions.can("user", 1, "posts", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn star_resource_matches_any_create(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    permissions.create("*.create", None).await.unwrap();
    permissions.give("user", 1, "*.create", None).await.unwrap();

    assert!(permissions
        .can("user", 1, "posts.create", None)
        .await
        .unwrap());
    assert!(permissions
        .can("user", 1, "users.create", None)
        .await
        .unwrap());
    assert!(!permissions
        .can("user", 1, "posts.edit", None)
        .await
        .unwrap());
}

#[laravel::test(app = create)]
async fn comma_syntax_matches_listed_actions(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    permissions.create("posts.create,edit", None).await.unwrap();
    permissions
        .give("user", 1, "posts.create,edit", None)
        .await
        .unwrap();

    assert!(permissions
        .can("user", 1, "posts.create", None)
        .await
        .unwrap());
    assert!(permissions
        .can("user", 1, "posts.edit", None)
        .await
        .unwrap());
    assert!(!permissions
        .can("user", 1, "posts.delete", None)
        .await
        .unwrap());
}

#[laravel::test(app = create)]
async fn non_wildcard_permission_still_matches_exactly(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    permissions.create("edit posts", None).await.unwrap();
    permissions
        .give("user", 1, "edit posts", None)
        .await
        .unwrap();

    assert!(permissions
        .can("user", 1, "edit posts", None)
        .await
        .unwrap());
    assert!(!permissions
        .can("user", 1, "edit articles", None)
        .await
        .unwrap());
    assert!(!permissions.can("user", 1, "edit", None).await.unwrap());
}

#[laravel::test(app = create_plain)]
async fn wildcards_off_by_default(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    assert!(!permissions.wildcard_enabled());
    permissions.create("posts.*", None).await.unwrap();
    permissions.give("user", 1, "posts.*", None).await.unwrap();

    // With wildcards off, `posts.*` is just a literal name: it only
    // matches itself.
    assert!(!permissions
        .can("user", 1, "posts.create", None)
        .await
        .unwrap());
    assert!(permissions.can("user", 1, "posts.*", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn wildcard_through_roles(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    let roles = app.resolve::<Roles>().await;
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
    assert!(!permissions
        .can("user", 1, "comments.create", None)
        .await
        .unwrap());
}

#[laravel::test(app = create)]
async fn wildcard_in_any_and_all_checks(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    permissions.create("posts.*", None).await.unwrap();
    permissions.give("user", 1, "posts.*", None).await.unwrap();

    assert!(permissions
        .has_any("user", 1, &["comments.create", "posts.edit"], None)
        .await
        .unwrap());
    assert!(!permissions
        .has_any("user", 1, &["comments.create", "comments.edit"], None)
        .await
        .unwrap());
    assert!(permissions
        .has_all("user", 1, &["posts.create", "posts.edit"], None)
        .await
        .unwrap());
    assert!(!permissions
        .has_all("user", 1, &["posts.create", "comments.create"], None)
        .await
        .unwrap());
}

#[laravel::test(app = create)]
async fn wildcard_direct_permission(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    permissions.create("posts.*", None).await.unwrap();
    permissions.give("user", 1, "posts.*", None).await.unwrap();

    assert!(permissions
        .has_direct("user", 1, "posts.create", None)
        .await
        .unwrap());
    assert!(!permissions
        .has_direct("user", 1, "comments.create", None)
        .await
        .unwrap());
}
