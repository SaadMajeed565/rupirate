//! Team scoping: roles and permissions belong to the active team, a
//! global role can be assigned in any team, and one team's roles never
//! leak into another team's checks.
//!
//! The semantics follow upstream Spatie's `HasRoles::roles()`
//! relation exactly: the pivot team is an exact match (an assignment
//! made in team 1 is visible only in team 1; an assignment made with
//! no team set is visible only when no team is set), while the role
//! team is global-or-current (a role with no team is global and can be
//! assigned in any team; a role with a team is visible only there).

use laravel::Application;
use rupirate_permission::{
    clear_permissions_team_id, get_permissions_team_id, set_permissions_team_id,
    PermissionServiceProvider, Permissions, Roles,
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

/// Test application with teams enabled.
fn create() -> Application {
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

/// Set the active team for this test's context.
fn team(id: i64) {
    set_permissions_team_id(id);
}

/// Back to the global scope.
fn no_team() {
    clear_permissions_team_id();
}

#[laravel::test(app = create)]
async fn role_in_one_team_is_invisible_in_another(app: Application) {
    let roles = app.resolve::<Roles>().await;
    roles.create("editor", None).await.unwrap();

    team(1);
    roles.give("user", 1, "editor", None).await.unwrap();
    assert!(roles.has("user", 1, "editor", None).await.unwrap());

    // Team 2 does not see it.
    team(2);
    assert!(!roles.has("user", 1, "editor", None).await.unwrap());

    // Neither does the global scope.
    no_team();
    assert!(!roles.has("user", 1, "editor", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn same_role_name_on_different_teams_are_different_roles(app: Application) {
    let roles = app.resolve::<Roles>().await;

    team(1);
    let team_one = roles.create("editor", None).await.unwrap();
    team(2);
    let team_two = roles.create("editor", None).await.unwrap();
    assert_ne!(team_one.id, team_two.id);
    assert_eq!(team_one.team_id, Some(1));
    assert_eq!(team_two.team_id, Some(2));

    // Each team assigns its own editor.
    roles.give("user", 1, "editor", None).await.unwrap();
    team(1);
    roles.give("user", 1, "editor", None).await.unwrap();

    assert!(roles.has("user", 1, "editor", None).await.unwrap());
    team(2);
    assert!(roles.has("user", 1, "editor", None).await.unwrap());
    no_team();
    assert!(!roles.has("user", 1, "editor", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn global_role_is_assigned_per_team(app: Application) {
    let roles = app.resolve::<Roles>().await;

    // Created with no team set: a global role.
    no_team();
    let global = roles.create("admin", None).await.unwrap();
    assert_eq!(global.team_id, None);

    // Assign it in team 1: visible in team 1 only.
    team(1);
    roles.give("user", 1, "admin", None).await.unwrap();
    assert!(roles.has("user", 1, "admin", None).await.unwrap());
    team(2);
    assert!(!roles.has("user", 1, "admin", None).await.unwrap());

    // Assign the same global role in team 2: now visible there too.
    roles.give("user", 1, "admin", None).await.unwrap();
    assert!(roles.has("user", 1, "admin", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn assignment_with_no_team_is_visible_only_with_no_team(app: Application) {
    let roles = app.resolve::<Roles>().await;
    roles.create("editor", None).await.unwrap();

    // Assigned with no team set: the global scope sees it...
    no_team();
    roles.give("user", 1, "editor", None).await.unwrap();
    assert!(roles.has("user", 1, "editor", None).await.unwrap());

    // ...but no team does. A global assignment does not apply across
    // teams; that is the fail-closed reading of upstream Spatie, whose
    // pivot filter is an exact match.
    team(1);
    assert!(!roles.has("user", 1, "editor", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn team_role_permissions_do_not_leak_through_inheritance(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    let roles = app.resolve::<Roles>().await;
    permissions.create("launch", None).await.unwrap();

    // A team-1 role with the launch permission.
    team(1);
    roles.create("owner", None).await.unwrap();
    roles
        .assign_permission("owner", "launch", None)
        .await
        .unwrap();
    roles.give("user", 1, "owner", None).await.unwrap();
    assert!(permissions.can("user", 1, "launch", None).await.unwrap());

    // Team 2 must not inherit it through the role, directly, or via
    // the cached permission list.
    team(2);
    assert!(!permissions.can("user", 1, "launch", None).await.unwrap());
    assert!(!roles.has("user", 1, "owner", None).await.unwrap());
    assert!(permissions
        .of_model("user", 1, None)
        .await
        .unwrap()
        .is_empty());
}

#[laravel::test(app = create)]
async fn sync_and_revoke_are_scoped_to_the_active_team(app: Application) {
    let roles = app.resolve::<Roles>().await;
    roles.create("editor", None).await.unwrap();
    roles.create("viewer", None).await.unwrap();

    // The user is an editor in team 1 and a viewer in team 2.
    team(1);
    roles.give("user", 1, "editor", None).await.unwrap();
    team(2);
    roles.give("user", 1, "viewer", None).await.unwrap();

    // Syncing team 1 to nothing strips team 1 only.
    team(1);
    roles.sync("user", 1, &[], None).await.unwrap();
    assert!(!roles.has("user", 1, "editor", None).await.unwrap());
    team(2);
    assert!(roles.has("user", 1, "viewer", None).await.unwrap());

    // Revoking in team 2 leaves team 1 alone (re-grant first).
    team(1);
    roles.give("user", 1, "editor", None).await.unwrap();
    team(2);
    roles.revoke("user", 1, "viewer", None).await.unwrap();
    assert!(!roles.has("user", 1, "viewer", None).await.unwrap());
    team(1);
    assert!(roles.has("user", 1, "editor", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn cache_is_isolated_per_team(app: Application) {
    let permissions = app.resolve::<Permissions>().await;
    permissions.create("deploy", None).await.unwrap();

    // Team 1 gets the permission and caches the list.
    team(1);
    permissions.give("user", 1, "deploy", None).await.unwrap();
    assert!(permissions.can("user", 1, "deploy", None).await.unwrap());

    // Team 2 must not be served team 1's cached list.
    team(2);
    assert!(!permissions.can("user", 1, "deploy", None).await.unwrap());

    // Revoking in team 1 leaves team 2 alone (it never had it) and
    // team 1 loses it.
    team(1);
    permissions.revoke("user", 1, "deploy", None).await.unwrap();
    assert!(!permissions.can("user", 1, "deploy", None).await.unwrap());
}

#[laravel::test(app = create)]
async fn find_role_prefers_the_team_role_over_the_global_role(app: Application) {
    let roles = app.resolve::<Roles>().await;

    no_team();
    let global = roles.create("editor", None).await.unwrap();
    let team_one = roles.create_in_team("editor", None, Some(1)).await.unwrap();
    assert_ne!(global.id, team_one.id);

    // In team 1 the team role wins.
    team(1);
    assert_eq!(
        roles.find("editor", "web").await.unwrap().unwrap().id,
        team_one.id
    );
    // In team 2 there is no team role, so the global one is found.
    team(2);
    assert_eq!(
        roles.find("editor", "web").await.unwrap().unwrap().id,
        global.id
    );
    // With no team set, the global role is found directly.
    no_team();
    assert_eq!(
        roles.find("editor", "web").await.unwrap().unwrap().id,
        global.id
    );
}

#[laravel::test(app = create)]
async fn delete_role_removes_only_the_resolved_role(app: Application) {
    let roles = app.resolve::<Roles>().await;

    no_team();
    roles.create("editor", None).await.unwrap();
    roles.create_in_team("editor", None, Some(1)).await.unwrap();

    // In team 1, delete removes the team role; the global survives.
    team(1);
    assert!(roles.delete("editor", None).await.unwrap());
    assert_eq!(
        roles.find("editor", "web").await.unwrap().unwrap().team_id,
        None
    );

    // With no team set, delete removes the global role.
    no_team();
    assert!(roles.delete("editor", None).await.unwrap());
    assert!(roles.find("editor", "web").await.unwrap().is_none());
}

#[laravel::test(app = create)]
async fn team_context_helpers_round_trip(app: Application) {
    let _permissions = app.resolve::<Permissions>().await;
    assert_eq!(get_permissions_team_id(), None);
    set_permissions_team_id(7);
    assert_eq!(get_permissions_team_id(), Some(7));
    clear_permissions_team_id();
    assert_eq!(get_permissions_team_id(), None);
}

// -- SetTeam middleware over HTTP -----------------------------------------

use laravel::auth::{Auth, Authenticatable, Authenticate, RememberToken};
use laravel::hash::PasswordHash;
use laravel::http::{Query, Request};
use laravel::model::{create, model};
use laravel::testing::MakesHttpRequests;
use laravel::time::Timestamp;
use rupirate_permission::{RequireRole, SetTeam};

/// A model user, for the middleware tests.
#[model]
#[derive(Authenticatable)]
pub struct TeamUser {
    pub id: i64,
    pub email: String,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// Test application with teams enabled, a session guard, a test-only
/// login route, a test-only route that stores the team in the session,
/// and admin routes behind `SetTeam` (header, then session) plus the
/// role middleware.
fn create_http() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", database_url())
        .with_env("PERMISSION_ENABLE_TEAMS", "true")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PermissionServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<laravel::model::Users<TeamUser>>();
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/test-login", test_login);
                route.get("/set-team-session", set_team_session);
                route
                    .middleware(SetTeam::from_header("X-Team-Id"))
                    .middleware(Authenticate)
                    .middleware(RequireRole::<TeamUser>::new(["admin"]))
                    .group(|route| {
                        route.get("/team-admin-header", team_admin);
                    });
                route
                    .middleware(SetTeam::from_session("team_id"))
                    .middleware(Authenticate)
                    .middleware(RequireRole::<TeamUser>::new(["admin"]))
                    .group(|route| {
                        route.get("/team-admin-session", team_admin);
                    });
            });
        })
        .create()
}

async fn team_admin() -> &'static str {
    "team admin ok"
}

#[laravel::query]
struct LoginQuery {
    user_id: i64,
}

async fn test_login(
    auth: Auth<TeamUser>,
    Query(query): Query<LoginQuery>,
) -> laravel::Result<String> {
    let user = TeamUser::find(query.user_id)
        .await?
        .ok_or_else(|| laravel::Error::msg("no such user"))?;
    auth.login(&user).await?;
    Ok("logged in".to_string())
}

#[laravel::query]
struct TeamQuery {
    team_id: i64,
}

/// Test-only: store the team id in the session, the way login would.
async fn set_team_session(
    Query(query): Query<TeamQuery>,
    request: Request,
) -> laravel::Result<String> {
    request.session()?.put("team_id", query.team_id);
    Ok("team set".to_string())
}

async fn ensure_team_users_table() {
    let connection = laravel::db::default_connection().unwrap();
    if !connection.schema().has_table("team_users").await.unwrap() {
        connection
            .schema()
            .create("team_users", |table| {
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

async fn make_team_user(email: &str) -> TeamUser {
    ensure_team_users_table().await;
    create!(TeamUser {
        email: email.to_owned(),
        password: laravel::hash::make("secret").await.unwrap(),
        remember_token: None,
    })
    .await
    .unwrap()
}

async fn login_http(app: &Application, user: &TeamUser) -> laravel::testing::TestResponse {
    app.get(format!("/test-login?user_id={}", user.id)).await
}

#[laravel::test(app = create_http)]
async fn set_team_from_header_scopes_the_check(app: Application) {
    let user = make_team_user("taylor@example.com").await;
    let roles = app.resolve::<Roles>().await;
    roles.create("admin", None).await.unwrap();
    // The user is an admin in team 1 only.
    set_permissions_team_id(1);
    roles.give("user", user.id, "admin", None).await.unwrap();
    clear_permissions_team_id();
    let login_response = login_http(&app, &user).await;
    login_response.assert_ok();

    // Team 1 header: allowed.
    app.get("/team-admin-header")
        .header("X-Team-Id", "1")
        .with_cookies_from(&login_response)
        .await
        .assert_ok()
        .assert_see("team admin ok");

    // Team 2 header: denied.
    app.get("/team-admin-header")
        .header("X-Team-Id", "2")
        .with_cookies_from(&login_response)
        .await
        .assert_status(403);

    // No header: no team, so only the global scope is checked: denied.
    app.get("/team-admin-header")
        .with_cookies_from(&login_response)
        .await
        .assert_status(403);
}

#[laravel::test(app = create_http)]
async fn set_team_from_session_scopes_the_check(app: Application) {
    let user = make_team_user("taylor@example.com").await;
    let roles = app.resolve::<Roles>().await;
    roles.create("admin", None).await.unwrap();
    set_permissions_team_id(1);
    roles.give("user", user.id, "admin", None).await.unwrap();
    clear_permissions_team_id();
    let login_response = login_http(&app, &user).await;
    login_response.assert_ok();

    // No team in the session yet: denied.
    app.get("/team-admin-session")
        .with_cookies_from(&login_response)
        .await
        .assert_status(403);

    // Store team 1 in the session: allowed.
    let set_response = app
        .get("/set-team-session?team_id=1")
        .with_cookies_from(&login_response)
        .await;
    set_response.assert_ok();
    app.get("/team-admin-session")
        .with_cookies_from(&set_response)
        .await
        .assert_ok()
        .assert_see("team admin ok");

    // Switch the session to team 2: denied.
    let set_response = app
        .get("/set-team-session?team_id=2")
        .with_cookies_from(&set_response)
        .await;
    set_response.assert_ok();
    app.get("/team-admin-session")
        .with_cookies_from(&set_response)
        .await
        .assert_status(403);
}
