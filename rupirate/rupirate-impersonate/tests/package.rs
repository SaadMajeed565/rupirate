use laravel::auth::{Auth, Authenticatable, UserProvider};
use laravel::container::Inject;
use laravel::hash::PasswordHash;
use laravel::http::Response;
use laravel::routing::Router;
use laravel::session::Session;
use laravel::testing::MakesHttpRequests;
use laravel::validation::{ValidRequest, Validate};
use laravel::Application;
use rupirate_impersonate::{
    protect_from_impersonation, CanBeImpersonated, CanImpersonate, ExpireImpersonation,
    ImpersonateConfig, ImpersonateServiceProvider, Impersonation, ImpersonationLeft,
    ImpersonationStarted,
};

/// The running example: an admin (1) who may impersonate, a plain
/// user (2), a second admin (3), and a protected account (4) that
/// may never be impersonated.
#[derive(Clone, Debug, PartialEq)]
struct User {
    id: i64,
    admin: bool,
    protected: bool,
    password: PasswordHash,
}

/// bcrypt hash of `password123`, as in the suspicious-login tests.
const TEST_PASSWORD_HASH: &str = "$2y$04$9ojBTe7sjXfx47WWCmEBiOr6Xe5ymtoX/bv.kIvRzARn83K8C1bSy";

fn user(id: i64) -> Option<User> {
    match id {
        1 => Some(User {
            id,
            admin: true,
            protected: false,
            password: PasswordHash::from(TEST_PASSWORD_HASH),
        }),
        2 => Some(User {
            id,
            admin: false,
            protected: false,
            password: PasswordHash::from(TEST_PASSWORD_HASH),
        }),
        3 => Some(User {
            id,
            admin: true,
            protected: false,
            password: PasswordHash::from(TEST_PASSWORD_HASH),
        }),
        4 => Some(User {
            id,
            admin: false,
            protected: true,
            password: PasswordHash::from(TEST_PASSWORD_HASH),
        }),
        _ => None,
    }
}

impl Authenticatable for User {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        Some(&self.password)
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

impl CanImpersonate for User {
    fn can_impersonate(&self) -> bool {
        self.admin
    }
}

impl CanBeImpersonated for User {
    fn can_be_impersonated(&self) -> bool {
        !self.protected
    }
}

struct Users;

impl UserProvider for Users {
    type User = User;

    async fn find(&self, id: &i64) -> laravel::Result<Option<User>> {
        Ok(user(*id))
    }

    async fn find_for_login(&self, _login: &str) -> laravel::Result<Option<User>> {
        Ok(None)
    }

    async fn update_password(&self, _user: &User, _password: &PasswordHash) -> laravel::Result<()> {
        Ok(())
    }

    async fn update_remember_token(&self, _user: &User, _token: &str) -> laravel::Result<()> {
        Ok(())
    }
}

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct TargetForm {
    #[validate(required)]
    target_id: i64,
}

/// Test-only login: log in as the named user without a password,
/// the way a test signs an admin in before exercising the feature.
async fn test_login(
    auth: Auth<User>,
    input: ValidRequest<TargetForm>,
) -> laravel::Result<Response> {
    let user = user(input.target_id).ok_or_else(|| laravel::abort(404))?;
    auth.login(&user).await?;
    Ok(Response::new(format!("logged in as {}", user.id)))
}

async fn take(
    impersonation: Inject<Impersonation>,
    auth: Auth<User>,
    session: Session,
    input: ValidRequest<TargetForm>,
) -> laravel::Result<Response> {
    let target = user(input.target_id).ok_or_else(|| laravel::abort(404))?;
    impersonation.take(&auth, &session, &target).await?;
    Ok(Response::new(format!("impersonating {}", target.id)))
}

async fn leave(
    impersonation: Inject<Impersonation>,
    auth: Auth<User>,
    session: Session,
) -> laravel::Result<Response> {
    impersonation
        .leave_with(&auth, &session, |id| async move { Ok(user(id)) })
        .await?;
    let me = auth.user().await?.map(|user| user.id).unwrap_or(0);
    Ok(Response::new(format!("back as {me}")))
}

async fn force_leave(
    impersonation: Inject<Impersonation>,
    auth: Auth<User>,
    session: Session,
) -> laravel::Result<Response> {
    impersonation.force_leave(&auth, &session).await?;
    Ok(Response::new("session ended"))
}

async fn whoami(
    impersonation: Inject<Impersonation>,
    auth: Auth<User>,
    session: Session,
) -> laravel::Result<Response> {
    let me = auth.user().await?.map(|user| user.id).unwrap_or(0);
    let impersonator = impersonation
        .impersonator_id::<User>(&session)
        .map(|id| id.to_string())
        .unwrap_or_else(|| "none".to_owned());
    Ok(Response::new(format!(
        "user {me} impersonator {impersonator}"
    )))
}

async fn sensitive() -> &'static str {
    "sensitive ok"
}

