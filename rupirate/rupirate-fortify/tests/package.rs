use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::auth::{
    Auth, Authenticatable, EmailVerification, MustVerifyEmail, Passwords, RememberToken,
    RequirePassword, TwoFactor, TwoFactorAuthenticatable, TwoFactorCredentials, TwoFactorUpdate,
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
    CreateUserError, Fortify, FortifyServiceProvider, LoginCodes, LoginOutcome, RegistrationInput,
};

/// The test user holds framework two-factor credentials directly.
/// A model user would declare
/// `two_factor: Option<Encrypted<TwoFactorCredentials>>` and derive
/// `Authenticatable`; this in-memory user implements the traits by
/// hand so the provider below can store credentials without a
/// database column, which is also the shape a custom provider
/// uses.
#[derive(Clone, Debug, MustVerifyEmail)]
struct User {
    id: i64,
    name: String,
    email: String,
    email_verified_at: Option<Timestamp>,
    password: Option<PasswordHash>,
    remember_token: Option<RememberToken>,
    two_factor: Option<TwoFactorCredentials>,
}

impl Authenticatable for User {
    type Id = i64;

    const TWO_FACTOR_FIELD: Option<&'static str> = Some("two_factor");

    fn two_factor(&self) -> Option<&TwoFactorCredentials> {
        self.two_factor.as_ref()
    }

    fn auth_id(&self) -> i64 {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        self.password.as_ref()
    }

    fn remember_token(&self) -> Option<&str> {
        self.remember_token.as_ref().map(|token| token.as_str())
    }
}

impl TwoFactorAuthenticatable for User {
    fn two_factor_account(&self) -> &str {
        &self.email
    }
}

impl From<&User> for Address {
    fn from(user: &User) -> Self {
        Address::new(&user.email)
    }
}

struct Record {
    user: User,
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

    async fn update_two_factor(
        &self,
        user: &User,
        update: TwoFactorUpdate<'_>,
    ) -> laravel::Result<Option<User>> {
        // Compare-and-swap on the password hash and the current
        // credentials, as the framework requires, so two requests
        // cannot spend the same code.
        let mut store = STORE.lock().unwrap();
        let Some(record) = store.iter_mut().find(|r| r.user.id == user.id) else {
            return Ok(None);
        };
        if record.user.password != user.password || record.user.two_factor != user.two_factor {
            return Ok(None);
        }
        match update {
            TwoFactorUpdate::Store(credentials) => {
                record.user.two_factor = Some(credentials.clone());
            }
            TwoFactorUpdate::Disable(token) => {
                record.user.two_factor = None;
                record.user.remember_token = Some(token.clone());
            }
        }
        Ok(Some(record.user.clone()))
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
    code: Password,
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

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct LoginCodeForm {
    #[validate(required)]
    email: String,
    #[validate(required)]
    code: String,
}

/// Codes the delivery closure was handed, as (email, code). The
/// delivery closure is the only place a plaintext code exists, so
/// the tests read it from here the way a mailbox would.
static DELIVERED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn delivered_codes(email: &str) -> Vec<String> {
    DELIVERED
        .lock()
        .unwrap()
        .iter()
        .filter(|(to, _)| to == email)
        .map(|(_, code)| code.clone())
        .collect()
}

fn wrong_code(actual: &str) -> &'static str {
    if actual == "000000" {
        "111111"
    } else {
        "000000"
    }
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
                two_factor: None,
            };
            store.push(Record { user: user.clone() });
            Ok(user)
        })
        .await?;
    auth.login(&user).with_two_factor().await?;
    Ok(Response::new(format!("registered {}", user.id)))
}

async fn login(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    input: ValidRequest<LoginForm>,
) -> laravel::Result<Response> {
    let ip = input.request().ip().to_string();
    let outcome = fortify
        .authentication()
        .attempt(&auth, &input.email, &input.password, &ip, false)
        .await?;
    Ok(Response::new(match outcome {
        LoginOutcome::Authenticated(user) => format!("logged in {}", user.id),
        LoginOutcome::TwoFactorRequired => "two-factor required".to_owned(),
    }))
}

