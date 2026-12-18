#![cfg(all(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]

use std::sync::Arc;

use rupirate_captcha::{
    Captcha, CaptchaError, CaptchaFake, Hcaptcha, ProviderAnswer, Recaptcha, Turnstile,
    VerificationPolicy, VerificationRequest,
};

fn recaptcha_with(fake: Arc<CaptchaFake>) -> Recaptcha {
    Recaptcha::new("test-secret").unwrap().with_transport(fake)
}

#[tokio::test]
async fn recaptcha_v3_success_carries_score_and_action() {
    let fake = Arc::new(CaptchaFake::new());
    fake.queue_json(
        r#"{"success":true,"score":0.9,"action":"signup","hostname":"example.com","challenge_ts":"2026-12-15T00:00:00Z"}"#,
    );
    let driver = recaptcha_with(fake.clone());
    let policy = VerificationPolicy::new()
        .hostname("example.com")
        .action("signup")
        .min_score_permille(500);
    let verification = rupirate_captcha::CaptchaProvider::verify(
        &driver,
        VerificationRequest::new("token-abc").remote_ip("203.0.113.7"),
        &policy,
    )
    .await
    .unwrap();
    assert_eq!(verification.provider, "recaptcha");
    assert_eq!(verification.score_permille, Some(900));
    assert_eq!(verification.action.as_deref(), Some("signup"));
    assert_eq!(verification.hostname.as_deref(), Some("example.com"));

    let sent = fake.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].url(),
        "https://www.google.com/recaptcha/api/siteverify"
    );
    assert_eq!(sent[0].field("response"), Some("token-abc"));
    assert_eq!(sent[0].field("remoteip"), Some("203.0.113.7"));
    assert_eq!(sent[0].field("secret"), Some("test-secret"));
}

#[tokio::test]
async fn turnstile_sends_idempotency_key() {
    let fake = Arc::new(CaptchaFake::new());
    fake.queue_json(
        r#"{"success":true,"hostname":"example.com","action":"signup","cdata":"session-1"}"#,
    );
    let driver = Turnstile::new("test-secret")
        .unwrap()
        .with_transport(fake.clone());
    let captcha = Captcha::new(Arc::new(driver))
        .with_policy(VerificationPolicy::new().hostname("EXAMPLE.com."));
    let verification = captcha
        .verify(
            VerificationRequest::new("token-xyz")
                .idempotency_key("550e8400-e29b-41d4-a716-446655440000"),
        )
        .await
        .unwrap();
    assert_eq!(verification.provider, "turnstile");
    assert_eq!(captcha.response_field(), "cf-turnstile-response");
    let sent = fake.sent();
    assert_eq!(
        sent[0].url(),
        "https://challenges.cloudflare.com/turnstile/v0/siteverify"
    );
    assert_eq!(
        sent[0].field("idempotency_key"),
        Some("550e8400-e29b-41d4-a716-446655440000")
    );
}

