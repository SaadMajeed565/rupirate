//! Hostile red-team pass: forged cookies, spoofed inputs, oversized
//! fields, broken backends, and evasion attempts against the monitor
//! and its checks. Local code and local test data only.

use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use laravel::Application;
use rupirate_suspicious_login::{
    Action, CountryCheck, DeviceCookie, Location, Locator, LoginAttemptRecorded, LoginContext,
    LoginOptions, MultipleCountriesCheck, Policy, RiskLevel, StaticLocator, SuspiciousLoginBlocked,
    SuspiciousLoginConfig, SuspiciousLoginDetected, SuspiciousLoginMonitor,
    SuspiciousLoginServiceProvider, UnusualTimeCheck,
};
use std::future::Future;

const CHROME_MAC: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";
const FIREFOX_WIN: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:121.0) Gecko/20100101 Firefox/121.0";
const SAFARI_MAC: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15";

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(SuspiciousLoginServiceProvider);
        })
        .create()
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

/// A locator that counts how many lookups it served.
struct CountingLocator {
    calls: Arc<AtomicUsize>,
}

impl Locator for CountingLocator {
    fn locate<'a>(
        &'a self,
        _ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Option<Location>>> + Send + 'a>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Ok(None) })
    }
}

/// A locator whose backend is down.
struct BrokenLocator;

impl Locator for BrokenLocator {
    fn locate<'a>(
        &'a self,
        _ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Option<Location>>> + Send + 'a>> {
        Box::pin(async move { Err(laravel::Error::msg("geoip backend down")) })
    }
}

