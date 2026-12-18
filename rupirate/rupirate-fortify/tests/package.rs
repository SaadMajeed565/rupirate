use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::auth::{
    Auth, Authenticatable, EmailVerification, MustVerifyEmail, Passwords, RememberToken,
    UserProvider,
};
use laravel::container::Inject;
use laravel::hash::{Password, PasswordHash};
use laravel::http::Response;
use laravel::mail::Address;
use laravel::routing::Router;
use laravel::session::Session;
use laravel::testing::MakesHttpRequests;
use laravel::time::Timestamp;
use laravel::validation::{ValidRequest, Validate};
use laravel::Application;
use rupirate_fortify::{
    require_password_confirmation, CreateUserError, Fortify, FortifyServiceProvider, LoginOutcome,
    RegistrationInput, StoredTwoFactor, TotpSecret,
};

#[derive(Clone, Debug, Authenticatable, MustVerifyEmail)]
struct User {
    id: i64,
    name: String,
    email: String,
    email_verified_at: Option<Timestamp>,
    password: Option<PasswordHash>,
    remember_token: Option<RememberToken>,
}

impl From<&User> for Address {
    fn from(user: &User) -> Self {
        Address::new(&user.email)
    }
}

struct Record {
    user: User,
    two_factor: Option<StoredTwoFactor>,
}

static STORE: Mutex<Vec<Record>> = Mutex::new(Vec::new());
static NEXT_ID: Mutex<i64> = Mutex::new(1000);

fn find_user(id: i64) -> Option<User> {
    STORE
        .lock()
        .unwrap()
        .iter()
        .find(|r| r.user.id == id)
        .map(|r| r.user.clone())
}

fn find_by_email(email: &str) -> Option<User> {
    STORE
        .lock()
        .unwrap()
        .iter()
        .find(|r| r.user.email == email)
        .map(|r| r.user.clone())
}

struct Users;

impl UserProvider for Users {
    type User = User;

    async fn find(&self, id: &i64) -> laravel::Result<Option<User>> {
        Ok(find_user(*id))
    }

    async fn find_for_login(&self, login: &str) -> laravel::Result<Option<User>> {
        Ok(find_by_email(login))
    }

    async fn update_password(&self, user: &User, password: &PasswordHash) -> laravel::Result<()> {
        let mut store = STORE.lock().unwrap();
        if let Some(record) = store.iter_mut().find(|r| r.user.id == user.id) {
            record.user.password = Some(password.clone());
        }
        Ok(())
    }

    async fn update_remember_token(&self, user: &User, token: &str) -> laravel::Result<()> {
        let mut store = STORE.lock().unwrap();
        if let Some(record) = store.iter_mut().find(|r| r.user.id == user.id) {
            record.user.remember_token = Some(RememberToken::from(token));
        }
        Ok(())
    }

    async fn mark_email_as_verified(&self, user: &User) -> laravel::Result<()> {
        let mut store = STORE.lock().unwrap();
        if let Some(record) = store.iter_mut().find(|r| r.user.id == user.id) {
            record.user.email_verified_at = Some(Timestamp::now());
        }
        Ok(())
    }
}

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct RegisterForm {
    #[validate(required)]
    name: String,
    #[validate(required)]
    email: String,
    #[validate(required)]
    password: String,
    #[validate(required)]
    password_confirmation: String,
}

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct LoginForm {
    #[validate(required)]
    email: String,
    #[validate(required)]
    password: Password,
}

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct CodeForm {
    #[validate(required)]
    code: String,
}

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct PasswordForm {
    #[validate(required)]
    password: Password,
}

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct UpdatePasswordForm {
    #[validate(required)]
    current_password: Password,
    #[validate(required)]
    password: String,
    #[validate(required)]
    password_confirmation: String,
}

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct EmailForm {
    #[validate(required)]
    email: String,
}

