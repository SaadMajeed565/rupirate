//! Hostile pass: leak, SSRF, stampede, and hang attempts.

use std::time::Duration;

use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_health::{
    validate_http_url, CheckOutcome, CustomCheck, Health, HealthConfig, HealthServiceProvider,
    HttpCheck, Status,
};

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SESSION_DRIVER", "memory")
        .with_env("HEALTH_CHECKS", "http")
        .with_env(
            "HEALTH_HTTP_URLS",
            "http://169.254.169.254/latest/meta-data/,https://evil.example.com/",
        )
        .with_env("HEALTH_HTTP_ALLOWED_HOSTS", "169.254.169.254")
        .with_env("HEALTH_CACHE_SECONDS", "0")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(HealthServiceProvider);
        })
        .create()
}

#[laravel::test(app = create)]
async fn metadata_and_unlisted_urls_are_refused_without_a_request(app: Application) {
    let health = app.resolve::<Health>().await;
    let report = health.run().await;
    // The metadata address is allowlisted by a careless operator
    // and still refused as a private literal; the second URL is
    // not allowlisted at all. Both fail fast, no request made.
    assert_eq!(report.result("http").unwrap().status, Status::Failed);
    assert_eq!(report.result("http-2").unwrap().status, Status::Failed);
    let body = app.get("/health").await.text();
    assert!(!body.contains("169.254"), "{body}");
    assert!(!body.contains("evil"), "{body}");
}

#[test]
fn ssrf_shapes_are_refused() {
    let allowed = vec!["api.example.com".to_owned()];
    for url in [
        "https://api.example.com@evil.example.com/",
        "https://evil.example.com#@api.example.com/",
        "http://0x7f000001/",
        "http://2130706433/",
        "https://api.example.com.evil.example.com/",
    ] {
        assert!(
            validate_http_url(url, &allowed, false).is_err(),
            "{url} must be refused"
        );
    }
}

#[tokio::test]
async fn a_panicking_check_fails_without_leaking_its_payload() {
    let health = Health::new(HealthConfig {
        checks: String::new(),
        cache_seconds: 0,
        ..HealthConfig::default()
    });
    health
        .register(CustomCheck::new("panicky", |_| async {
            panic!("secret hunter2 in panic payload");
        }))
        .unwrap();
    health
        .register(CustomCheck::new("fine", |_| async { CheckOutcome::ok() }))
        .unwrap();
    let report = health.run().await;
    assert_eq!(report.status, Status::Failed);
    assert_eq!(report.result("fine").unwrap().status, Status::Ok);
    let detailed = report.detailed_json().to_string();
    assert!(!detailed.contains("hunter2"), "{detailed}");
}

#[tokio::test]
async fn secret_shaped_custom_output_is_redacted_everywhere() {
    let health = Health::new(HealthConfig {
        checks: String::new(),
        cache_seconds: 0,
        ..HealthConfig::default()
    });
    health
        .register(CustomCheck::new("leaky", |_| async {
            CheckOutcome::failed(
                "postgres://app:hunter2@db.internal/app Bearer abc.def password=hunter2",
            )
            .meta("dsn", "postgres://app:hunter2@db.internal/app")
            .meta("note", "token: hunter2")
        }))
        .unwrap();
    let report = health.run().await;
    let detailed = report.detailed_json().to_string();
    assert!(!detailed.contains("hunter2"), "{detailed}");
    assert!(!detailed.contains("abc.def"), "{detailed}");
    assert!(!detailed.contains("db.internal"), "{detailed}");
}

#[tokio::test]
async fn http_check_refuses_before_any_network_use() {
    // A refused URL must fail even with no application context:
    // validation happens before the framework client is touched.
    let health = Health::new(HealthConfig {
        checks: String::new(),
        cache_seconds: 0,
        ..HealthConfig::default()
    });
    health
        .register(HttpCheck::new(
            "http://169.254.169.254/latest/meta-data/",
            vec!["169.254.169.254".to_owned()],
            false,
            Duration::from_secs(1),
        ))
        .unwrap();
    let report = health.run().await;
    assert_eq!(report.status, Status::Failed);
    assert!(report
        .result("http")
        .unwrap()
        .message
        .clone()
        .unwrap()
        .contains("refused"));
}

// --- Security audit 2026-12-23 (group G) ---

#[test]
fn audit_sanitize_redacts_basic_cookie_and_tab_bearer() {
    use rupirate_health::sanitize::sanitize_message;
    for (input, secret) in [
        ("Authorization: Basic dXNlcjpwYXNz", "dXNlcjpwYXNz"),
        ("Authorization: Bearer\tabc.def.ghi", "abc.def.ghi"),
        ("Cookie: session=supersecretvalue", "supersecretvalue"),
        ("cookie=supersecretvalue; theme=dark", "supersecretvalue"),
        ("jwt=supersecretvalue", "supersecretvalue"),
        ("private-key: supersecretvalue", "supersecretvalue"),
        ("auth: supersecretvalue", "supersecretvalue"),
    ] {
        let out = sanitize_message(input);
        assert!(!out.contains(secret), "{input} -> {out}");
    }
}