#[laravel::auth::page(two_factor_challenge)]
async fn show_challenge(_two_factor: TwoFactor<User>) -> laravel::Result<Response> {
    Ok(Response::new("two-factor challenge"))
}

async fn challenge(
    fortify: Inject<Fortify>,
    two_factor: TwoFactor<User>,
    input: ValidRequest<CodeForm>,
) -> laravel::Result<Response> {
    let user = fortify
        .two_factor()
        .challenge(&two_factor, &input.code)
        .await?;
    Ok(Response::new(format!("logged in {}", user.id)))
}

async fn whoami(auth: Auth<User>) -> laravel::Result<Response> {
    let me = auth.user().await?.map(|u| u.id).unwrap_or(0);
    Ok(Response::new(format!("user {me}")))
}

async fn logout(fortify: Inject<Fortify>, auth: Auth<User>) -> laravel::Result<Response> {
    fortify.authentication().logout(&auth).await?;
    Ok(Response::new("logged out"))
}

async fn two_factor_begin(
    fortify: Inject<Fortify>,
    two_factor: TwoFactor<User>,
) -> laravel::Result<Response> {
    fortify.two_factor().enable(&two_factor).await?;
    let pending = fortify
        .two_factor()
        .pending(&two_factor)?
        .ok_or_else(|| laravel::abort(409))?;
    Ok(Response::new(format!(
        "{} key:{}",
        pending.otpauth_url(),
        pending.secret()
    )))
}

async fn two_factor_confirm(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    two_factor: TwoFactor<User>,
    input: ValidRequest<CodeForm>,
) -> laravel::Result<Response> {
    let user = auth.user().await?.ok_or_else(|| laravel::abort(403))?;
    fortify
        .two_factor()
        .confirm(&two_factor, &user, &input.code)
        .await?;
    Ok(Response::new("two-factor enabled"))
}

#[laravel::auth::page(confirm_password)]
async fn show_confirm_password(_session: Session) -> laravel::Result<Response> {
    Ok(Response::new("confirm password"))
}

async fn confirm_password(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    input: ValidRequest<PasswordForm>,
) -> laravel::Result<Response> {
    fortify
        .password_confirmation()
        .confirm(&auth, &input.password)
        .await?;
    Ok(Response::new("confirmed"))
}

async fn sensitive(_session: Session) -> laravel::Result<Response> {
    Ok(Response::new("sensitive ok"))
}

/// Test-only: burn a login's distributed account budget the way a
/// rotating-address stuffing run would, so the next login is
/// refused by fortify's budget before the framework pair throttle.
async fn plant_distributed_failures(
    fortify: Inject<Fortify>,
    input: ValidRequest<EmailForm>,
) -> laravel::Result<Response> {
    let ip = input.request().ip().to_string();
    let attempts = fortify.login_attempts();
    for _ in 0..20 {
        attempts.record_failure(&input.email, &ip).await?;
    }
    Ok(Response::new("planted"))
}

#[derive(serde::Deserialize, Validate)]
#[validate(authenticated)]
struct ProfileForm {
    #[validate(required)]
    name: String,
    #[validate(required)]
    email: String,
}

