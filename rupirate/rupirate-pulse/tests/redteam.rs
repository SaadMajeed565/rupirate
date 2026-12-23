//! Hostile pass: PII capture, XSS, unbounded storage, fail-open.

#[cfg(feature = "queues")]
use laravel::testing::MakesHttpRequests;
#[cfg(any(all(feature = "requests", feature = "queries"), feature = "queues"))]
use laravel::Application;
#[cfg(any(feature = "requests", feature = "queues"))]
use rupirate_pulse::Pulse;
#[cfg(feature = "requests")]
use rupirate_pulse::PulseConfig;
#[cfg(any(all(feature = "requests", feature = "queries"), feature = "queues"))]
use rupirate_pulse::PulseServiceProvider;

#[cfg(any(all(feature = "requests", feature = "queries"), feature = "queues"))]
const TOKEN: &str = "test-pulse-token-123456";

#[cfg(any(all(feature = "requests", feature = "queries"), feature = "queues"))]
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SESSION_DRIVER", "memory")
        .with_env("PULSE_DASHBOARD_ENABLED", "true")
        .with_env("PULSE_ACCESS_TOKEN", TOKEN)
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PulseServiceProvider);
        })
        .create()
}

#[cfg(all(feature = "requests", feature = "queries"))]
#[laravel::test(app = create)]
async fn recorded_values_carry_no_pii_or_secrets(app: Application) {
    let pulse = app.resolve::<Pulse>().await;
    pulse.usage().record("GET", "/users/ada@example.com", 5);
    pulse.slow_queries().record_sql(
        "SELECT * FROM users WHERE email = 'ada@example.com' AND token = 'hunter2'",
        5_000,
    );
    pulse.exceptions().record(
        "PaymentFailed",
        Some("card declined for ada@example.com password=hunter2"),
    );
    let summary = pulse.summary(3600).await.unwrap();
    let rendered = serde_json::to_string(&summary).unwrap();
    assert!(!rendered.contains("ada@example.com"), "{rendered}");
    assert!(!rendered.contains("hunter2"), "{rendered}");
    // The exception message is not stored by default at all.
    assert!(!rendered.contains("card declined"), "{rendered}");
    assert!(rendered.contains("PaymentFailed"), "{rendered}");
}

#[cfg(feature = "queues")]
#[laravel::test(app = create)]
async fn dashboard_escapes_recorded_keys(app: Application) {
    let pulse = app.resolve::<Pulse>().await;
    pulse
        .slow_jobs()
        .record_attempt("<script>alert(1)</script>", 5_000);
    pulse.flush().await.unwrap();
    let page = app.get("/pulse").header("x-pulse-token", TOKEN).await;
    page.assert_ok();
    let body = page.text();
    assert!(!body.contains("<script>alert(1)</script>"), "{body}");
    assert!(body.contains("&lt;script&gt;"), "{body}");
}

#[cfg(feature = "requests")]
#[test]
fn buffer_drops_instead_of_growing_or_blocking() {
    let pulse = Pulse::new(PulseConfig {
        buffer_capacity: 16,
        ..PulseConfig::default()
    });
    for i in 0..10_000 {
        pulse.usage().record("GET", &format!("/page-{i}"), 1);
    }
    assert_eq!(pulse.buffered(), 16);
    assert_eq!(pulse.dropped(), 10_000 - 16);
}

#[cfg(feature = "requests")]
#[test]
fn hostile_paths_normalize_away() {
    let pulse = Pulse::new(PulseConfig::default());
    pulse
        .usage()
        .record("GET", "/reset/550e8400-e29b-41d4-a716-446655440000", 1);
    pulse.usage().record("GET", "/%3Cscript%3E", 1);
    assert_eq!(pulse.buffered(), 2);
    // Keys are checked through the summary in the integration
    // test; here the buffer bound and no-panic path are the point.
}

// --- Security audit 2026-12-23 (group G) ---

#[test]
fn audit_sanitize_redacts_basic_cookie_quoted_and_tab_bearer() {
    use rupirate_pulse::sanitize::sanitize_text;
    for (input, secret) in [
        ("Authorization: Basic dXNlcjpwYXNz", "dXNlcjpwYXNz"),
        ("Authorization: Bearer\tabc.def.ghi", "abc.def.ghi"),
        ("Cookie: session=supersecretvalue", "supersecretvalue"),
        ("passwd=supersecretvalue", "supersecretvalue"),
        (
            "dsn=postgres://u:supersecretvalue@db/app",
            "supersecretvalue",
        ),
        ("password=\"two words secret\"", "words"),
    ] {
        let out = sanitize_text(input);
        assert!(!out.contains(secret), "{input} -> {out}");
    }
}

#[test]
fn audit_scrub_error_redacts_basic_and_cookie() {
    for (input, secret) in [
        ("Authorization: Basic dXNlcjpwYXNz failed", "dXNlcjpwYXNz"),
        (
            "Cookie: session=supersecretvalue failed",
            "supersecretvalue",
        ),
    ] {
        let out = rupirate_pulse::scrub_error(input);
        assert!(!out.contains(secret), "{input} -> {out}");
    }
}
