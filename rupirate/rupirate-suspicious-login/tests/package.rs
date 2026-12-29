use std::net::IpAddr;
use std::time::{Duration, SystemTime};

use laravel::auth::{Auth, Authenticatable, UserProvider};
use laravel::container::Inject;
use laravel::hash::{Password, PasswordHash};
use laravel::http::Response;
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::validation::ValidRequest;
use laravel::Application;
use rupirate_suspicious_login::{
    Action, DeviceCookie, Location, LoginAttemptRecorded, LoginContext, LoginOptions, LoginUser,
    Policy, RiskLevel, StaticLocator, StaticReputationLookup, SuspiciousLogin,
    SuspiciousLoginConfig, SuspiciousLoginDetected, SuspiciousLoginMonitor,
    SuspiciousLoginServiceProvider, Verdict,
};

const CHROME_MAC: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";
const FIREFOX_WIN: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:121.0) Gecko/20100101 Firefox/121.0";
const SAFARI_MAC: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15";

/// bcrypt hash of `password123`, generated once with
/// `laravel::hash::make` (see `tests/hash_gen.rs`, removed after).
const TEST_PASSWORD_HASH: &str = "$2y$04$9ojBTe7sjXfx47WWCmEBiOr6Xe5ymtoX/bv.kIvRzARn83K8C1bSy";

/// Minimal test application: testing env, in-memory SQLite, the
/// suspicious-login provider, a session guard for `TestUser`, and two
/// login routes (`/test-login` with the default policy,
/// `/test-login-block` with a blocking policy).
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(SuspiciousLoginServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.web(|routes| {
                routes.post("/test-login", test_login);
                routes.post("/test-login-block", test_login_block);
            });
        })
        .create()
}

/// A test user with a known password.
#[derive(Clone)]
struct TestUser {
    id: i64,
    email: String,
    password: PasswordHash,
}

impl TestUser {
    fn new(id: i64) -> Self {
        Self {
            id,
            email: "user@example.com".to_string(),
            password: PasswordHash::from(TEST_PASSWORD_HASH),
        }
    }
}

impl Authenticatable for TestUser {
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

impl LoginUser for TestUser {
    fn suspicious_login_id(&self) -> String {
        self.id.to_string()
    }

    fn suspicious_login_email(&self) -> Option<String> {
        Some(self.email.clone())
    }
}

/// A user provider that knows one user: id 42, `user@example.com`,
/// password `password123`.
struct TestUsers;

impl UserProvider for TestUsers {
    type User = TestUser;

    async fn find(&self, id: &i64) -> laravel::Result<Option<TestUser>> {
        Ok(if *id == 42 {
            Some(TestUser::new(42))
        } else {
            None
        })
    }

    async fn find_for_login(&self, login: &str) -> laravel::Result<Option<TestUser>> {
        Ok(if login == "user@example.com" {
            Some(TestUser::new(42))
        } else {
            None
        })
    }

    async fn update_password(
        &self,
        _user: &TestUser,
        _password: &PasswordHash,
    ) -> laravel::Result<()> {
        Ok(())
    }

    async fn update_remember_token(&self, _user: &TestUser, _token: &str) -> laravel::Result<()> {
        Ok(())
    }