fn test_config() -> ImpersonateConfig {
    ImpersonateConfig {
        enabled: true,
        session_key: "impersonate".to_owned(),
        guard: "web".to_owned(),
        allow_impersonators: false,
        ttl_minutes: 60,
    }
}

/// Take through a disabled configuration: the kill switch.
async fn take_disabled(
    auth: Auth<User>,
    session: Session,
    input: ValidRequest<TargetForm>,
) -> laravel::Result<Response> {
    let mut config = test_config();
    config.enabled = false;
    let target = user(input.target_id).ok_or_else(|| laravel::abort(404))?;
    Impersonation::new(config)
        .take(&auth, &session, &target)
        .await?;
    Ok(Response::new("took"))
}

/// Leave through a disabled configuration: always allowed.
async fn leave_disabled(auth: Auth<User>, session: Session) -> laravel::Result<Response> {
    let mut config = test_config();
    config.enabled = false;
    Impersonation::new(config)
        .leave_with(&auth, &session, |id| async move { Ok(user(id)) })
        .await?;
    Ok(Response::new("left"))
}

/// Leave with a resolver that finds nobody: impersonator gone.
async fn leave_gone(
    impersonation: Inject<Impersonation>,
    auth: Auth<User>,
    session: Session,
) -> laravel::Result<Response> {
    impersonation
        .leave_with(&auth, &session, |_id| async move { Ok(None) })
        .await?;
    Ok(Response::new("left"))
}

/// Age the running impersonation past its TTL.
async fn age_state(
    impersonation: Inject<Impersonation>,
    session: Session,
) -> laravel::Result<Response> {
    let mut state = impersonation
        .current(&session)
        .ok_or_else(|| laravel::abort(404))?;
    state.started_at -= 2 * 60 * 60;
    session.put("impersonate", state);
    Ok(Response::new("aged"))
}

/// Replace the state with garbage, as a colliding session key or
/// a stale deploy might.
async fn corrupt_state(session: Session) -> laravel::Result<Response> {
    session.put("impersonate", "garbage");
    Ok(Response::new("corrupted"))
}

async fn fail_started(_event: laravel::event::Event<ImpersonationStarted>) -> laravel::Result<()> {
    Err(laravel::abort(500))
}

fn create() -> Application {
    create_with_envs([])
}

fn create_allow_impersonators() -> Application {
    create_with_envs([("IMPERSONATE_ALLOW_IMPERSONATORS", "true")])
}

fn create_failing_audit() -> Application {
    create_inner([], true)
}

fn create_with_envs<const N: usize>(envs: [(&str, &str); N]) -> Application {
    create_inner(envs, false)
}

fn create_inner<const N: usize>(envs: [(&str, &str); N], failing_audit: bool) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SESSION_DRIVER", "memory")
        .with_envs(envs)
        .refresh_database()
        .with_providers(|providers| {
            providers.add(ImpersonateServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<Users>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(Users) });
        })
        .with_events(move |events, _| {
            if failing_audit {
                events.listen(fail_started);
            }
        })
        .with_routing(|routing, _| {
            routing.web(|routes: &mut Router| {
                routes.post("/test-login", test_login);
                routes.post("/take", take);
                routes.post("/leave", leave);
                routes.post("/force-leave", force_leave);
                routes.post("/take-disabled", take_disabled);
                routes.post("/leave-disabled", leave_disabled);
                routes.post("/leave-gone", leave_gone);
                routes.post("/age-state", age_state);
                routes.post("/corrupt-state", corrupt_state);
                routes
                    .get("/expiring-whoami", whoami)
                    .middleware(ExpireImpersonation);
                routes.get("/whoami", whoami);
                routes
                    .post("/sensitive", sensitive)
                    .middleware(protect_from_impersonation);
            });
        })
        .create()
}

async fn login_as(app: &Application, id: i64) -> laravel::testing::TestResponse {
    let response = app
        .post("/test-login")
        .form([("target_id", id.to_string())])
        .await;
    response.assert_ok();
    response
}

