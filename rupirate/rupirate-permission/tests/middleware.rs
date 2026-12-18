//! Route middleware tests: `RequireRole` / `RequirePermission` allow
//! and deny real requests, with a session-logged-in user.

use laravel::auth::{Auth, Authenticatable, Authenticate, RememberToken};
use laravel::hash::PasswordHash;
use laravel::http::Query;
use laravel::model::{create, model};
use laravel::testing::MakesHttpRequests;
use laravel::time::Timestamp;
use laravel::Application;
use rupirate_permission::{
    PermissionServiceProvider, Permissions, RequirePermission, RequireRole,
    RequireRoleOrPermission, Roles,
};

/// A model user, for the middleware tests.
#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: i64,
    pub email: String,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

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

/// Test application: the permission provider, a session guard, a
/// test-only login route (web), and routes behind the role and
/// permission middleware.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", database_url())
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PermissionServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<laravel::model::Users<User>>();
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/test-login", test_login);
                route
                    .middleware(Authenticate)
                    .middleware(RequireRole::<User>::new(["admin"]))
                    .group(|route| {
                        route.get("/admin", admin);
                    });
                route
                    .middleware(Authenticate)
                    .middleware(RequirePermission::<User>::new(["edit posts"]))
                    .group(|route| {
                        route.get("/edit", edit);
                    });
                route
                    .middleware(Authenticate)
                    .middleware(RequireRole::<User>::new(["admin", "editor"]).all())
                    .group(|route| {
                        route.get("/both", both);
                    });
                route
                    .middleware(Authenticate)
                    .middleware(RequireRole::<User>::new(["admin"]).guard("api"))
                    .group(|route| {
                        route.get("/api-admin", api_admin);
                    });
                // No Authenticate here: the middleware itself must deny
                // a guest with a 403.
                route
                    .middleware(RequireRole::<User>::new(["admin"]))
                    .group(|route| {
                        route.get("/unguarded-admin", admin);
                    });
                route
                    .middleware(Authenticate)
                    .middleware(RequireRole::<User>::new([] as [String; 0]))
                    .group(|route| {
                        route.get("/no-roles", admin);
                    });
                route
                    .middleware(Authenticate)
                    .middleware(RequireRoleOrPermission::<User>::new([
                        "admin",
                        "edit posts",
                    ]))
                    .group(|route| {
                        route.get("/role-or-permission", admin);
                    });
                route
                    .middleware(Authenticate)
                    .middleware(RequireRoleOrPermission::<User>::new(["admin", "edit posts"]).all())
                    .group(|route| {
                        route.get("/role-or-permission-all", admin);
                    });
                // No Authenticate here: the combined middleware itself
                // must deny a guest with a 403.
                route
                    .middleware(RequireRoleOrPermission::<User>::new([
                        "admin",
                        "edit posts",
                    ]))
                    .group(|route| {
                        route.get("/unguarded-role-or-permission", admin);
                    });
                route
                    .middleware(Authenticate)
                    .middleware(RequireRoleOrPermission::<User>::new([] as [String; 0]))
                    .group(|route| {
                        route.get("/no-names", admin);
                    });
            });
        })
        .create()
}

async fn admin() -> &'static str {
    "admin ok"
}

async fn edit() -> &'static str {
    "edit ok"
}

async fn both() -> &'static str {
    "both ok"
}

async fn api_admin() -> &'static str {
    "api admin ok"
}

#[laravel::query]
struct LoginQuery {
    user_id: i64,
}

/// Test-only login: logs in a user by id, over GET so no CSRF token
/// is needed. This is test scaffolding, not a feature: it uses the
/// framework's real `Auth::login`, so the session is genuinely
/// established.
async fn test_login(auth: Auth<User>, Query(query): Query<LoginQuery>) -> laravel::Result<String> {
    let user = User::find(query.user_id)
        .await?
        .ok_or_else(|| laravel::Error::msg("no such user"))?;
    auth.login(&user).await?;
    Ok("logged in".to_string())
}