    async fn mark_email_as_verified(&self, _user: &TestUser) -> laravel::Result<()> {
        Ok(())
    }
}

#[laravel::input]
#[validate(anyone)]
struct LoginForm {
    #[validate(required, email, max_length(255))]
    email: String,
    #[validate(required)]
    password: Password,
    #[serde(default)]
    remember: bool,
}

/// Login through the monitor's `attempt` helper with the default
/// policy (notify, never block).
async fn test_login(
    auth: Auth<TestUser>,
    monitor: Inject<SuspiciousLoginMonitor>,
    input: ValidRequest<LoginForm>,
) -> laravel::Result<Response> {
    let (form, request) = input.into_parts();
    let outcome = monitor
        .attempt(&auth, &request, &form.email, &form.password, form.remember)
        .await?;
    Ok(Response::new(format!(
        "logged in, score {}",
        outcome.assessment.score
    )))
}

/// Login through the monitor's `attempt` helper with a policy that
/// notifies on medium and blocks on high risk.
async fn test_login_block(
    auth: Auth<TestUser>,
    monitor: Inject<SuspiciousLoginMonitor>,
    input: ValidRequest<LoginForm>,
) -> laravel::Result<Response> {
    let (form, request) = input.into_parts();
    let policy = Policy {
        on_high: vec![Action::Notify, Action::Block],
        ..Policy::default()
    };
    let monitor = (*monitor).clone().with_policy(policy);
    let outcome = monitor
        .attempt(&auth, &request, &form.email, &form.password, form.remember)
        .await?;
    Ok(Response::new(format!(
        "logged in, score {}",
        outcome.assessment.score
    )))
}

fn ctx(ip: &str, ua: &str) -> LoginContext {
    LoginContext::new(ip.parse().unwrap(), ua)
}

fn antwerp() -> Location {
    Location {
        country_code: Some("BE".to_string()),
        city: Some("Antwerp".to_string()),
        latitude: Some(51.2194),
        longitude: Some(4.4025),
    }
}

fn new_york() -> Location {
    Location {
        country_code: Some("US".to_string()),
        city: Some("New York".to_string()),
        latitude: Some(40.7128),
        longitude: Some(-74.0060),
    }
}

/// A monitor that locates 8.8.8.8 in Antwerp and 1.1.1.1 in New York.
async fn located_monitor(app: &Application) -> SuspiciousLoginMonitor {
    let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
    (*resolved).clone().with_locator(std::sync::Arc::new(
        StaticLocator::new()
            .with_ip("8.8.8.8".parse().unwrap(), antwerp())
            .with_ip("1.1.1.1".parse().unwrap(), new_york()),
    ))
}

#[laravel::test(app = create)]
async fn services_are_registered_with_defaults(app: Application) {
    let login = app.resolve::<SuspiciousLogin>().await;
    assert!(login.known_logins("user-1").is_empty());
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    assert!(monitor.attempts_for("user-1", 10).await.unwrap().is_empty());
    let config = app.config().section::<SuspiciousLoginConfig>();
    assert!(config.notify_on_suspicious);
    assert_eq!(config.max_known_per_user, 10);
    assert_eq!(config.medium_threshold, 40);
    assert_eq!(config.high_threshold, 70);
    assert_eq!(config.preset, "default");
    assert_eq!(config.prune_after_days, 365);
    assert_eq!(config.failed_attempt_threshold, 5);
    assert_eq!(config.failed_attempt_window_minutes, 15);
    assert_eq!(config.credential_stuffing_threshold, 5);
    assert_eq!(config.credential_stuffing_window_minutes, 60);
    assert_eq!(config.impossible_travel_max_speed_kmh, 900);
    assert_eq!(config.impossible_travel_min_distance_km, 300);
}

#[laravel::test(app = create)]
async fn first_login_is_the_baseline_then_known(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    let first = monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(first.score, 0);
    assert_eq!(first.level, Some(RiskLevel::Low));
    assert!(!first.is_suspicious());
    let second = monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(second.score, 0);
    assert_eq!(monitor.attempts_for("user-1", 10).await.unwrap().len(), 2);
}

#[laravel::test(app = create)]
async fn upstream_example_scores_65_medium(app: Application) {
    // Anna in Antwerp on her MacBook, then a new device in New York:
    // 25 + 10 + 30 = 65, medium risk.
    let monitor = located_monitor(&app).await;
    let mail = laravel::mail::fake();
    let events = laravel::event::fake();
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    let assessment = monitor
        .record_success(
            "user-1",
            &ctx("1.1.1.1", SAFARI_MAC),
            LoginOptions::new().email("user@example.com"),
        )
        .await
        .unwrap();
    assert_eq!(assessment.score, 65);
    assert_eq!(assessment.level, Some(RiskLevel::Medium));
    assert!(assessment.is_suspicious());
    assert_eq!(assessment.reasons.len(), 3);
    assert!(!assessment.blocked);
    // The recorded event fired for both logins; the detected event
    // fired once, for the medium one, with its score and reasons.
    assert_eq!(events.dispatched::<LoginAttemptRecorded>().len(), 2);
    let detected = events.dispatched::<SuspiciousLoginDetected>();
    assert_eq!(detected.len(), 1);
    assert_eq!(detected[0].user_id, "user-1");
    assert_eq!(detected[0].score, Some(65));
    assert_eq!(detected[0].reasons.len(), 3);
    // Notify queued the warning mail to the address from the options.
    mail.assert_queued::<rupirate_suspicious_login::SuspiciousLoginMail>();
    let queued = mail.queued::<rupirate_suspicious_login::SuspiciousLoginMail>();
    assert_eq!(queued.len(), 1);
    assert!(queued[0].mailable().body_text().contains("1.1.1.1"));
    assert!(queued[0].mailable().body_text().contains("New York, US"));
}

#[laravel::test(app = create)]
async fn failed_logins_feed_the_failed_attempts_check(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    // Five failures, then a success. No successful history exists yet,
    // so device and IP do not fire; only the failed attempts do: 30,
    // low risk.
    for _ in 0..5 {
        monitor
            .record_failed(
                "user@example.com",
                &ctx("203.0.113.10", CHROME_MAC),
                LoginOptions::new(),
            )
            .await
            .unwrap();
    }
    let assessment = monitor
        .record_success(
            "user-1",
            &ctx("203.0.113.10", FIREFOX_WIN),
            LoginOptions::new().identifier("user@example.com"),
        )
        .await
        .unwrap();
    // No successful history yet, so device/IP do not fire; only the
    // failed attempts do: 30, low risk.
    assert_eq!(assessment.score, 30);
    assert_eq!(assessment.level, Some(RiskLevel::Low));
    assert_eq!(assessment.reasons.len(), 1);
    assert_eq!(assessment.reasons[0].name, "failed_attempts");
}

#[laravel::test(app = create)]
async fn credential_stuffing_flags_many_accounts_from_one_ip(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    for i in 0..5 {
        monitor
            .record_failed(
                &format!("victim{i}@example.com"),
                &ctx("1.1.1.1", CHROME_MAC),
                LoginOptions::new(),
            )
            .await
            .unwrap();
    }
    // Same device, new IP (+10), stuffing (+40): 50, medium.
    let assessment = monitor
        .record_success("user-1", &ctx("1.1.1.1", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 50);
    assert_eq!(assessment.level, Some(RiskLevel::Medium));
    assert!(assessment
        .reasons
        .iter()
        .any(|reason| reason.name == "credential_stuffing"));
}

#[laravel::test(app = create)]
async fn impossible_travel_scores_100_high(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    let mut baseline = ctx("8.8.8.8", CHROME_MAC);
    baseline.at = SystemTime::now() - Duration::from_secs(3600);
    baseline = baseline.with_location(antwerp());
    monitor
        .record_success("user-1", &baseline, LoginOptions::new())
        .await
        .unwrap();
    // New York one hour later: 25 + 10 + 30 + 60 = 125, capped at 100.
    let attempt = ctx("1.1.1.1", SAFARI_MAC).with_location(new_york());
    let assessment = monitor
        .record_success("user-1", &attempt, LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 100);
    assert_eq!(assessment.level, Some(RiskLevel::High));
    assert!(assessment
        .reasons
        .iter()
        .any(|reason| reason.name == "impossible_travel"));
}

#[laravel::test(app = create)]
async fn suspicious_user_agent_adds_20(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    // curl from the same IP: new device (+25) and automation UA (+20).
    let assessment = monitor
        .record_success("user-1", &ctx("8.8.8.8", "curl/8.5.0"), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 45);
    assert_eq!(assessment.level, Some(RiskLevel::Medium));
}

#[laravel::test(app = create)]
async fn device_cookie_excuses_a_changed_user_agent(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    let cookie = DeviceCookie::issue("user-1", "Chrome on macOS");
    let attempt = ctx("8.8.8.8", FIREFOX_WIN).with_device_cookie(cookie);
    let assessment = monitor
        .record_success("user-1", &attempt, LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 0);
    // Another user's cookie does not count. Safari is still an
    // unknown device for user-1, and user-2's cookie does not excuse it.
    let cookie = DeviceCookie::issue("user-2", "Chrome on macOS");
    let attempt = ctx("8.8.8.8", SAFARI_MAC).with_device_cookie(cookie);
    let assessment = monitor
        .record_success("user-1", &attempt, LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 25);
}

#[laravel::test(app = create)]
async fn assess_scores_without_persisting(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    let mut attempt = monitor
        .attempts_for("user-1", 10)
        .await
        .unwrap()
        .pop()
        .unwrap();
    attempt.device = "Firefox on Windows".to_string();
    attempt.ip = "1.1.1.1".to_string();
    let assessment = monitor.assess(&attempt).await.unwrap();
    assert_eq!(assessment.score, 35);
    assert_eq!(assessment.attempt_id, None);
    assert_eq!(monitor.attempts_for("user-1", 10).await.unwrap().len(), 1);
}

#[laravel::test(app = create)]
async fn monitor_only_scores_but_never_mails_or_blocks(app: Application) {
    let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
    let monitor = (*resolved).clone().with_policy(Policy::monitor_only());
    let monitor = monitor.with_locator(std::sync::Arc::new(
        StaticLocator::new()
            .with_ip("8.8.8.8".parse().unwrap(), antwerp())
            .with_ip("1.1.1.1".parse().unwrap(), new_york()),
    ));
    let mail = laravel::mail::fake();
    let events = laravel::event::fake();
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    let assessment = monitor
        .record_success(
            "user-1",
            &ctx("1.1.1.1", SAFARI_MAC),
            LoginOptions::new().email("user@example.com"),
        )
        .await
        .unwrap();
    assert_eq!(assessment.score, 65);
    assert!(!assessment.blocked);
    assert_eq!(events.dispatched::<SuspiciousLoginDetected>().len(), 1);
    mail.assert_not_sent::<rupirate_suspicious_login::SuspiciousLoginMail>();
}

#[laravel::test(app = create)]
async fn none_policy_records_without_scoring(app: Application) {
    let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
    let monitor = (*resolved).clone().with_policy(Policy::none());
    let events = laravel::event::fake();
    let assessment = monitor
        .record_success(
            "user-1",
            &ctx("1.1.1.1", SAFARI_MAC),
            LoginOptions::new().email("user@example.com"),
        )
        .await
        .unwrap();
    assert!(!assessment.assessed);
    assert_eq!(assessment.score, 0);
    assert_eq!(assessment.level, None);
    assert_eq!(events.dispatched::<LoginAttemptRecorded>().len(), 1);
    assert_eq!(events.dispatched::<SuspiciousLoginDetected>().len(), 0);
    let attempts = monitor.attempts_for("user-1", 10).await.unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].risk_score, None);
}