async fn update_profile(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    input: ValidRequest<ProfileForm>,
) -> laravel::Result<Response> {
    let user = auth.user().await?.ok_or_else(|| laravel::abort(403))?;
    let prepared = fortify
        .profile()
        .update(&user.email, &input.name, &input.email, |prepared| {
            let id = user.id;
            async move {
                let mut store = STORE.lock().unwrap();
                if let Some(record) = store.iter_mut().find(|r| r.user.id == id) {
                    record.user.name = prepared.name.clone();
                    if prepared.email_changed {
                        record.user.email = prepared.email.clone();
                        record.user.email_verified_at = None;
                    }
                }
                Ok(())
            }
        })
        .await?;
    Ok(Response::new(format!(
        "profile {} email_changed:{}",
        prepared.email, prepared.email_changed
    )))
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

async fn login_code_request(
    fortify: Inject<Fortify>,
    input: ValidRequest<EmailForm>,
) -> laravel::Result<Response> {
    let message = fortify
        .login_codes()
        .request(
            &input.email,
            &input.request().ip().to_string(),
            |login| async move { Ok(find_by_email(&login)) },
            |user, code| async move {
                if user.email.starts_with("fail@") {
                    return Err(laravel::Error::msg("delivery failed".to_owned()));
                }
                DELIVERED
                    .lock()
                    .unwrap()
                    .push((user.email.clone(), code.expose().to_owned()));
                Ok(())
            },
        )
        .await?;
    Ok(Response::new(message))
}

async fn login_code_verify(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    input: ValidRequest<LoginCodeForm>,
) -> laravel::Result<Response> {
    let outcome = fortify
        .login_codes()
        .verify(
            &auth,
            &input.email,
            &input.code,
            &input.request().ip().to_string(),
            false,
            |login| async move { Ok(find_by_email(&login)) },
        )
        .await?;
    Ok(Response::new(match outcome {
        LoginOutcome::Authenticated(user) => format!("logged in {}", user.id),
        LoginOutcome::TwoFactorRequired => "two-factor required".to_owned(),
    }))
}

/// Test-only: what the cache holds for a login's issued code.
async fn login_code_stored(input: ValidRequest<EmailForm>) -> laravel::Result<Response> {
    let stored = laravel::cache::get::<serde_json::Value>(&LoginCodes::key(&input.email)).await?;
    Ok(Response::new(match stored {
        Some(value) => value.to_string(),
        None => "none".to_owned(),
    }))
}

/// Test-only: backdate an issued code past its expiry.
async fn login_code_expire(input: ValidRequest<EmailForm>) -> laravel::Result<Response> {
    let key = LoginCodes::key(&input.email);
    if let Some(mut value) = laravel::cache::get::<serde_json::Value>(&key).await? {
        value["expires_at"] = serde_json::json!(1);
        laravel::cache::put(&key, &value, std::time::Duration::from_secs(60)).await?;
    }
    Ok(Response::new("expired"))
}

fn create() -> Application {
    build(&[])
}

fn create_login_code() -> Application {
    // A small code attempt budget, with the password login
    // throttle raised out of the way so the code limit is what
    // refuses.
    build(&[
        ("FORTIFY_LOGIN_MAX_ATTEMPTS", "100"),
        ("FORTIFY_LOGIN_CODE_MAX_ATTEMPTS", "3"),
    ])
}

fn create_login_code_disabled() -> Application {
    build(&[("FORTIFY_LOGIN_CODE_ENABLED", "false")])
}

fn create_two_factor_disabled() -> Application {
    build(&[("FORTIFY_TWO_FACTOR_ENABLED", "false")])
}

fn build(extra_env: &[(&str, &str)]) -> Application {
    let mut builder = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SESSION_DRIVER", "memory")
        .with_env("BCRYPT_ROUNDS", "4");
    for (key, value) in extra_env {
        builder = builder.with_env(*key, *value);
    }
    builder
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
                routes.get("/two-factor-challenge", show_challenge);
                routes.post("/login/two-factor", challenge);
                routes.post("/logout", logout);
                routes.get("/whoami", whoami);
                routes.post("/two-factor/begin", two_factor_begin);
                routes.post("/two-factor/confirm", two_factor_confirm);
                routes.get("/confirm-password", show_confirm_password);
                routes.post("/confirm-password", confirm_password);
                routes.post("/plant-distributed-failures", plant_distributed_failures);
                routes
                    .post("/sensitive", sensitive)
                    .middleware(RequirePassword::default());
                routes
                    .post("/profile", update_profile)
                    .middleware(RequirePassword::default());
                routes.post("/password", update_password);
                routes.post("/forgot-password", forgot);
                routes.post("/login-code/request", login_code_request);
                routes.post("/login-code/verify", login_code_verify);
                routes.post("/login-code/stored", login_code_stored);
                routes.post("/login-code/expire", login_code_expire);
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
        .header("accept", "application/json")
        .form([
            ("email", "throttle@example.com"),
            ("password", "correct horse battery"),
        ])
        .await;
    throttled.assert_status(429);
}

#[laravel::test(app = create)]
async fn two_factor_enrollment_and_challenge(app: Application) {
    // Delegation: enrollment, the challenge, replay refusal, and
    // recovery codes are the framework's; fortify's gate only
    // checks the toggle and dispatches audit events.
    let r1 = register_user(&app, "twofactor@example.com").await;
    let begin = app
        .post("/two-factor/begin")
        .with_cookies_from(&r1)
        .form([("x", "y")])
        .await;
    begin.assert_ok();
    assert!(begin.text().contains("otpauth://totp/"), "{}", begin.text());
    let confirming_code = begin.two_factor_code();

    // Wrong confirmation code does not enable two-factor.
    let bad = app
        .post("/two-factor/confirm")
        .header("accept", "application/json")
        .with_cookies_from(&r1)
        .with_cookies_from(&begin)
        .form([("code", wrong_code(&confirming_code))])
        .await;
    bad.assert_status(422);
    assert!(find_by_email("twofactor@example.com")
        .unwrap()
        .two_factor
        .is_none());

    let confirm = app
        .post("/two-factor/confirm")
        .with_cookies_from(&r1)
        .with_cookies_from(&begin)
        .form([("code", confirming_code.as_str())])
        .await;
    confirm.assert_ok().assert_see("two-factor enabled");
    let recovery = find_by_email("twofactor@example.com")
        .unwrap()
        .two_factor
        .unwrap()
        .recovery_codes()[0]
        .clone();
    assert_eq!(
        find_by_email("twofactor@example.com")
            .unwrap()
            .two_factor
            .unwrap()
            .recovery_codes()
            .len(),
        8
    );

    // Password login now stops at the framework challenge, not
    // logged in.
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
        .header("accept", "application/json")
        .with_cookies_from(&login)
        .form([("code", confirming_code.as_str())])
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
        .header("accept", "application/json")
        .with_cookies_from(&login2)
        .form([("code", recovery.as_str())])
        .await;
    spent.assert_status(422);
}

#[laravel::test(app = create)]
async fn password_confirmation_gates_sensitive_routes(app: Application) {
    // Delegation: the route is guarded by the framework
    // RequirePassword middleware and the confirmation is recorded
    // by Auth::confirm_password through fortify's throttled gate.
    let r1 = register_user(&app, "confirm@example.com").await;
    let refused = app
        .post("/sensitive")
        .with_cookies_from(&r1)
        .form([("x", "y")])
        .await;
    refused.assert_redirect();
    app.post("/sensitive")
        .with_cookies_from(&r1)
        .header("accept", "application/json")
        .form([("x", "y")])
        .await
        .assert_status(423);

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
async fn profile_email_change_sits_behind_require_password(app: Application) {
    // Kept flow, rewired: the email-change route is guarded by the
    // framework middleware; fortify validates and reports the
    // change, the application clears verification.
    let r1 = register_user(&app, "profile@example.com").await;
    app.post("/profile")
        .with_cookies_from(&r1)
        .header("accept", "application/json")
        .form([
            ("name", "Ada Lovelace"),
            ("email", "profile-new@example.com"),
        ])
        .await
        .assert_status(423);
    assert!(find_by_email("profile@example.com").is_some());

    let confirmed = app
        .post("/confirm-password")
        .with_cookies_from(&r1)
        .form([("password", "correct horse battery")])
        .await;
    confirmed.assert_ok();
    let updated = app
        .post("/profile")
        .with_cookies_from(&r1)
        .with_cookies_from(&confirmed)
        .form([
            ("name", "Ada Lovelace"),
            ("email", "profile-new@example.com"),
        ])
        .await;
    updated
        .assert_ok()
        .assert_see("profile profile-new@example.com email_changed:true");
    assert!(find_by_email("profile-new@example.com").is_some());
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

#[laravel::test(app = create)]
async fn login_code_full_flow_and_reuse_refused(app: Application) {
    register_user(&app, "code@example.com").await;
    let requested = app
        .post("/login-code/request")
        .form([("email", "CODE@example.com")])
        .await;
    requested.assert_ok().assert_see("sent it a login code");
    let codes = delivered_codes("code@example.com");
    assert_eq!(codes.len(), 1);
    let code = &codes[0];
    assert_eq!(code.len(), 6);

    // Hashed at rest: the cache holds a bcrypt hash bound to the
    // login, an attempt budget, and an expiry, never the code.
    let stored = app
        .post("/login-code/stored")
        .form([("email", "code@example.com")])
        .await;
    stored.assert_ok();
    let entry: serde_json::Value = serde_json::from_str(&stored.text()).unwrap();
    let code_hash = entry["code_hash"].as_str().unwrap();
    assert!(code_hash.starts_with("$2"), "{code_hash}");
    assert_ne!(code_hash, code.as_str());
    assert_eq!(entry["attempts_left"], 5);
    assert!(entry["expires_at"].as_u64().unwrap() > now());

    let wrong = app
        .post("/login-code/verify")
        .form([("email", "code@example.com"), ("code", wrong_code(code))])
        .await;
    wrong.assert_status(422);

    // Grouped as users type it, the code logs in and the session
    // is the framework guard's.
    let grouped = format!("{} {}", &code[..3], &code[3..]);
    let verified = app
        .post("/login-code/verify")
        .form([("email", "code@example.com"), ("code", grouped.as_str())])
        .await;
    verified.assert_ok().assert_see("logged in");
    let whoami = app.get("/whoami").with_cookies_from(&verified).await;
    whoami.assert_ok();
    assert!(!whoami.text().contains("user 0"), "{}", whoami.text());

    // Single use: the same code never works again.
    let logout = app
        .post("/logout")
        .with_cookies_from(&verified)
        .form([("x", "y")])
        .await;
    logout.assert_ok();
    let reused = app
        .post("/login-code/verify")
        .form([("email", "code@example.com"), ("code", code.as_str())])
        .await;
    reused.assert_status(422);
}

#[laravel::test(app = create)]
async fn login_code_request_is_enumeration_safe_and_cools_down(app: Application) {
    register_user(&app, "quiet@example.com").await;
    let known = app
        .post("/login-code/request")
        .form([("email", "quiet@example.com")])
        .await;
    known.assert_ok();
    // Inside the resend cooldown a second request sends nothing
    // and answers the same.
    let again = app
        .post("/login-code/request")
        .form([("email", "quiet@example.com")])
        .await;
    again.assert_ok();
    assert_eq!(known.text(), again.text());
    assert_eq!(delivered_codes("quiet@example.com").len(), 1);

    let unknown = app
        .post("/login-code/request")
        .form([("email", "ghost-code@example.com")])
        .await;
    unknown.assert_ok();
    assert_eq!(known.text(), unknown.text());
    assert!(delivered_codes("ghost-code@example.com").is_empty());

    // Unknown login and wrong code refuse identically.
    let code = delivered_codes("quiet@example.com")[0].clone();
    let unknown_verify = app
        .post("/login-code/verify")
        .form([("email", "ghost-code@example.com"), ("code", "123456")])
        .await;
    unknown_verify.assert_status(422);
    let wrong_verify = app
        .post("/login-code/verify")
        .form([("email", "quiet@example.com"), ("code", wrong_code(&code))])
        .await;
    wrong_verify.assert_status(422);
    assert_eq!(unknown_verify.text(), wrong_verify.text());

    // The code issued before the cooldown request is still the
    // valid one.
    let verified = app
        .post("/login-code/verify")
        .form([("email", "quiet@example.com"), ("code", code.as_str())])
        .await;
    verified.assert_ok().assert_see("logged in");
}

#[laravel::test(app = create_login_code)]
async fn login_code_attempt_limit_destroys_the_code(app: Application) {
    register_user(&app, "attempts@example.com").await;
    app.post("/login-code/request")
        .form([("email", "attempts@example.com")])
        .await
        .assert_ok();
    let code = delivered_codes("attempts@example.com")[0].clone();
    for _ in 0..3 {
        app.post("/login-code/verify")
            .form([
                ("email", "attempts@example.com"),
                ("code", wrong_code(&code)),
            ])
            .await
            .assert_status(422);
    }
    // The budget is spent: even the right code is refused.
    app.post("/login-code/verify")
        .form([("email", "attempts@example.com"), ("code", code.as_str())])
        .await
        .assert_status(422);

    // A destroyed code does not hold the resend cooldown: a fresh
    // request delivers a fresh code that works.
    app.post("/login-code/request")
        .form([("email", "attempts@example.com")])
        .await
        .assert_ok();
    let codes = delivered_codes("attempts@example.com");
    assert_eq!(codes.len(), 2);
    app.post("/login-code/verify")
        .form([
            ("email", "attempts@example.com"),
            ("code", codes[1].as_str()),
        ])
        .await
        .assert_ok()
        .assert_see("logged in");
}

#[laravel::test(app = create)]
async fn login_code_expired_is_refused(app: Application) {
    register_user(&app, "expiry@example.com").await;
    app.post("/login-code/request")
        .form([("email", "expiry@example.com")])
        .await
        .assert_ok();
    let code = delivered_codes("expiry@example.com")[0].clone();
    app.post("/login-code/expire")
        .form([("email", "expiry@example.com")])
        .await
        .assert_ok();
    app.post("/login-code/verify")
        .form([("email", "expiry@example.com"), ("code", code.as_str())])
        .await
        .assert_status(422);
    // The dead entry is cleaned up, so a fresh code can be asked
    // for right away.
    let stored = app
        .post("/login-code/stored")
        .form([("email", "expiry@example.com")])
        .await;
    stored.assert_ok().assert_see("none");
    app.post("/login-code/request")
        .form([("email", "expiry@example.com")])
        .await
        .assert_ok();
    let codes = delivered_codes("expiry@example.com");
    assert_eq!(codes.len(), 2);
    app.post("/login-code/verify")
        .form([("email", "expiry@example.com"), ("code", codes[1].as_str())])
        .await
        .assert_ok()
        .assert_see("logged in");
}

#[laravel::test(app = create)]
async fn login_code_failures_count_toward_distributed_budgets(app: Application) {
    // Failed code verifications count against fortify's
    // distributed budgets. They no longer share the framework's
    // pair-throttle bucket (that counts password attempts only),
    // so five wrong codes destroy the code without locking the
    // password form from this address; the per-code attempt
    // limit, per-account verification budget, and request budget
    // bound code guessing instead.
    register_user(&app, "codethrottle@example.com").await;
    app.post("/login-code/request")
        .form([("email", "codethrottle@example.com")])
        .await
        .assert_ok();
    let code = delivered_codes("codethrottle@example.com")[0].clone();
    for _ in 0..5 {
        app.post("/login-code/verify")
            .form([
                ("email", "codethrottle@example.com"),
                ("code", wrong_code(&code)),
            ])
            .await
            .assert_status(422);
    }
    // The code is destroyed, and the password login still works:
    // the framework pair throttle was never fed by code failures.
    app.post("/login-code/verify")
        .form([
            ("email", "codethrottle@example.com"),
            ("code", code.as_str()),
        ])
        .await
        .assert_status(422);
    app.post("/login")
        .form([
            ("email", "codethrottle@example.com"),
            ("password", "correct horse battery"),
        ])
        .await
        .assert_ok()
        .assert_see("logged in");
}

#[laravel::test(app = create)]
async fn distributed_account_budget_refuses_before_the_pair_throttle(app: Application) {
    // The kept distributed budget: failures recorded across
    // addresses (planted here as a rotating-address run would
    // record them) refuse even the correct password, before the
    // framework pair throttle is consulted.
    register_user(&app, "distributed@example.com").await;
    app.post("/plant-distributed-failures")
        .form([("email", "distributed@example.com")])
        .await
        .assert_ok();
    app.post("/login")
        .form([
            ("email", "distributed@example.com"),
            ("password", "correct horse battery"),
        ])
        .await
        .assert_status(429);
}

#[laravel::test(app = create)]
async fn login_code_does_not_bypass_two_factor(app: Application) {
    let (_r1, recovery) = enroll_two_factor(&app, "code2fa@example.com").await;

    app.post("/login-code/request")
        .form([("email", "code2fa@example.com")])
        .await
        .assert_ok();
    let code = delivered_codes("code2fa@example.com")[0].clone();
    let verified = app
        .post("/login-code/verify")
        .form([("email", "code2fa@example.com"), ("code", code.as_str())])
        .await;
    verified.assert_ok().assert_see("two-factor required");
    let whoami = app.get("/whoami").with_cookies_from(&verified).await;
    whoami.assert_ok().assert_see("user 0");

    let done = app
        .post("/login/two-factor")
        .with_cookies_from(&verified)
        .form([("code", recovery.as_str())])
        .await;
    done.assert_ok().assert_see("logged in");
}

#[laravel::test(app = create)]
async fn login_code_delivery_failure_deletes_the_code(app: Application) {
    register_user(&app, "fail@example.com").await;
    app.post("/login-code/request")
        .form([("email", "fail@example.com")])
        .await
        .assert_status(500);
    assert!(delivered_codes("fail@example.com").is_empty());
    let stored = app
        .post("/login-code/stored")
        .form([("email", "fail@example.com")])
        .await;
    stored.assert_ok().assert_see("none");
    // No cooldown for a code that never arrived: the retry reaches
    // delivery again instead of answering the generic message.
    app.post("/login-code/request")
        .form([("email", "fail@example.com")])
        .await
        .assert_status(500);
}

#[laravel::test(app = create_login_code_disabled)]
async fn login_code_disabled_refuses_request_and_verify(app: Application) {
    register_user(&app, "disabled@example.com").await;
    app.post("/login-code/request")
        .form([("email", "disabled@example.com")])
        .await
        .assert_status(403);
    assert!(delivered_codes("disabled@example.com").is_empty());
    app.post("/login-code/verify")
        .form([("email", "disabled@example.com"), ("code", "123456")])
        .await
        .assert_status(403);
}

#[laravel::test(app = create)]
async fn login_code_works_for_long_logins(app: Application) {
    // A login long enough that binding it raw into the bcrypt
    // input would exceed bcrypt's 72-byte ceiling.
    let email = format!("{}@example.com", "a".repeat(64));
    register_user(&app, &email).await;
    app.post("/login-code/request")
        .form([("email", email.as_str())])
        .await
        .assert_ok()
        .assert_see("sent it a login code");
    let codes = delivered_codes(&email);
    assert_eq!(codes.len(), 1);
    app.post("/login-code/verify")
        .form([("email", email.as_str()), ("code", codes[0].as_str())])
        .await
        .assert_ok()
        .assert_see("logged in");
}

/// Enroll `email` in framework two-factor through fortify's gate
/// and return (register response, first recovery code).
async fn enroll_two_factor(
    app: &Application,
    email: &str,
) -> (laravel::testing::TestResponse, String) {
    let r1 = register_user(app, email).await;
    let begin = app
        .post("/two-factor/begin")
        .with_cookies_from(&r1)
        .form([("x", "y")])
        .await;
    begin.assert_ok();
    let code = begin.two_factor_code();
    app.post("/two-factor/confirm")
        .with_cookies_from(&r1)
        .with_cookies_from(&begin)
        .form([("code", code.as_str())])
        .await
        .assert_ok();
    let recovery = find_by_email(email)
        .unwrap()
        .two_factor
        .unwrap()
        .recovery_codes()[0]
        .clone();
    (r1, recovery)
}

fn wrong_totp(email: &str) -> &'static str {
    let current = find_by_email(email)
        .unwrap()
        .two_factor
        .unwrap()
        .current_code();
    ["000000", "111111", "222222", "333333"]
        .into_iter()
        .find(|code| *code != current)
        .unwrap()
}

/// Delegation: the framework's per-account code budget (five
/// attempts per minute) must not reset when the attacker simply
/// logs in with the password again. Five wrong codes burn the
/// budget for the window, across sessions, not five per pending
/// login forever. Fortify's own budget code is gone; this proves
/// the framework one is what the gate reaches.
#[laravel::test(app = create)]
async fn two_factor_attempt_budget_survives_new_password_logins(app: Application) {
    let (_r1, _recovery) = enroll_two_factor(&app, "audit2fa@example.com").await;
    let wrong = wrong_totp("audit2fa@example.com");

    // First pending login: five wrong codes, each refused.
    let login = app
        .post("/login")
        .form([
            ("email", "audit2fa@example.com"),
            ("password", "correct horse battery"),
        ])
        .await;
    login.assert_ok().assert_see("two-factor required");
    let mut cookies = login;
    for _ in 0..5 {
        let attempt = app
            .post("/login/two-factor")
            .header("accept", "application/json")
            .with_cookies_from(&cookies)
            .form([("code", wrong)])
            .await;
        attempt.assert_status(422);
        cookies = attempt;
    }

    // A fresh password login must not mint five more guesses:
    // the next challenge answer is throttled.
    let login2 = app
        .post("/login")
        .form([
            ("email", "audit2fa@example.com"),
            ("password", "correct horse battery"),
        ])
        .await;
    login2.assert_ok().assert_see("two-factor required");
    let throttled = app
        .post("/login/two-factor")
        .header("accept", "application/json")
        .with_cookies_from(&login2)
        .form([("code", wrong)])
        .await;
    throttled.assert_status(429);
}

/// Security audit 2026-12-23: password confirmation and the
/// current-password check share one per-account failure budget,
/// so a hijacked session cannot brute-force the password online
/// by alternating endpoints.
#[laravel::test(app = create)]
async fn password_checks_are_throttled_per_account(app: Application) {
    let r1 = register_user(&app, "auditconfirm@example.com").await;
    for _ in 0..5 {
        app.post("/confirm-password")
            .with_cookies_from(&r1)
            .form([("password", "wrong horse battery")])
            .await
            .assert_status(422);
    }
    app.post("/confirm-password")
        .with_cookies_from(&r1)
        .form([("password", "wrong horse battery")])
        .await
        .assert_status(429);

    // Alternating endpoints does not double the budget.
    let r2 = register_user(&app, "auditconfirm2@example.com").await;
    for _ in 0..3 {
        app.post("/confirm-password")
            .with_cookies_from(&r2)
            .form([("password", "wrong horse battery")])
            .await
            .assert_status(422);
    }
    for _ in 0..2 {
        app.post("/password")
            .with_cookies_from(&r2)
            .form([
                ("current_password", "wrong horse battery"),
                ("password", "new correct horse battery"),
                ("password_confirmation", "new correct horse battery"),
            ])
            .await
            .assert_status(422);
    }
    app.post("/confirm-password")
        .with_cookies_from(&r2)
        .form([("password", "correct horse battery")])
        .await
        .assert_status(429);
}

/// Fail closed: with two-factor turned off in configuration, an
/// enrolled account cannot log in and cannot complete the pending
/// framework challenge through fortify's gate, and new enrollment
/// is refused. The second factor is never silently dropped.
#[laravel::test(app = create)]
async fn two_factor_toggle_off_refuses_enrolled_login_and_challenge(app: Application) {
    let (_r1, recovery) = enroll_two_factor(&app, "toggleoff@example.com").await;

    let disabled = create_two_factor_disabled();
    let login = disabled
        .post("/login")
        .form([
            ("email", "toggleoff@example.com"),
            ("password", "correct horse battery"),
        ])
        .await;
    login.assert_status(403);
    let whoami = disabled.get("/whoami").with_cookies_from(&login).await;
    whoami.assert_ok().assert_see("user 0");

    // Even holding the pending framework challenge session and a
    // valid recovery code, the gate refuses completion.
    let challenge = disabled
        .post("/login/two-factor")
        .with_cookies_from(&login)
        .form([("code", recovery.as_str())])
        .await;
    challenge.assert_status(403);
    let whoami = disabled
        .get("/whoami")
        .with_cookies_from(&login)
        .with_cookies_from(&challenge)
        .await;
    whoami.assert_ok().assert_see("user 0");
    // The recovery code was not spent by the refused challenge.
    assert_eq!(
        find_by_email("toggleoff@example.com")
            .unwrap()
            .two_factor
            .unwrap()
            .recovery_codes()
            .len(),
        8
    );

    // New enrollment is refused while the toggle is off.
    let r2 = register_user(&disabled, "toggleoff-new@example.com").await;
    disabled
        .post("/two-factor/begin")
        .with_cookies_from(&r2)
        .form([("x", "y")])
        .await
        .assert_status(403);
}