/// The `users` table belongs to the application, not the package, so
/// the tests create it themselves.
async fn ensure_users_table() {
    let connection = laravel::db::default_connection().unwrap();
    if !connection.schema().has_table("users").await.unwrap() {
        connection
            .schema()
            .create("users", |table| {
                table.id();
                table.string("email").unique();
                table.string("password");
                table.string("remember_token").nullable();
                table.timestamps();
            })
            .await
            .unwrap();
    }
}

async fn make_user(email: &str) -> User {
    ensure_users_table().await;
    create!(User {
        email: email.to_owned(),
        password: laravel::hash::make("secret").await.unwrap(),
        remember_token: None,
    })
    .await
    .unwrap()
}

/// Log a user in and return the login response, so the test can carry
/// its session cookie to later requests.
async fn login(app: &Application, user: &User) -> laravel::testing::TestResponse {
    app.get(format!("/test-login?user_id={}", user.id)).await
}

async fn give_admin(roles: &Roles, user: &User) {
    roles.create("admin", None).await.unwrap();
    roles.give("user", user.id, "admin", None).await.unwrap();
}

#[laravel::test(app = create)]
async fn role_middleware_allows_a_user_with_the_role(app: Application) {
    let user = make_user("taylor@example.com").await;
    let roles = app.resolve::<Roles>().await;
    give_admin(&roles, &user).await;
    let login_response = login(&app, &user).await;
    login_response.assert_ok();

    app.get("/admin")
        .with_cookies_from(&login_response)
        .await
        .assert_ok()
        .assert_see("admin ok");
}

#[laravel::test(app = create)]
async fn role_middleware_denies_a_user_without_the_role(app: Application) {
    let user = make_user("taylor@example.com").await;
    let login_response = login(&app, &user).await;
    login_response.assert_ok();

    app.get("/admin")
        .with_cookies_from(&login_response)
        .await
        .assert_status(403);
}

#[laravel::test(app = create)]
async fn role_middleware_denies_a_guest_without_authenticate(app: Application) {
    // No session at all, and no Authenticate middleware on this route:
    // the role middleware itself must deny with a 403.
    app.get("/unguarded-admin").await.assert_status(403);
}

#[laravel::test(app = create)]
async fn permission_middleware_allows_and_denies(app: Application) {
    let user = make_user("taylor@example.com").await;
    let permissions = app.resolve::<Permissions>().await;
    permissions.create("edit posts", None).await.unwrap();
    permissions
        .give("user", user.id, "edit posts", None)
        .await
        .unwrap();
    let login_response = login(&app, &user).await;
    login_response.assert_ok();

    app.get("/edit")
        .with_cookies_from(&login_response)
        .await
        .assert_ok()
        .assert_see("edit ok");

    // Revoke the permission: the same session must now be denied.
    permissions
        .revoke("user", user.id, "edit posts", None)
        .await
        .unwrap();
    app.get("/edit")
        .with_cookies_from(&login_response)
        .await
        .assert_status(403);
}

#[laravel::test(app = create)]
async fn role_middleware_all_requires_every_role(app: Application) {
    let user = make_user("taylor@example.com").await;
    let roles = app.resolve::<Roles>().await;
    give_admin(&roles, &user).await;
    let login_response = login(&app, &user).await;
    login_response.assert_ok();

    // Only one of the two required roles: denied.
    app.get("/both")
        .with_cookies_from(&login_response)
        .await
        .assert_status(403);

    roles.create("editor", None).await.unwrap();
    roles.give("user", user.id, "editor", None).await.unwrap();
    app.get("/both")
        .with_cookies_from(&login_response)
        .await
        .assert_ok()
        .assert_see("both ok");
}