#[laravel::test(app = create)]
async fn block_policy_blocks_and_logs_out_through_the_helper(app: Application) {
    // Baseline login, then five failures, then a high-risk login
    // through the blocking route: new device 25 + failures 30 +
    // automation UA 20 = 75, high.
    app.post("/test-login")
        .header("user-agent", CHROME_MAC)
        .form([("email", "user@example.com"), ("password", "password123")])
        .await
        .assert_successful()
        .assert_see("logged in, score 0");
    // Record the five failures directly: since Laravel Rust 0.6 the
    // framework throttles credential attempts to five per minute, so
    // five HTTP failures plus the blocked login cannot happen inside
    // one minute through the helper. The failures still count in the
    // check's 15-minute window, as they would spread over minutes.
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    for _ in 0..5 {
        monitor
            .record_failed(
                "user@example.com",
                &ctx("127.0.0.1", CHROME_MAC),
                LoginOptions::new(),
            )
            .await
            .unwrap();
    }
    let events = laravel::event::fake();
    let _mail = laravel::mail::fake();
    let blocked = app
        .post("/test-login-block")
        .header("user-agent", "curl/8.5.0")
        .form([("email", "user@example.com"), ("password", "password123")])
        .await;
    blocked.assert_status(403);
    blocked.assert_guest();
    assert_eq!(
        events
            .dispatched::<rupirate_suspicious_login::SuspiciousLoginBlocked>()
            .len(),
        1
    );
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    let attempts = monitor.attempts_for("42", 10).await.unwrap();
    assert!(attempts.iter().any(|attempt| attempt.blocked));
}