async fn register(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    input: ValidRequest<RegisterForm>,
) -> laravel::Result<Response> {
    let form = RegistrationInput {
        name: input.name.clone(),
        email: input.email.clone(),
        password: input.password.clone(),
        password_confirmation: input.password_confirmation.clone(),
    };
    let user = fortify
        .registration()
        .register(&form, |prepared| async move {
            let mut store = STORE.lock().unwrap();
            if store.iter().any(|r| r.user.email == prepared.email) {
                return Err(CreateUserError::Duplicate);
            }
            let mut next = NEXT_ID.lock().unwrap();
            *next += 1;
            let user = User {
                id: *next,
                name: prepared.name,
                email: prepared.email,
                email_verified_at: None,
                password: Some(prepared.password_hash),
                remember_token: None,
            };
            store.push(Record {
                user: user.clone(),
                two_factor: None,
            });
            Ok(user)
        })
        .await?;
    auth.login(&user).await?;
    Ok(Response::new(format!("registered {}", user.id)))
}

async fn login(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    session: Session,
    input: ValidRequest<LoginForm>,
) -> laravel::Result<Response> {
    let ip = input.request().ip().to_string();
    let outcome = fortify
        .authentication()
        .attempt(
            &auth,
            &session,
            &input.email,
            &input.password,
            &ip,
            false,
            |user| {
                let id = user.id;
                async move {
                    Ok(STORE
                        .lock()
                        .unwrap()
                        .iter()
                        .find(|r| r.user.id == id)
                        .and_then(|r| r.two_factor.clone()))
                }
            },
        )
        .await?;
    Ok(Response::new(match outcome {
        LoginOutcome::Authenticated(user) => format!("logged in {}", user.id),
        LoginOutcome::TwoFactorRequired { .. } => "two-factor required".to_owned(),
    }))
}

async fn challenge(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    session: Session,
    input: ValidRequest<CodeForm>,
) -> laravel::Result<Response> {
    let pending = fortify
        .authentication()
        .pending(&session)
        .ok_or_else(|| laravel::abort(403))?;
    let id = pending.user_id.as_i64().unwrap_or(0);
    let user = find_user(id).ok_or_else(|| laravel::abort(404))?;
    let stored = STORE
        .lock()
        .unwrap()
        .iter()
        .find(|r| r.user.id == id)
        .and_then(|r| r.two_factor.clone())
        .ok_or_else(|| laravel::abort(404))?;
    let updated = fortify
        .authentication()
        .complete_two_factor(&auth, &session, &user, &stored, &input.code)
        .await?;
    let mut store = STORE.lock().unwrap();
    if let Some(record) = store.iter_mut().find(|r| r.user.id == id) {
        record.two_factor = Some(updated);
    }
    Ok(Response::new(format!("logged in {}", user.id)))
}

async fn whoami(auth: Auth<User>) -> laravel::Result<Response> {
    let me = auth.user().await?.map(|u| u.id).unwrap_or(0);
    Ok(Response::new(format!("user {me}")))
}

async fn logout(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    session: Session,
) -> laravel::Result<Response> {
    fortify.authentication().logout(&auth, &session).await?;
    Ok(Response::new("logged out"))
}

async fn two_factor_begin(fortify: Inject<Fortify>, auth: Auth<User>) -> laravel::Result<Response> {
    let user = auth.user().await?.ok_or_else(|| laravel::abort(403))?;
    let enrollment = fortify.two_factor().begin(&user.email)?;
    let mut store = STORE.lock().unwrap();
    if let Some(record) = store.iter_mut().find(|r| r.user.id == user.id) {
        record.two_factor = Some(enrollment.stored.clone());
    }
    Ok(Response::new(format!(
        "{} codes:{}",
        enrollment.otpauth_uri,
        enrollment.recovery_codes.join(",")
    )))
}