#[laravel::test(app = create)]
async fn role_middleware_scopes_by_guard(app: Application) {
    let user = make_user("taylor@example.com").await;
    let roles = app.resolve::<Roles>().await;
    // A web admin is not an api admin.
    give_admin(&roles, &user).await;
    let login_response = login(&app, &user).await;
    login_response.assert_ok();

    app.get("/api-admin")
        .with_cookies_from(&login_response)
        .await
        .assert_status(403);

    roles.create("admin", Some("api")).await.unwrap();
    roles
        .give("user", user.id, "admin", Some("api"))
        .await
        .unwrap();
    app.get("/api-admin")
        .with_cookies_from(&login_response)
        .await
        .assert_ok()
        .assert_see("api admin ok");
}

#[laravel::test(app = create)]
async fn role_middleware_with_an_empty_list_denies(app: Application) {
    let user = make_user("taylor@example.com").await;
    let roles = app.resolve::<Roles>().await;
    give_admin(&roles, &user).await;
    let login_response = login(&app, &user).await;
    login_response.assert_ok();

    // The user holds roles, but the middleware requires none listed:
    // an empty required list denies.
    app.get("/no-roles")
        .with_cookies_from(&login_response)
        .await
        .assert_status(403);
}

#[laravel::test(app = create)]
async fn role_or_permission_middleware_allows_on_role(app: Application) {
    let user = make_user("taylor@example.com").await;
    // The role alone is enough: the user holds no permission.
    let roles = app.resolve::<Roles>().await;
    give_admin(&roles, &user).await;
    let login_response = login(&app, &user).await;
    login_response.assert_ok();

    app.get("/role-or-permission")
        .with_cookies_from(&login_response)
        .await
        .assert_ok()
        .assert_see("admin ok");
}

#[laravel::test(app = create)]
async fn role_or_permission_middleware_allows_on_permission(app: Application) {
    let user = make_user("taylor@example.com").await;
    let permissions = app.resolve::<Permissions>().await;
    // The permission alone is enough: the user holds no role.
    permissions.create("edit posts", None).await.unwrap();
    permissions
        .give("user", user.id, "edit posts", None)
        .await
        .unwrap();
    let login_response = login(&app, &user).await;
    login_response.assert_ok();

    app.get("/role-or-permission")
        .with_cookies_from(&login_response)
        .await
        .assert_ok()
        .assert_see("admin ok");
}

#[laravel::test(app = create)]
async fn role_or_permission_middleware_denies_on_neither(app: Application) {
    let user = make_user("taylor@example.com").await;
    let login_response = login(&app, &user).await;
    login_response.assert_ok();

    app.get("/role-or-permission")
        .with_cookies_from(&login_response)
        .await
        .assert_status(403);
}

#[laravel::test(app = create)]
async fn role_or_permission_middleware_denies_a_guest(app: Application) {
    // No session at all, and no Authenticate middleware on this route:
    // the combined middleware itself must deny with a 403.
    app.get("/unguarded-role-or-permission")
        .await
        .assert_status(403);
}

#[laravel::test(app = create)]
async fn role_or_permission_middleware_empty_list_denies(app: Application) {
    let user = make_user("taylor@example.com").await;
    let roles = app.resolve::<Roles>().await;
    give_admin(&roles, &user).await;
    let login_response = login(&app, &user).await;
    login_response.assert_ok();

    app.get("/no-names")
        .with_cookies_from(&login_response)
        .await
        .assert_status(403);
}

#[laravel::test(app = create)]
async fn role_or_permission_middleware_all_requires_every_name(app: Application) {
    let user = make_user("taylor@example.com").await;
    let permissions = app.resolve::<Permissions>().await;
    let roles = app.resolve::<Roles>().await;
    give_admin(&roles, &user).await;
    let login_response = login(&app, &user).await;
    login_response.assert_ok();

    // Only one of the two names (as a role): denied.
    app.get("/role-or-permission-all")
        .with_cookies_from(&login_response)
        .await
        .assert_status(403);

    // The second name as a permission: both names are now held, one
    // as a role and one as a permission.
    permissions.create("edit posts", None).await.unwrap();
    permissions
        .give("user", user.id, "edit posts", None)
        .await
        .unwrap();
    app.get("/role-or-permission-all")
        .with_cookies_from(&login_response)
        .await
        .assert_ok()
        .assert_see("admin ok");
}