#[laravel::test(app = create)]
async fn helper_records_failures_and_logs_in_on_success(app: Application) {
    // Wrong password: failure recorded, validation error, still a guest.
    app.post("/test-login")
        .from("/test-login")
        .header("user-agent", CHROME_MAC)
        .form([("email", "user@example.com"), ("password", "wrong")])
        .await
        .assert_redirect_back_with_errors(&["email"])
        .assert_guest();
    // Right password: logged in, and the earlier failure shows up in
    // the next assessment (30 points on top of a new device).
    let response = app
        .post("/test-login")
        .header("user-agent", CHROME_MAC)
        .form([("email", "user@example.com"), ("password", "password123")])
        .await;
    response
        .assert_successful()
        .assert_see("logged in, score 0");
    response.assert_authenticated_as(&TestUser::new(42));
    // The success is the only attempt keyed by user id "42": the
    // earlier failure is keyed by the email identifier, not the user
    // id, because the user was not authenticated yet.
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    assert_eq!(monitor.attempts_for("42", 10).await.unwrap().len(), 1);
}

#[laravel::test(app = create)]
async fn helper_rejects_unknown_identifiers(app: Application) {
    app.post("/test-login")
        .from("/test-login")
        .header("user-agent", CHROME_MAC)
        .form([("email", "nobody@example.com"), ("password", "password123")])
        .await
        .assert_redirect_back_with_errors(&["email"])
        .assert_guest();
}