async fn two_factor_confirm(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    input: ValidRequest<CodeForm>,
) -> laravel::Result<Response> {
    let user = auth.user().await?.ok_or_else(|| laravel::abort(403))?;
    let stored = STORE
        .lock()
        .unwrap()
        .iter()
        .find(|r| r.user.id == user.id)
        .and_then(|r| r.two_factor.clone())
        .ok_or_else(|| laravel::abort(404))?;
    let confirmed = fortify
        .two_factor()
        .confirm(&user, &stored, &input.code)
        .await?;
    let mut store = STORE.lock().unwrap();
    if let Some(record) = store.iter_mut().find(|r| r.user.id == user.id) {
        record.two_factor = Some(confirmed);
    }
    Ok(Response::new("two-factor enabled"))
}

async fn confirm_password(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    session: Session,
    input: ValidRequest<PasswordForm>,
) -> laravel::Result<Response> {
    fortify
        .password_confirmation()
        .confirm(&auth, &session, &input.password)
        .await?;
    Ok(Response::new("confirmed"))
}

async fn sensitive(_session: Session) -> laravel::Result<Response> {
    Ok(Response::new("sensitive ok"))
}

async fn update_password(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    input: ValidRequest<UpdatePasswordForm>,
) -> laravel::Result<Response> {
    let user = auth.user().await?.ok_or_else(|| laravel::abort(403))?;
    fortify
        .profile()
        .update_password(
            &auth,
            &input.current_password,
            &input.password,
            &input.password_confirmation,
            Some(&user.email),
            Some(&user.name),
        )
        .await?;
    Ok(Response::new("password updated"))
}

#[laravel::auth::page(verify_email)]
async fn verify_page(_verification: EmailVerification<User>) -> laravel::Result<Response> {
    Ok(Response::new("verify page"))
}

#[laravel::auth::page(reset_password)]
async fn reset_page(_session: Session) -> laravel::Result<Response> {
    Ok(Response::new("reset page"))
}

async fn forgot(
    fortify: Inject<Fortify>,
    passwords: Passwords<User>,
    input: ValidRequest<EmailForm>,
) -> laravel::Result<Response> {
    let message = fortify
        .password_reset()
        .request(&passwords, &input.email, &input.request().ip().to_string())
        .await?;
    Ok(Response::new(message))
}

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SESSION_DRIVER", "memory")
        .with_env("BCRYPT_ROUNDS", "4")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(FortifyServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<Users>();
            auth.discover(env!("CARGO_CRATE_NAME"));
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(Users) });
        })
        .with_routing(|routing, _| {
            routing.web(|routes: &mut Router| {
                routes.post("/register", register);
                routes.post("/login", login);
                routes.post("/login/two-factor", challenge);
                routes.post("/logout", logout);
                routes.get("/whoami", whoami);
                routes.post("/two-factor/begin", two_factor_begin);
                routes.post("/two-factor/confirm", two_factor_confirm);
                routes.post("/confirm-password", confirm_password);
                routes
                    .post("/sensitive", sensitive)
                    .middleware(require_password_confirmation);
                routes.post("/password", update_password);
                routes.post("/forgot-password", forgot);
                routes.get("/reset-password/{token}", reset_page);
                routes.get("/verify-email/{id}/{hash}", verify_page);
            });
        })
        .create()
}