#[laravel::test(app = create)]
async fn admin_takes_and_leaves_an_impersonation(app: Application) {
    let events = laravel::event::fake();
    let r1 = login_as(&app, 1).await;
    let r2 = app
        .post("/take")
        .with_cookies_from(&r1)
        .form([("target_id", "2")])
        .await;
    r2.assert_ok().assert_see("impersonating 2");
    let r3 = app
        .get("/whoami")
        .with_cookies_from(&r1)
        .with_cookies_from(&r2)
        .await;
    r3.assert_ok().assert_see("user 2 impersonator 1");
    // The impersonator's pre-take session cookie is dead: the
    // session ID rotated at the take, so replaying it is a guest.
    app.get("/whoami")
        .with_cookies_from(&r1)
        .await
        .assert_see("user 0 impersonator none");

    let r4 = app
        .post("/leave")
        .with_cookies_from(&r1)
        .with_cookies_from(&r2)
        .with_cookies_from(&r3)
        .form([("x", "y")])
        .await;
    r4.assert_ok().assert_see("back as 1");
    let r5 = app
        .get("/whoami")
        .with_cookies_from(&r1)
        .with_cookies_from(&r2)
        .with_cookies_from(&r3)
        .with_cookies_from(&r4)
        .await;
    r5.assert_ok().assert_see("user 1 impersonator none");
    // The impersonated session cookie is dead after leaving.
    app.get("/whoami")
        .with_cookies_from(&r2)
        .await
        .assert_see("user 0 impersonator none");

    let started = events.dispatched::<ImpersonationStarted>();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].impersonator_id, "1");
    assert_eq!(started[0].impersonated_id, "2");
    assert_eq!(started[0].guard, "web");
    let left = events.dispatched::<ImpersonationLeft>();
    assert_eq!(left.len(), 1);
    assert!(!left[0].forced);
}

#[laravel::test(app = create)]
async fn sensitive_routes_refuse_impersonated_sessions(app: Application) {
    let r1 = login_as(&app, 1).await;
    let r2 = app
        .post("/sensitive")
        .with_cookies_from(&r1)
        .form([("x", "y")])
        .await;
    r2.assert_ok();

    let r3 = app
        .post("/take")
        .with_cookies_from(&r1)
        .with_cookies_from(&r2)
        .form([("target_id", "2")])
        .await;
    r3.assert_ok();
    let r4 = app
        .post("/sensitive")
        .with_cookies_from(&r1)
        .with_cookies_from(&r2)
        .with_cookies_from(&r3)
        .form([("x", "y")])
        .await;
    r4.assert_status(403);

    let r5 = app
        .post("/leave")
        .with_cookies_from(&r1)
        .with_cookies_from(&r2)
        .with_cookies_from(&r3)
        .with_cookies_from(&r4)
        .form([("x", "y")])
        .await;
    r5.assert_ok();
    let r6 = app
        .post("/sensitive")
        .with_cookies_from(&r1)
        .with_cookies_from(&r2)
        .with_cookies_from(&r3)
        .with_cookies_from(&r4)
        .with_cookies_from(&r5)
        .form([("x", "y")])
        .await;
    r6.assert_ok();
}

#[laravel::test(app = create)]
async fn force_leave_ends_the_session(app: Application) {
    let events = laravel::event::fake();
    let r1 = login_as(&app, 1).await;
    let r2 = app
        .post("/take")
        .with_cookies_from(&r1)
        .form([("target_id", "2")])
        .await;
    r2.assert_ok();

    let r3 = app
        .post("/force-leave")
        .with_cookies_from(&r1)
        .with_cookies_from(&r2)
        .form([("x", "y")])
        .await;
    r3.assert_ok().assert_see("session ended");
    let r4 = app
        .get("/whoami")
        .with_cookies_from(&r1)
        .with_cookies_from(&r2)
        .with_cookies_from(&r3)
        .await;
    r4.assert_ok().assert_see("user 0 impersonator none");

    let left = events.dispatched::<ImpersonationLeft>();
    assert_eq!(left.len(), 1);
    assert!(left[0].forced);
}

#[laravel::test(app = create)]
async fn kill_switch_blocks_takes_but_never_traps_a_leave(app: Application) {
    let r1 = login_as(&app, 1).await;
    let r2 = app
        .post("/take-disabled")
        .with_cookies_from(&r1)
        .form([("target_id", "2")])
        .await;
    r2.assert_status(403);
    app.get("/whoami")
        .with_cookies_from(&r1)
        .with_cookies_from(&r2)
        .await
        .assert_see("user 1 impersonator none");

    let r3 = app
        .post("/take")
        .with_cookies_from(&r1)
        .with_cookies_from(&r2)
        .form([("target_id", "2")])
        .await;
    r3.assert_ok();
    let r4 = app
        .post("/leave-disabled")
        .with_cookies_from(&r3)
        .form([("x", "y")])
        .await;
    r4.assert_ok().assert_see("left");
    app.get("/whoami")
        .with_cookies_from(&r4)
        .await
        .assert_see("user 1 impersonator none");
}