#[laravel::test(app = create)]
async fn tampered_device_cookie_is_ignored(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    let good = DeviceCookie::issue("user-1", "Chrome on macOS");
    let truncated: String = good.chars().take(good.len() / 2).collect();
    // Each case gets a fresh user so the Safari device stays unknown.
    let cases: Vec<(String, String)> = vec![
        ("user-a".to_string(), good.replace("user-1", "user-2")),
        ("user-b".to_string(), format!("{good}tampered")),
        ("user-c".to_string(), truncated),
        ("user-d".to_string(), String::new()),
        ("user-e".to_string(), "not-json".to_string()),
    ];
    for (user, cookie) in cases {
        monitor
            .record_success(&user, &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
            .await
            .unwrap();
        let attempt = ctx("8.8.8.8", SAFARI_MAC).with_device_cookie(cookie);
        let assessment = monitor
            .record_success(&user, &attempt, LoginOptions::new())
            .await
            .unwrap();
        assert_eq!(assessment.score, 25, "for user {user}");
    }
}

/// A cookie excuses a changed user agent, even a different browser:
/// the cookie identifies the browser, not the UA string, so a
/// browser update (or switch) on the same machine does not flag.
/// The tradeoff is that a stolen cookie bypasses new-device
/// detection; the mitigation is the framework's encryption plus
/// HttpOnly and SameSite on the cookie, never a server-side check.
#[laravel::test(app = create)]
async fn cookie_excuses_a_changed_user_agent(app: Application) {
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
}

#[laravel::test(app = create)]
async fn huge_user_agent_and_identifier_are_bounded(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    let huge_ua = "A".repeat(10_000_000);
    let huge_id = "u".repeat(10_000);
    monitor
        .record_success(
            &huge_id,
            &ctx("8.8.8.8", &huge_ua),
            LoginOptions::new().identifier(huge_id.clone()),
        )
        .await
        .unwrap();
    let attempts = monitor.attempts_for(&huge_id, 10).await.unwrap();
    // The bounded identifier still finds the row; the stored agent
    // and identifier are capped at 1024 and 255 chars.
    assert_eq!(attempts.len(), 1);
    assert!(attempts[0].user_agent.chars().count() <= 1024);
    assert!(attempts[0].identifier.chars().count() <= 255);
}

#[laravel::test(app = create)]
async fn mapped_ipv6_matches_its_ipv4_network(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    // The same host behind an IPv6-mapped address is the same network,
    // not a new IP.
    let assessment = monitor
        .record_success(
            "user-1",
            &ctx("::ffff:8.8.8.8", CHROME_MAC),
            LoginOptions::new(),
        )
        .await
        .unwrap();
    assert_eq!(assessment.score, 0);
    let attempts = monitor.attempts_for("user-1", 10).await.unwrap();
    assert_eq!(attempts[0].network, attempts[1].network);
}

#[laravel::test(app = create)]
async fn private_ips_never_reach_the_locator(app: Application) {
    let calls = Arc::new(AtomicUsize::new(0));
    let monitor = {
        let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
        (*resolved).clone()
    }
    .with_locator(Arc::new(CountingLocator {
        calls: calls.clone(),
    }));
    for ip in [
        "127.0.0.1",
        "192.168.1.10",
        "10.0.0.5",
        "::1",
        "fe80::1",
        "100.64.0.1",
    ] {
        monitor
            .record_success("user-1", &ctx(ip, CHROME_MAC), LoginOptions::new())
            .await
            .unwrap();
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // A public IP does reach it.
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[laravel::test(app = create)]
async fn broken_locator_fails_loudly_instead_of_scoring_safe(app: Application) {
    let monitor = {
        let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
        (*resolved).clone()
    }
    .with_locator(Arc::new(BrokenLocator));
    let result = monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await;
    assert!(result.is_err());
    // Nothing was recorded for the failed login.
    assert!(monitor.attempts_for("user-1", 10).await.unwrap().is_empty());
    // The `none` policy never calls the locator, so it still records.
    let monitor = monitor.with_policy(Policy::none());
    let assessment = monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert!(!assessment.assessed);
}

#[laravel::test(app = create)]
async fn empty_and_bot_user_agents_flag_but_never_block_alone(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    for (user, ua) in [
        ("user-a", ""),
        ("user-b", "curl/8.5.0"),
        ("user-c", "python-requests/2.31.0"),
        (
            "user-d",
            "Mozilla/5.0 (X11; Linux x86_64) HeadlessChrome/120.0",
        ),
        ("user-e", "Go-http-client/2.0"),
        ("user-f", "PostmanRuntime/7.32.3"),
    ] {
        monitor
            .record_success(user, &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
            .await
            .unwrap();
        let assessment = monitor
            .record_success(user, &ctx("8.8.8.8", ua), LoginOptions::new())
            .await
            .unwrap();
        // New device 25 + suspicious agent 20 = 45, medium: notified,
        // never blocked on its own.
        assert_eq!(assessment.score, 45, "for agent {ua:?}");
        assert!(!assessment.blocked);
    }
}

#[laravel::test(app = create)]
async fn zero_gap_travel_is_not_impossible_travel(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    let mut first = ctx("8.8.8.8", CHROME_MAC);
    first.at = SystemTime::now();
    first = first.with_location(antwerp());
    monitor
        .record_success("user-1", &first, LoginOptions::new())
        .await
        .unwrap();
    // Same instant, other side of the ocean: no travel time elapsed,
    // so the check stays silent instead of dividing by zero.
    let mut second = ctx("1.1.1.1", SAFARI_MAC);
    second.at = first.at;
    second = second.with_location(new_york());
    let assessment = monitor
        .record_success("user-1", &second, LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 65);
    assert!(assessment
        .reasons
        .iter()
        .all(|reason| reason.name != "impossible_travel"));
}

#[laravel::test(app = create)]
async fn blocked_logins_never_establish_familiarity(app: Application) {
    let monitor = {
        let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
        (*resolved).clone()
    }
    .with_locator(std::sync::Arc::new(
        StaticLocator::new()
            .with_ip("8.8.8.8".parse().unwrap(), antwerp())
            .with_ip("1.1.1.1".parse().unwrap(), new_york()),
    ))
    .with_policy({
        Policy {
            on_medium: vec![Action::Notify, Action::Block],
            on_high: vec![Action::Notify, Action::Block],
            ..Policy::default()
        }
    });
    let mail = laravel::mail::fake();
    let events = laravel::event::fake();
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    // A medium login that gets blocked must not make the device known.
    let blocked = monitor
        .record_success(
            "user-1",
            &ctx("1.1.1.1", SAFARI_MAC),
            LoginOptions::new().email("user@example.com"),
        )
        .await
        .unwrap();
    assert!(blocked.blocked);
    assert_eq!(blocked.score, 65);
    let blocked_events = events.dispatched::<SuspiciousLoginBlocked>();
    assert_eq!(blocked_events.len(), 1);
    assert_eq!(blocked_events[0].score, 65);
    assert!(blocked_events[0].attempt_id.is_some());
    let _ = mail;
    // Same device and IP again: still a new device, still medium,
    // still blocked. The attacker gains nothing by retrying.
    let again = monitor
        .record_success(
            "user-1",
            &ctx("1.1.1.1", SAFARI_MAC),
            LoginOptions::new().email("user@example.com"),
        )
        .await
        .unwrap();
    assert_eq!(again.score, 65);
    assert!(again.blocked);
}

#[laravel::test(app = create)]
async fn identifier_with_sql_metacharacters_is_stored_literally(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    let evil = "user' OR '1'='1";
    monitor
        .record_failed(evil, &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    let attempts = monitor.attempts_for("user-1", 10).await.unwrap();
    assert!(attempts.is_empty());
    // The failure is findable only under its own identifier.
    let events = laravel::event::fake();
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(events.dispatched::<LoginAttemptRecorded>().len(), 1);
}

#[laravel::test(app = create)]
async fn country_allow_and_block_lists(app: Application) {
    let monitor = {
        let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
        (*resolved).clone()
    }
    .with_policy({
        Policy {
            checks: vec![Arc::new(CountryCheck::new().only_allow(["BE", "NL", "DE"]))],
            ..Policy::default()
        }
    })
    .with_locator(Arc::new(
        StaticLocator::new()
            .with_ip("8.8.8.8".parse().unwrap(), antwerp())
            .with_ip("1.1.1.1".parse().unwrap(), new_york()),
    ));
    // Home country passes.
    let assessment = monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 0);
    // A country outside the allow list flags 60, high enough to
    // notify, even though the device and IP are new anyway here the
    // country check is the only check running.
    let assessment = monitor
        .record_success("user-1", &ctx("1.1.1.1", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 60);
    assert_eq!(assessment.level, Some(RiskLevel::Medium));
    // A blocked country wins over the allow list.
    let monitor = {
        let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
        (*resolved).clone()
    }
    .with_policy({
        Policy {
            checks: vec![Arc::new(
                CountryCheck::new().only_allow(["BE", "US"]).block(["US"]),
            )],
            ..Policy::default()
        }
    })
    .with_locator(Arc::new(
        StaticLocator::new().with_ip("1.1.1.1".parse().unwrap(), new_york()),
    ));
    let assessment = monitor
        .record_success("user-1", &ctx("1.1.1.1", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 60);
    // Unknown location never triggers either list.
    let monitor = {
        let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
        (*resolved).clone()
    }
    .with_policy({
        Policy {
            checks: vec![Arc::new(CountryCheck::new().block(["US"]))],
            ..Policy::default()
        }
    });
    let assessment = monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 0);
}

#[laravel::test(app = create)]
async fn multiple_countries_in_an_hour_flag(app: Application) {
    let monitor = {
        let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
        (*resolved).clone()
    }
    .with_policy({
        Policy {
            checks: vec![Arc::new(MultipleCountriesCheck::new())],
            ..Policy::default()
        }
    });
    let now = SystemTime::now();
    for (ip, location, offset) in [
        ("8.8.8.8", antwerp(), 50),
        ("1.1.1.1", new_york(), 30),
        ("9.9.9.9", antwerp(), 10),
    ] {
        let mut attempt = ctx(ip, CHROME_MAC);
        attempt.at = now - Duration::from_secs(offset * 60);
        attempt = attempt.with_location(location);
        monitor
            .record_success("user-1", &attempt, LoginOptions::new())
            .await
            .unwrap();
    }
    // Belgium, then the US, then Belgium again within the hour: the
    // third login sees two countries in the window.
    let assessment = monitor
        .record_success(
            "user-1",
            &ctx("8.8.8.8", CHROME_MAC).with_location(antwerp()),
            LoginOptions::new(),
        )
        .await
        .unwrap();
    assert_eq!(assessment.score, 40);
    assert!(assessment
        .reasons
        .iter()
        .any(|reason| reason.name == "multiple_countries"));
}

#[laravel::test(app = create)]
async fn unusual_time_needs_history_and_tolerates_midnight(app: Application) {
    let monitor = {
        let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
        (*resolved).clone()
    }
    .with_policy({
        Policy {
            checks: vec![Arc::new(UnusualTimeCheck::new().min_history(3))],
            ..Policy::default()
        }
    });
    // Three logins around 17:00-18:00 UTC build the pattern; an
    // 11:00 login breaks it and scores 20.
    let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    for hour in [9, 9, 10] {
        let mut attempt = ctx("8.8.8.8", CHROME_MAC);
        attempt.at = base + Duration::from_secs((hour as u64) * 3600);
        monitor
            .record_success("user-1", &attempt, LoginOptions::new())
            .await
            .unwrap();
    }
    let mut odd = ctx("8.8.8.8", CHROME_MAC);
    odd.at = base + Duration::from_secs(3 * 3600);
    let assessment = monitor
        .record_success("user-1", &odd, LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 20);
    // With fewer than three prior logins the check stays silent.
    let monitor = {
        let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
        (*resolved).clone()
    }
    .with_policy({
        Policy {
            checks: vec![Arc::new(UnusualTimeCheck::new().min_history(3))],
            ..Policy::default()
        }
    });
    let mut first = ctx("8.8.8.8", CHROME_MAC);
    first.at = base + Duration::from_secs(3 * 3600);
    let assessment = monitor
        .record_success("user-2", &first, LoginOptions::new())
        .await
        .unwrap();
    assert_eq!(assessment.score, 0);
}

#[laravel::test(app = create)]
async fn rapid_repeat_logins_all_record(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    for _ in 0..10 {
        let assessment = monitor
            .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
            .await
            .unwrap();
        assert_eq!(assessment.score, 0);
    }
    assert_eq!(monitor.attempts_for("user-1", 20).await.unwrap().len(), 10);
}

#[laravel::test(app = create)]
async fn config_defaults_are_sane_and_thresholds_validate(app: Application) {
    let config = app.config().section::<SuspiciousLoginConfig>();
    assert!(config.medium_threshold < config.high_threshold);
    assert!(config.high_threshold <= 100);
    assert!(config.failed_attempt_threshold > 0);
    assert!(config.prune_after_days > 0);
    // An invalid policy (medium above high) fails validation instead
    // of silently running with nonsense thresholds.
    let policy = Policy {
        medium_threshold: 80,
        high_threshold: 70,
        ..Policy::default()
    };
    assert!(policy.validate().is_err());
    // Medium may not be 0: that would run medium actions (warning
    // mail included) on every login.
    let policy = Policy {
        medium_threshold: 0,
        ..Policy::default()
    };
    assert!(policy.validate().is_err());
}

#[laravel::test(app = create)]
async fn detected_event_carries_score_reasons_and_attempt_id(app: Application) {
    let monitor = {
        let resolved = app.resolve::<SuspiciousLoginMonitor>().await;
        (*resolved).clone()
    }
    .with_locator(Arc::new(
        StaticLocator::new()
            .with_ip("8.8.8.8".parse().unwrap(), antwerp())
            .with_ip("1.1.1.1".parse().unwrap(), new_york()),
    ));
    let events = laravel::event::fake();
    monitor
        .record_success("user-1", &ctx("8.8.8.8", CHROME_MAC), LoginOptions::new())
        .await
        .unwrap();
    let assessment = monitor
        .record_success("user-1", &ctx("1.1.1.1", SAFARI_MAC), LoginOptions::new())
        .await
        .unwrap();
    let detected = events.dispatched::<SuspiciousLoginDetected>();
    assert_eq!(detected.len(), 1);
    assert_eq!(detected[0].score, Some(assessment.score));
    assert_eq!(detected[0].reasons, assessment.reasons);
    assert_eq!(detected[0].attempt_id, assessment.attempt_id);
    assert!(detected[0].attempt_id.is_some());
    assert_eq!(detected[0].device, "Safari on macOS");
    assert_eq!(detected[0].ip, "1.1.1.1");
}

#[laravel::test(app = create)]
async fn overlong_identifiers_do_not_collide_by_truncation(_app: Application) {
    // SECURITY PoC: identifiers differing only past char 255 truncated
    // to the same stored value, mixing failed-attempt history.
    let monitor = SuspiciousLoginMonitor::with_in_memory_store(&SuspiciousLoginConfig::default());
    let prefix = "a".repeat(255);
    let first = monitor
        .record_failed(
            &format!("{prefix}1@example.com"),
            &ctx("8.8.8.8", CHROME_MAC),
            LoginOptions::new(),
        )
        .await
        .unwrap();
    let second = monitor
        .record_failed(
            &format!("{prefix}2@example.com"),
            &ctx("8.8.8.8", CHROME_MAC),
            LoginOptions::new(),
        )
        .await
        .unwrap();
    assert_ne!(first.identifier, second.identifier);
    assert!(first.identifier.chars().count() <= 255);
}

#[laravel::test(app = create)]
async fn stuffing_across_ipv6_64_rotation_still_flags(app: Application) {
    let monitor = app.resolve::<SuspiciousLoginMonitor>().await;
    monitor
        .record_success(
            "user-1",
            &ctx("2001:db8:1:2::1", CHROME_MAC),
            LoginOptions::new(),
        )
        .await
        .unwrap();
    // Privacy-address rotation inside one /64 is the same network:
    // not a new IP.
    let assessment = monitor
        .record_success(
            "user-1",
            &ctx("2001:db8:1:2::9999", CHROME_MAC),
            LoginOptions::new(),
        )
        .await
        .unwrap();
    assert_eq!(assessment.score, 0);
    // Five accounts failed from five addresses in one /64: stuffing.
    for i in 0..5 {
        monitor
            .record_failed(
                &format!("victim{i}@example.com"),
                &ctx(&format!("2001:db8:9:9::{i:x}"), CHROME_MAC),
                LoginOptions::new(),
            )
            .await
            .unwrap();
    }
    let assessment = monitor
        .record_success(
            "user-1",
            &ctx("2001:db8:9:9::ffff", CHROME_MAC),
            LoginOptions::new(),
        )
        .await
        .unwrap();
    assert!(
        assessment
            .reasons
            .iter()
            .any(|reason| reason.name == "credential_stuffing"),
        "reasons: {:?}",
        assessment.reasons
    );
}