async fn register_user(app: &Application, email: &str) -> laravel::testing::TestResponse {
    let response = app
        .post("/register")
        .form([
            ("name", "Ada Lovelace"),
            ("email", email),
            ("password", "correct horse battery"),
            ("password_confirmation", "correct horse battery"),
        ])
        .await;
    response.assert_ok();
    response
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[laravel::test(app = create)]
async fn register_login_logout_round_trip(app: Application) {
    let r1 = register_user(&app, "ada@example.com").await;
    let r2 = app.get("/whoami").with_cookies_from(&r1).await;
    r2.assert_ok();
    assert!(!r2.text().contains("user 0"), "{}", r2.text());

    let r3 = app
        .post("/logout")
        .with_cookies_from(&r1)
        .form([("x", "y")])
        .await;
    r3.assert_ok().assert_see("logged out");
    let r4 = app
        .get("/whoami")
        .with_cookies_from(&r1)
        .with_cookies_from(&r3)
        .await;
    r4.assert_ok().assert_see("user 0");

    let r5 = app
        .post("/login")
        .form([
            ("email", "ADA@example.com"),
            ("password", "correct horse battery"),
        ])
        .await;
    r5.assert_ok().assert_see("logged in");
}

#[laravel::test(app = create)]
async fn duplicate_registration_is_generic(app: Application) {
    register_user(&app, "dup@example.com").await;
    let response = app
        .post("/register")
        .form([
            ("name", "Other Person"),
            ("email", "dup@example.com"),
            ("password", "another strong password"),
            ("password_confirmation", "another strong password"),
        ])
        .await;
    response.assert_status(422);
    // The refusal renders no account detail: no email, no hint
    // that the address is taken. The generic message itself is
    // asserted in the red-team tests.
    assert!(
        !response.text().contains("dup@example.com"),
        "{}",
        response.text()
    );
}

#[laravel::test(app = create)]
async fn weak_and_mismatched_passwords_are_refused(app: Application) {
    let weak = app
        .post("/register")
        .form([
            ("name", "Weak User"),
            ("email", "weak@example.com"),
            ("password", "short"),
            ("password_confirmation", "short"),
        ])
        .await;
    weak.assert_status(422);
    let mismatch = app
        .post("/register")
        .form([
            ("name", "Mismatch User"),
            ("email", "mismatch@example.com"),
            ("password", "correct horse battery"),
            ("password_confirmation", "correct horse batterx"),
        ])
        .await;
    mismatch.assert_status(422);
}

#[laravel::test(app = create)]
async fn login_failures_are_generic_and_throttled(app: Application) {
    register_user(&app, "throttle@example.com").await;
    // Unknown login and wrong password answer identically.
    let unknown = app
        .post("/login")
        .form([
            ("email", "nobody@example.com"),
            ("password", "correct horse battery"),
        ])
        .await;
    unknown.assert_status(422);
    let wrong = app
        .post("/login")
        .form([
            ("email", "throttle@example.com"),
            ("password", "wrong horse battery"),
        ])
        .await;
    wrong.assert_status(422);
    assert_eq!(unknown.text(), wrong.text());

    for _ in 0..4 {
        app.post("/login")
            .form([
                ("email", "throttle@example.com"),
                ("password", "wrong horse battery"),
            ])
            .await
            .assert_status(422);
    }
    // Five failures recorded: even the right password is refused.
    let throttled = app
        .post("/login")
        .form([
            ("email", "throttle@example.com"),
            ("password", "correct horse battery"),
        ])
        .await;
    throttled.assert_status(429);
}

#[laravel::test(app = create)]
async fn two_factor_enrollment_and_challenge(app: Application) {
    let r1 = register_user(&app, "twofactor@example.com").await;
    let begin = app
        .post("/two-factor/begin")
        .with_cookies_from(&r1)
        .form([("x", "y")])
        .await;
    begin.assert_ok();
    let body = begin.text().to_owned();
    let secret = body
        .split("secret=")
        .nth(1)
        .and_then(|rest| rest.split('&').next())
        .expect("secret in uri")
        .to_owned();
    let recovery = body
        .split("codes:")
        .nth(1)
        .expect("recovery codes")
        .split(',')
        .next()
        .expect("first recovery code")
        .trim()
        .to_owned();
    let totp = TotpSecret::parse(&secret).unwrap();

    // Wrong confirmation code does not enable two-factor.
    let bad = app
        .post("/two-factor/confirm")
        .with_cookies_from(&r1)
        .form([("code", "000000")])
        .await;
    if totp.code_at(now()) != "000000" {
        bad.assert_status(422);
    }
    let confirm = app
        .post("/two-factor/confirm")
        .with_cookies_from(&r1)
        .form([("code", totp.code_at(now()).as_str())])
        .await;
    confirm.assert_ok().assert_see("two-factor enabled");

    // Password login now stops at the challenge, not logged in.
    let login = app
        .post("/login")
        .form([
            ("email", "twofactor@example.com"),
            ("password", "correct horse battery"),
        ])
        .await;
    login.assert_ok().assert_see("two-factor required");
    let whoami = app.get("/whoami").with_cookies_from(&login).await;
    whoami.assert_ok().assert_see("user 0");

    // The confirming code cannot be replayed as the challenge.
    let replay = app
        .post("/login/two-factor")
        .with_cookies_from(&login)
        .form([("code", totp.code_at(now()).as_str())])
        .await;
    replay.assert_status(422);

    // A recovery code completes the login, once.
    let done = app
        .post("/login/two-factor")
        .with_cookies_from(&login)
        .with_cookies_from(&replay)
        .form([("code", recovery.as_str())])
        .await;
    done.assert_ok().assert_see("logged in");

    // Second login: the same recovery code is spent.
    let login2 = app
        .post("/login")
        .form([
            ("email", "twofactor@example.com"),
            ("password", "correct horse battery"),
        ])
        .await;
    login2.assert_ok().assert_see("two-factor required");
    let spent = app
        .post("/login/two-factor")
        .with_cookies_from(&login2)
        .form([("code", recovery.as_str())])
        .await;
    spent.assert_status(422);
}

#[laravel::test(app = create)]
async fn password_confirmation_gates_sensitive_routes(app: Application) {
    let r1 = register_user(&app, "confirm@example.com").await;
    let refused = app
        .post("/sensitive")
        .with_cookies_from(&r1)
        .form([("x", "y")])
        .await;
    refused.assert_status(403);

    let wrong = app
        .post("/confirm-password")
        .with_cookies_from(&r1)
        .form([("password", "wrong horse battery")])
        .await;
    wrong.assert_status(422);

    let confirmed = app
        .post("/confirm-password")
        .with_cookies_from(&r1)
        .form([("password", "correct horse battery")])
        .await;
    confirmed.assert_ok();
    let allowed = app
        .post("/sensitive")
        .with_cookies_from(&r1)
        .with_cookies_from(&confirmed)
        .form([("x", "y")])
        .await;
    allowed.assert_ok().assert_see("sensitive ok");
}

#[laravel::test(app = create)]
async fn password_update_requires_current_and_changes_login(app: Application) {
    let r1 = register_user(&app, "update@example.com").await;
    let wrong_current = app
        .post("/password")
        .with_cookies_from(&r1)
        .form([
            ("current_password", "wrong horse battery"),
            ("password", "new correct horse battery"),
            ("password_confirmation", "new correct horse battery"),
        ])
        .await;
    wrong_current.assert_status(422);

    let same = app
        .post("/password")
        .with_cookies_from(&r1)
        .form([
            ("current_password", "correct horse battery"),
            ("password", "correct horse battery"),
            ("password_confirmation", "correct horse battery"),
        ])
        .await;
    same.assert_status(422);

    let updated = app
        .post("/password")
        .with_cookies_from(&r1)
        .form([
            ("current_password", "correct horse battery"),
            ("password", "new correct horse battery"),
            ("password_confirmation", "new correct horse battery"),
        ])
        .await;
    updated.assert_ok().assert_see("password updated");

    let old_login = app
        .post("/login")
        .form([
            ("email", "update@example.com"),
            ("password", "correct horse battery"),
        ])
        .await;
    old_login.assert_status(422);
    let new_login = app
        .post("/login")
        .form([
            ("email", "update@example.com"),
            ("password", "new correct horse battery"),
        ])
        .await;
    new_login.assert_ok().assert_see("logged in");
}

#[laravel::test(app = create)]
async fn forgot_password_answers_identically(app: Application) {
    register_user(&app, "forgot@example.com").await;
    let known = app
        .post("/forgot-password")
        .form([("email", "forgot@example.com")])
        .await;
    known.assert_ok();
    let unknown = app
        .post("/forgot-password")
        .form([("email", "ghost@example.com")])
        .await;
    unknown.assert_ok();
    let malformed = app
        .post("/forgot-password")
        .form([("email", "not-an-email")])
        .await;
    malformed.assert_ok();
    assert_eq!(known.text(), unknown.text());
    assert_eq!(known.text(), malformed.text());
}