#[laravel::test(app = create_allow_impersonators)]
async fn allow_impersonators_opens_the_admin_path_on_purpose(app: Application) {
    let r1 = login_as(&app, 1).await;
    let r2 = app
        .post("/take")
        .with_cookies_from(&r1)
        .form([("target_id", "3")])
        .await;
    r2.assert_ok();
    app.get("/whoami")
        .with_cookies_from(&r2)
        .await
        .assert_see("user 3 impersonator 1");
}

#[laravel::test(app = create)]
async fn expired_impersonation_is_ended_by_the_middleware(app: Application) {
    let events = laravel::event::fake();
    let r1 = login_as(&app, 1).await;
    let r2 = app
        .post("/take")
        .with_cookies_from(&r1)
        .form([("target_id", "2")])
        .await;
    r2.assert_ok();
    // Fresh impersonation passes the expiry middleware.
    let r3 = app.get("/expiring-whoami").with_cookies_from(&r2).await;
    r3.assert_ok().assert_see("user 2 impersonator 1");

    let r4 = app
        .post("/age-state")
        .with_cookies_from(&r3)
        .form([("x", "y")])
        .await;
    r4.assert_ok();
    let r5 = app.get("/expiring-whoami").with_cookies_from(&r4).await;
    r5.assert_status(403);
    // Session invalidated: a guest now, no impersonation state.
    app.get("/whoami")
        .with_cookies_from(&r5)
        .await
        .assert_see("user 0 impersonator none");
    let left = events.dispatched::<ImpersonationLeft>();
    assert_eq!(left.len(), 1);
    assert!(left[0].forced);
}

#[laravel::test(app = create)]
async fn corrupt_state_fails_closed_and_force_leave_clears_it(app: Application) {
    let r1 = login_as(&app, 1).await;
    let r2 = app
        .post("/take")
        .with_cookies_from(&r1)
        .form([("target_id", "2")])
        .await;
    r2.assert_ok();
    let r3 = app
        .post("/corrupt-state")
        .with_cookies_from(&r2)
        .form([("x", "y")])
        .await;
    r3.assert_ok();
    // Sensitive routes stay closed and nesting stays refused,
    // even though the state no longer parses.
    app.post("/sensitive")
        .with_cookies_from(&r3)
        .form([("x", "y")])
        .await
        .assert_status(403);
    app.post("/take")
        .with_cookies_from(&r3)
        .form([("target_id", "4")])
        .await
        .assert_status(409);
    // Leaving corrupt state is refused; force-leave ends it.
    app.post("/leave")
        .with_cookies_from(&r3)
        .form([("x", "y")])
        .await
        .assert_status(403);
    let r4 = app
        .post("/force-leave")
        .with_cookies_from(&r3)
        .form([("x", "y")])
        .await;
    r4.assert_ok();
    app.get("/whoami")
        .with_cookies_from(&r4)
        .await
        .assert_see("user 0 impersonator none");
}

#[laravel::test(app = create)]
async fn a_gone_impersonator_keeps_the_impersonation_running(app: Application) {
    let r1 = login_as(&app, 1).await;
    let r2 = app
        .post("/take")
        .with_cookies_from(&r1)
        .form([("target_id", "2")])
        .await;
    r2.assert_ok();
    let r3 = app
        .post("/leave-gone")
        .with_cookies_from(&r2)
        .form([("x", "y")])
        .await;
    r3.assert_status(403);
    app.get("/whoami")
        .with_cookies_from(&r3)
        .await
        .assert_see("user 2 impersonator 1");
}

#[laravel::test(app = create_failing_audit)]
async fn a_failed_audit_listener_rolls_the_take_back(app: Application) {
    let r1 = login_as(&app, 1).await;
    let r2 = app
        .post("/take")
        .with_cookies_from(&r1)
        .form([("target_id", "2")])
        .await;
    r2.assert_status(500);
    // Back as the admin, no impersonation state: the take never
    // ran unaudited.
    app.get("/whoami")
        .with_cookies_from(&r2)
        .await
        .assert_see("user 1 impersonator none");
}
