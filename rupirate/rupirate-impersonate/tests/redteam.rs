//! Hostile paths: privilege escalation, nesting, leaving as
//! somebody else, and refusals that must leave the session
//! untouched and on the audit trail.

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
    CanBeImpersonated, CanImpersonate, ImpersonateConfig, ImpersonateError,
    ImpersonateServiceProvider, Impersonation, ImpersonationDenied,
};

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
    async fn update_password(&self, _u: &User, _p: &PasswordHash) -> laravel::Result<()> {
        Ok(())
    }
    async fn update_remember_token(&self, _u: &User, _t: &str) -> laravel::Result<()> {
        Ok(())
    }
}

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct TargetForm {
    #[validate(required)]
    target_id: i64,
}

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

/// Leave as a caller-chosen user: the hostile variant. The package
/// must refuse anyone but the recorded impersonator.
async fn leave_as(
    impersonation: Inject<Impersonation>,
    auth: Auth<User>,
    session: Session,
    input: ValidRequest<TargetForm>,
) -> laravel::Result<Response> {
    let offered = user(input.target_id).ok_or_else(|| laravel::abort(404))?;
    impersonation.leave(&auth, &session, &offered).await?;
    Ok(Response::new(format!("back as {}", offered.id)))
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

async fn force_leave(
    impersonation: Inject<Impersonation>,
    auth: Auth<User>,
    session: Session,
) -> laravel::Result<Response> {
    impersonation.force_leave(&auth, &session).await?;
    Ok(Response::new("session ended"))
}

/// Leave through an impersonation configured for another guard:
/// the recorded state belongs to `web`, this claims `admin`.
async fn leave_other_guard(auth: Auth<User>, session: Session) -> laravel::Result<Response> {
    let impersonation = Impersonation::new(ImpersonateConfig {
        enabled: true,
        session_key: "impersonate".to_owned(),
        guard: "admin".to_owned(),
        allow_impersonators: false,
        ttl_minutes: 60,
    });
    impersonation
        .leave_with(&auth, &session, |id| async move { Ok(user(id)) })
        .await?;
    Ok(Response::new("left"))
}

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SESSION_DRIVER", "memory")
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
        .with_routing(|routing, _| {
            routing.web(|routes: &mut Router| {
                routes.post("/test-login", test_login);
                routes.post("/take", take);
                routes.post("/leave-as", leave_as);
                routes.post("/force-leave", force_leave);
                routes.post("/leave-other-guard", leave_other_guard);
                routes.get("/whoami", whoami);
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

async fn take_target(
    app: &Application,
    id: i64,
    jar: &[laravel::testing::TestResponse],
) -> laravel::testing::TestResponse {
    let mut request = app.post("/take");
    for response in jar {
        request = request.with_cookies_from(response);
    }
    request.form([("target_id", id.to_string())]).await
}

async fn whoami_req(
    app: &Application,
    jar: &[laravel::testing::TestResponse],
) -> laravel::testing::TestResponse {
    let mut request = app.get("/whoami");
    for response in jar {
        request = request.with_cookies_from(response);
    }
    request.await
}

async fn leave_as_req(
    app: &Application,
    id: i64,
    jar: &[laravel::testing::TestResponse],
) -> laravel::testing::TestResponse {
    let mut request = app.post("/leave-as");
    for response in jar {
        request = request.with_cookies_from(response);
    }
    request.form([("target_id", id.to_string())]).await
}

#[laravel::test(app = create)]
async fn a_plain_user_cannot_impersonate_anyone(app: Application) {
    let events = laravel::event::fake();
    let r1 = login_as(&app, 2).await;
    let r2 = take_target(&app, 4, std::slice::from_ref(&r1)).await;
    r2.assert_status(403);
    // Still themselves, no impersonation state.
    whoami_req(&app, &[r1, r2])
        .await
        .assert_see("user 2 impersonator none");
    let denied = events.dispatched::<ImpersonationDenied>();
    assert_eq!(denied.len(), 1);
    assert_eq!(denied[0].impersonator_id.as_deref(), Some("2"));
    assert_eq!(denied[0].reason, ImpersonateError::CannotImpersonate);
}

#[laravel::test(app = create)]
async fn a_guest_cannot_impersonate(app: Application) {
    take_target(&app, 2, &[]).await.assert_status(401);
    whoami_req(&app, &[])
        .await
        .assert_see("user 0 impersonator none");
}

#[laravel::test(app = create)]
async fn an_admin_cannot_become_another_admin(app: Application) {
    let r1 = login_as(&app, 1).await;
    // Target 3 can impersonate: escalation path, refused.
    let r2 = take_target(&app, 3, std::slice::from_ref(&r1)).await;
    r2.assert_status(403);
    whoami_req(&app, &[r1, r2])
        .await
        .assert_see("user 1 impersonator none");
}

#[laravel::test(app = create)]
async fn a_protected_account_cannot_be_impersonated(app: Application) {
    let r1 = login_as(&app, 1).await;
    let r2 = take_target(&app, 4, std::slice::from_ref(&r1)).await;
    r2.assert_status(403);
    whoami_req(&app, &[r1, r2])
        .await
        .assert_see("user 1 impersonator none");
}

#[laravel::test(app = create)]
async fn self_impersonation_is_refused(app: Application) {
    let r1 = login_as(&app, 1).await;
    let r2 = take_target(&app, 1, std::slice::from_ref(&r1)).await;
    r2.assert_status(403);
    whoami_req(&app, &[r1, r2])
        .await
        .assert_see("user 1 impersonator none");
}

#[laravel::test(app = create)]
async fn impersonations_do_not_nest(app: Application) {
    let r1 = login_as(&app, 1).await;
    let r2 = take_target(&app, 2, std::slice::from_ref(&r1)).await;
    r2.assert_ok();
    // Now acting as user 2. A second take, of anyone, is refused:
    // the chain must not lose the real actor.
    let r3 = take_target(&app, 4, &[r1, r2]).await;
    r3.assert_status(409);
    // r1 and r2 were moved into the jar above; whoami with only
    // the latest response still carries the session cookie it set.
    whoami_req(&app, std::slice::from_ref(&r3))
        .await
        .assert_see("user 2 impersonator 1");
}

#[laravel::test(app = create)]
async fn leaving_as_somebody_else_is_refused(app: Application) {
    let r1 = login_as(&app, 1).await;
    let r2 = take_target(&app, 2, std::slice::from_ref(&r1)).await;
    r2.assert_ok();
    // Offer the other admin as the impersonator: refused, and the
    // impersonation keeps running as user 2.
    let r3 = leave_as_req(&app, 3, &[r1, r2]).await;
    r3.assert_status(403);
    let r4 = whoami_req(&app, std::slice::from_ref(&r3)).await;
    r4.assert_see("user 2 impersonator 1");
    // The real impersonator can still leave.
    leave_as_req(&app, 1, &[r3, r4])
        .await
        .assert_ok()
        .assert_see("back as 1");
}

#[laravel::test(app = create)]
async fn leaving_without_impersonating_is_refused(app: Application) {
    let r1 = login_as(&app, 1).await;
    let r2 = leave_as_req(&app, 1, std::slice::from_ref(&r1)).await;
    r2.assert_status(409);
    whoami_req(&app, &[r1, r2])
        .await
        .assert_see("user 1 impersonator none");
}

#[laravel::test(app = create)]
async fn leaving_after_logging_in_as_somebody_else_is_refused(app: Application) {
    let events = laravel::event::fake();
    let r1 = login_as(&app, 1).await;
    let r2 = take_target(&app, 2, std::slice::from_ref(&r1)).await;
    r2.assert_ok();
    // The same session now logs in as user 3 (another tab, a
    // login form). The impersonation state is still there, but
    // the session is no longer the impersonated user: leaving
    // must not hand it to admin 1.
    let r3 = app
        .post("/test-login")
        .with_cookies_from(&r2)
        .form([("target_id", "3")])
        .await;
    r3.assert_ok();
    let r4 = leave_as_req(&app, 1, std::slice::from_ref(&r3)).await;
    r4.assert_status(403);
    whoami_req(&app, std::slice::from_ref(&r4))
        .await
        .assert_see("user 3 impersonator 1");
    let denied = events.dispatched::<ImpersonationDenied>();
    assert_eq!(denied.len(), 1);
    assert_eq!(denied[0].reason, ImpersonateError::ImpersonatedMismatch);
    // Force-leave is still the way out.
    let r5 = app
        .post("/force-leave")
        .with_cookies_from(&r4)
        .form([("x", "y")])
        .await;
    r5.assert_ok();
    whoami_req(&app, std::slice::from_ref(&r5))
        .await
        .assert_see("user 0 impersonator none");
}

#[laravel::test(app = create)]
async fn leaving_through_another_guard_is_refused(app: Application) {
    let events = laravel::event::fake();
    let r1 = login_as(&app, 1).await;
    let r2 = take_target(&app, 2, std::slice::from_ref(&r1)).await;
    r2.assert_ok();
    let r3 = app
        .post("/leave-other-guard")
        .with_cookies_from(&r2)
        .form([("x", "y")])
        .await;
    r3.assert_status(403);
    whoami_req(&app, std::slice::from_ref(&r3))
        .await
        .assert_see("user 2 impersonator 1");
    let denied = events.dispatched::<ImpersonationDenied>();
    assert_eq!(denied.len(), 1);
    assert_eq!(denied[0].reason, ImpersonateError::GuardMismatch);
    // The right guard can still leave.
    leave_as_req(&app, 1, std::slice::from_ref(&r3))
        .await
        .assert_ok()
        .assert_see("back as 1");
}

fn config_with(session_key: &str, guard: &str, ttl_minutes: u64) -> ImpersonateConfig {
    ImpersonateConfig {
        enabled: true,
        session_key: session_key.to_owned(),
        guard: guard.to_owned(),
        allow_impersonators: false,
        ttl_minutes,
    }
}

#[test]
fn session_keys_that_could_overwrite_framework_state_fail_validation() {
    // `_auth.web` is the framework auth record, `_token` the CSRF
    // token, dotted keys write nested session paths.
    for key in [
        "",
        " ",
        "_auth.web",
        "_token",
        "_flash",
        "a.b",
        "a b",
        "9lives",
        "-x",
    ] {
        assert!(
            config_with(key, "web", 60).validate().is_err(),
            "key {key:?} must be refused"
        );
    }
    for key in ["impersonate", "impersonated_by", "admin-impersonate2"] {
        assert!(
            config_with(key, "web", 60).validate().is_ok(),
            "key {key:?}"
        );
    }
}

#[test]
fn guard_names_and_ttl_are_validated() {
    for guard in ["", "web guard", "web\nforged", "_web", "a.b"] {
        assert!(
            config_with("impersonate", guard, 60).validate().is_err(),
            "guard {guard:?} must be refused"
        );
    }
    assert!(config_with("impersonate", "admin-web_2", 60)
        .validate()
        .is_ok());
    assert!(config_with("impersonate", "web", 0).validate().is_ok());
    assert!(config_with("impersonate", "web", 10_080).validate().is_ok());
    assert!(config_with("impersonate", "web", 10_081)
        .validate()
        .is_err());
    assert!(config_with("impersonate", "web", u64::MAX)
        .validate()
        .is_err());
}

#[test]
#[should_panic(expected = "invalid impersonate configuration")]
fn constructing_with_a_framework_session_key_panics() {
    let _ = Impersonation::new(config_with("_auth.web", "web", 60));
}

#[test]
fn refusals_map_to_client_error_statuses() {
    assert_eq!(ImpersonateError::NotAuthenticated.status(), 401);
    assert_eq!(ImpersonateError::AlreadyImpersonating.status(), 409);
    assert_eq!(ImpersonateError::NotImpersonating.status(), 409);
    assert_eq!(ImpersonateError::CannotImpersonate.status(), 403);
    assert_eq!(ImpersonateError::TargetCanImpersonate.status(), 403);
    assert_eq!(ImpersonateError::GuardMismatch.status(), 403);
    assert_eq!(ImpersonateError::InvalidState.status(), 403);
}