#[tokio::test]
async fn hcaptcha_binds_site_key() {
    let fake = Arc::new(CaptchaFake::new());
    fake.queue_json(r#"{"success":true,"hostname":"example.com","credit":false}"#);
    let driver = Hcaptcha::new("test-secret")
        .unwrap()
        .with_site_key("site-key-1")
        .with_transport(fake.clone());
    let captcha = Captcha::new(Arc::new(driver));
    captcha
        .verify(VerificationRequest::new("token-1"))
        .await
        .unwrap();
    assert_eq!(captcha.response_field(), "h-captcha-response");
    let sent = fake.sent();
    assert_eq!(sent[0].url(), "https://api.hcaptcha.com/siteverify");
    assert_eq!(sent[0].field("sitekey"), Some("site-key-1"));
}

#[tokio::test]
async fn rejection_carries_sanitized_error_codes() {
    let fake = Arc::new(CaptchaFake::new());
    fake.queue_json(
        r#"{"success":false,"error-codes":["timeout-or-duplicate","invalid-input-response"]}"#,
    );
    let captcha = Captcha::new(Arc::new(recaptcha_with(fake)));
    let error = captcha
        .verify(VerificationRequest::new("spent-token"))
        .await
        .unwrap_err();
    assert_eq!(
        error,
        CaptchaError::Rejected {
            error_codes: vec![
                "timeout-or-duplicate".to_string(),
                "invalid-input-response".to_string()
            ]
        }
    );
    assert!(error.is_rejection());
}

#[tokio::test]
async fn policy_mismatches_fail_closed() {
    // Wrong hostname.
    let fake = Arc::new(CaptchaFake::new());
    fake.queue_json(r#"{"success":true,"hostname":"evil.example","score":0.9,"action":"signup"}"#);
    let captcha = Captcha::new(Arc::new(recaptcha_with(fake)))
        .with_policy(VerificationPolicy::new().hostname("example.com"));
    assert_eq!(
        captcha.verify(VerificationRequest::new("t")).await,
        Err(CaptchaError::PolicyMismatch("hostname"))
    );

    // Low score.
    let fake = Arc::new(CaptchaFake::new());
    fake.queue_json(r#"{"success":true,"hostname":"example.com","score":0.1,"action":"signup"}"#);
    let captcha = Captcha::new(Arc::new(recaptcha_with(fake)))
        .with_policy(VerificationPolicy::new().min_score_permille(500));
    assert_eq!(
        captcha.verify(VerificationRequest::new("t")).await,
        Err(CaptchaError::PolicyMismatch("score"))
    );

    // A v2 answer (no score, no action) under a v3 policy.
    let fake = Arc::new(CaptchaFake::new());
    fake.queue_json(r#"{"success":true,"hostname":"example.com"}"#);
    let captcha = Captcha::new(Arc::new(recaptcha_with(fake))).with_policy(
        VerificationPolicy::new()
            .action("signup")
            .min_score_permille(500),
    );
    assert!(captcha.verify(VerificationRequest::new("t")).await.is_err());
}

#[test]
fn config_builds_and_refuses_half_configuration() {
    use rupirate_captcha::CaptchaConfig;

    let mut config = CaptchaConfig {
        provider: "turnstile".to_string(),
        secret: "test-secret".to_string(),
        site_key: String::new(),
        expected_hostname: "example.com".to_string(),
        expected_action: String::new(),
        min_score: "0.5".to_string(),
        timeout_seconds: 5,
    };
    let captcha = Captcha::from_config(&config).unwrap().unwrap();
    assert_eq!(captcha.provider_name(), "turnstile");

    config.secret = String::new();
    assert!(matches!(
        Captcha::from_config(&config),
        Err(CaptchaError::Configuration(_))
    ));

    config.secret = "test-secret".to_string();
    config.provider = "unknown-provider".to_string();
    assert!(matches!(
        Captcha::from_config(&config),
        Err(CaptchaError::Configuration(_))
    ));

    config.provider = String::new();
    assert!(Captcha::from_config(&config).unwrap().is_none());

    config.provider = "recaptcha".to_string();
    config.min_score = "1.5".to_string();
    assert!(Captcha::from_config(&config).is_err());
    config.min_score = "0.5e0".to_string();
    assert!(Captcha::from_config(&config).is_err());
}

/// The running example: a signup form guarded by the middleware,
/// with the framework HTTP fake answering as Turnstile. The real
/// provider is never contacted.
fn create_app() -> laravel::Application {
    use laravel::routing::Router;
    laravel::Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_env("CAPTCHA_PROVIDER", "turnstile")
        .with_env("CAPTCHA_SECRET", "test-secret")
        .with_env("CAPTCHA_EXPECTED_HOSTNAME", "example.com")
        .with_providers(|providers| {
            providers.add(rupirate_captcha::CaptchaServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|routes: &mut Router| {
                routes
                    .post("/signup", |_request: laravel::http::Request| async {
                        laravel::http::Response::new("welcome")
                    })
                    .middleware(rupirate_captcha::verify_captcha);
            });
        })
        .create()
}

#[laravel::test(app = create_app)]
async fn middleware_verifies_before_the_handler(app: laravel::Application) {
    use laravel::http::client;
    use laravel::testing::MakesHttpRequests;

    let _fake = client::fake().with(
        "*challenges.cloudflare.com*",
        client::response().json(serde_json::json!({
            "success": true,
            "hostname": "example.com",
        })),
    );
    let ok = app
        .post("/signup")
        .form([("cf-turnstile-response", "good-token")])
        .await;
    ok.assert_ok();
    assert_eq!(ok.text(), "welcome");

    // A provider rejection is a 422 and the handler never runs.
    let _fake = client::fake().with(
        "*challenges.cloudflare.com*",
        client::response().json(serde_json::json!({
            "success": false,
            "error-codes": ["timeout-or-duplicate"],
        })),
    );
    let refused = app
        .post("/signup")
        .form([("cf-turnstile-response", "spent-token")])
        .await;
    refused.assert_status(422);

    // No token at all is refused without contacting the provider.
    let missing = app.post("/signup").form([("email", "a@b.c")]).await;
    missing.assert_status(422);
}

#[test]
fn provider_answer_type_is_public_for_custom_transports() {
    let answer = ProviderAnswer {
        status: 200,
        body: br#"{"success":true}"#.to_vec(),
    };
    assert_eq!(answer.status, 200);
}