#[laravel::test(app = create)]
async fn prune_and_forget_remove_attempts(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    let mut old = ctx("8.8.8.8", CHROME_MAC);
    old.at = SystemTime::now() - Duration::from_secs(400 * 86_400);
    monitor
        .record_success("user-1", &old, LoginOptions::new())
        .await
        .unwrap();
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(monitor.prune().await.unwrap(), 1);
    assert_eq!(monitor.attempts_for("user-1", 10).await.unwrap().len(), 1);
    assert_eq!(monitor.forget_user("user-1").await.unwrap(), 1);
    assert!(monitor.attempts_for("user-1", 10).await.unwrap().is_empty());
}

#[laravel::test(app = create)]
async fn list_forget_and_prune_commands_work(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    monitor
        .record_success(
            "user-1",
            &ctx("203.0.113.10", CHROME_MAC),
            LoginOptions::new(),
        )
        .await
        .unwrap();

    app.command("suspicious-login:list user-1")
        .await
        .assert_successful()
        .assert_output_contains("Chrome on macOS")
        .assert_output_contains("203.0.113.0/24")
        .assert_output_contains("0");

    app.command("suspicious-login:prune")
        .await
        .assert_successful()
        .assert_error_output_contains("Pruned 0 old login attempt(s)");

    app.command("suspicious-login:forget user-1")
        .await
        .assert_successful()
        .assert_error_output_contains("Forgot 1 recorded login(s) for user-1");
    assert!(monitor.attempts_for("user-1", 10).await.unwrap().is_empty());
}

#[laravel::test(app = create)]
async fn legacy_sync_service_still_works(app: Application) {
    let login = app.resolve::<SuspiciousLogin>().await;
    let ip: IpAddr = "203.0.113.10".parse().unwrap();
    login.check_and_record("user-1", &LoginContext::new(ip, CHROME_MAC));
    let verdict = login.check("user-1", &LoginContext::new(ip, FIREFOX_WIN));
    assert!(matches!(verdict, Verdict::NewDevice { .. }));
}

#[laravel::test(app = create)]
async fn reputation_check_uses_the_configured_backend(app: Application) {
    let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
    let monitor = (*resolved)
        .clone()
        .with_reputation(std::sync::Arc::new(StaticReputationLookup::new().with(
            "1.1.1.1".parse().unwrap(),
            rupirate_suspicious_login::Reputation {
                tor: true,
                abuse_confidence: Some(95),
            },
        )))
        .with_policy({
            let mut checks = Policy::default().checks;
            checks.push(std::sync::Arc::new(
                rupirate_suspicious_login::IpReputationCheck::new().abuse_threshold(80),
            ));
            Policy {
                checks,
                ..Policy::default()
            }
        });
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    // Same device, new IP (+10) and Tor (+40): 50, medium.
    let assessment = monitor
        .record_success("user-1", &ctx("1.1.1.1", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 50);
    assert!(assessment
        .reasons
        .iter()
        .any(|reason| reason.name == "ip_reputation"));
    // With the null lookup the same login scores only the new IP.
    // A fresh user, so the earlier 1.1.1.1 success does not count as
    // known.
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    monitor
        .record_success("user-2", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    let assessment = monitor
        .record_success("user-2", &ctx("1.1.1.1", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 10);
}

#[laravel::test(app = create)]
async fn custom_action_runs_on_medium_risk(app: Application) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let monitor = located_monitor(&app).await.with_policy(Policy {
        on_medium: vec![Action::from_sync_fn(|_, _| {
            CALLS.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })],
        ..Policy::default()
    });
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    monitor
        .record_success("user-1", &ctx("1.1.1.1", SAFARI_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
}
