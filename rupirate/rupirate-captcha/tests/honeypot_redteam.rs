#![cfg(feature = "honeypot")]

//! Hostile red-team tests: attack the honeypot the way a bot would.
//! Every test here must stay green: a failing test is a hole.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::event::Event;
use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_captcha::honeypot::{Honeypot, HoneypotConfig, HoneypotError, SpamDetectedEvent};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn config() -> HoneypotConfig {
    HoneypotConfig {
        enabled: true,
        required: true,
        field: "extra_email".to_string(),
        time_field: "honeypot_time".to_string(),
        randomize: true,
        check_timing: true,
        min_seconds: 1,
        max_seconds: 7200,
        scope: "honeypot".to_string(),
        secret: "redteam-secret-0123456789".to_string(),
    }
}

fn submitted(honeypot: &Honeypot, rendered_at: u64, trap: &str) -> HashMap<String, String> {
    HashMap::from([
        ("extra_email".to_string(), trap.to_string()),
        (
            "honeypot_time".to_string(),
            honeypot.time_token(rendered_at),
        ),
    ])
}

#[test]
fn forged_token_without_the_secret_is_rejected() {
    let honeypot = Honeypot::new(&config());
    // A bot that guesses the format but not the secret.
    for forged in [
        "1000000.extra_email.0000000000000000000000000000000000000000000000000000000000000000",
        "1000000.extra_email.ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        "1000000.extra_email.zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
        "1000000.extra_email.",
        "1000000..abcd",
        ".extra_email.abcd",
        "extra_email.1000000.abcd",
        // (An empty token is `MissingToken`, not `InvalidToken`: a
        // blank field counts as absent. That case is covered by the
        // missing-token tests.)
        "not-a-token",
    ] {
        let bad = HashMap::from([
            ("extra_email".to_string(), String::new()),
            ("honeypot_time".to_string(), forged.to_string()),
        ]);
        assert_eq!(
            honeypot.validate_at(&bad, 1_000_010),
            Err(HoneypotError::InvalidToken),
            "forged token {forged:?} must not validate"
        );
    }
}

#[test]
fn huge_and_oversized_tokens_are_rejected_without_panic() {
    let honeypot = Honeypot::new(&config());
    let huge = format!("{}.extra_email.{}", u64::MAX, "ab".repeat(5000));
    let bad = HashMap::from([
        ("extra_email".to_string(), String::new()),
        ("honeypot_time".to_string(), huge),
    ]);
    assert_eq!(
        honeypot.validate_at(&bad, 1_000_010),
        Err(HoneypotError::InvalidToken)
    );
    // A timestamp one second in the future is already a forgery.
    let future = submitted(&honeypot, 1_000_011, "");
    assert_eq!(
        honeypot.validate_at(&future, 1_000_010),
        Err(HoneypotError::InvalidToken)
    );
}

#[test]
fn swapped_fields_do_not_validate() {
    let honeypot = Honeypot::new(&config());
    let token = honeypot.time_token(1_000_000);
    // The token string itself as the trap value: filled.
    let swapped = HashMap::from([
        ("extra_email".to_string(), token.clone()),
        ("honeypot_time".to_string(), token),
    ]);
    assert_eq!(
        honeypot.validate_at(&swapped, 1_000_010),
        Err(HoneypotError::Filled)
    );
    // A bot value as the token: invalid, not missing.
    let swapped = HashMap::from([
        ("extra_email".to_string(), String::new()),
        ("honeypot_time".to_string(), "bot@example.com".to_string()),
    ]);
    assert_eq!(
        honeypot.validate_at(&swapped, 1_000_010),
        Err(HoneypotError::InvalidToken)
    );
}

#[test]
fn token_replay_within_its_lifetime_passes() {
    // Tokens are stateless and single-use is impossible without
    // server-side state: a token rendered once can be submitted
    // twice while it is fresh. This test pins that behavior so the
    // limitation stays visible instead of silently changing. Use
    // CSRF protection and throttling alongside the honeypot.
    let honeypot = Honeypot::new(&config());
    let first = submitted(&honeypot, 1_000_000, "");
    let second = first.clone();
    assert!(honeypot.validate_at(&first, 1_000_010).is_ok());
    assert!(honeypot.validate_at(&second, 1_000_020).is_ok());
    // ...but not after it expires.
    assert_eq!(
        honeypot.validate_at(&second, 1_000_000 + 7201),
        Err(HoneypotError::Expired {
            age_seconds: 7201,
            max_seconds: 7200
        })
    );
}

#[test]
fn case_mismatch_on_the_trap_name_is_not_the_trap() {
    let honeypot = Honeypot::new(&config());
    let bad = HashMap::from([
        ("Extra_Email".to_string(), "bot".to_string()),
        ("honeypot_time".to_string(), honeypot.time_token(1_000_000)),
    ]);
    assert_eq!(
        honeypot.validate_at(&bad, 1_000_010),
        Err(HoneypotError::MissingField)
    );
}

#[test]
fn empty_secret_does_not_mean_empty_hmac_key() {
    // With no configured secret, the HMAC key must be random bytes,
    // not an empty key: an empty HMAC key would let anyone forge
    // tokens with a known key.
    let config = HoneypotConfig {
        secret: String::new(),
        ..config()
    };
    let honeypot = Honeypot::new(&config);
    let token = honeypot.time_token(1_000_000);
    let submitted = HashMap::from([
        ("extra_email".to_string(), String::new()),
        ("honeypot_time".to_string(), token),
    ]);
    assert!(honeypot.validate_at(&submitted, 1_000_010).is_ok());
    // The same timestamp signed with an empty key must not verify.
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    let mut mac = Hmac::<Sha256>::new_from_slice(b"").unwrap();
    // The exact bytes the crate signs: version prefix, scope,
    // timestamp, and field name, NUL-separated.
    let mut message = b"rupirate-honeypot-v1\0honeypot\0".to_vec();
    message.extend_from_slice(b"1000000\0extra_email");
    mac.update(&message);
    let forged = format!(
        "1000000.extra_email.{}",
        hex::encode(mac.finalize().into_bytes())
    );
    let forged = HashMap::from([
        ("extra_email".to_string(), String::new()),
        ("honeypot_time".to_string(), forged),
    ]);
    assert_eq!(
        honeypot.validate_at(&forged, 1_000_010),
        Err(HoneypotError::InvalidToken)
    );
}

/// Counts spam the real listener sees on the listener test's own
/// route. The listener is registered on every red-team app, so it
/// only counts its own path: the other tests' bot submissions must
/// not move this counter.
static SPAM_LISTENER_RUNS: AtomicUsize = AtomicUsize::new(0);

async fn record_spam(event: Event<SpamDetectedEvent>) {
    if event.path == "/contact-listener" && event.reason == HoneypotError::Filled {
        SPAM_LISTENER_RUNS.fetch_add(1, Ordering::SeqCst);
    }
}

/// The contact app from the package tests, for HTTP-level attacks.
fn create() -> Application {
    use laravel::container::Inject;
    use laravel::http::Response;
    use laravel::routing::Router;
    use rupirate_captcha::honeypot::validate_honeypot;
    use rupirate_captcha::CaptchaServiceProvider;

    async fn show_form(honeypot: Inject<Honeypot>) -> Response {
        Response::new(honeypot.render()).with_header("content-type", "text/html")
    }

    async fn submit() -> &'static str {
        "submitted"
    }

    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("HONEYPOT_SECRET", "test-secret-0123456789")
        .with_env("HONEYPOT_SECONDS", "0")
        .with_providers(|providers| {
            providers.add(CaptchaServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/contact", show_form);
                route.post("/contact", submit).middleware(validate_honeypot);
            });
        })
        .create()
}

#[laravel::test(app = create_listener)]
async fn real_listener_runs_on_spam(app: Application) {
    let before = SPAM_LISTENER_RUNS.load(Ordering::SeqCst);
    let honeypot = app.resolve::<Honeypot>().await;
    let token = honeypot.time_token(now());
    app.post("/contact-listener")
        .form([
            ("honeypot_time", token.as_str()),
            ("extra_email", "bot@example.com"),
        ])
        .await
        .assert_status(422);
    assert_eq!(
        SPAM_LISTENER_RUNS.load(Ordering::SeqCst),
        before + 1,
        "the listener runs once per spam submission"
    );
}

/// The contact app with the listener, on the listener test's own
/// route, so no other test's bot submission moves the counter.
fn create_listener() -> Application {
    use laravel::routing::Router;
    use rupirate_captcha::honeypot::validate_honeypot;
    use rupirate_captcha::CaptchaServiceProvider;

    async fn submit() -> &'static str {
        "submitted"
    }

    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("HONEYPOT_SECRET", "test-secret-0123456789")
        .with_env("HONEYPOT_SECONDS", "0")
        .with_providers(|providers| {
            providers.add(CaptchaServiceProvider);
        })
        .with_events(|events, _| {
            events.listen(record_spam);
        })
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route
                    .post("/contact-listener", submit)
                    .middleware(validate_honeypot);
            });
        })
        .create()
}

#[laravel::test(app = create)]
async fn duplicate_trap_field_cannot_sneak_an_empty_value_through(app: Application) {
    // A bot sends the trap twice: once empty, once filled. If the
    // framework kept the first value, the filled one would slip
    // through; if it keeps the last, the submission is spam.
    let honeypot = app.resolve::<Honeypot>().await;
    let token = honeypot.time_token(now());
    let response = app
        .post("/contact")
        .form([
            ("honeypot_time", token.as_str()),
            ("extra_email", ""),
            ("extra_email", "bot@example.com"),
        ])
        .await;
    response.assert_status(422);
}

#[laravel::test(app = create)]
async fn token_in_the_query_string_does_not_replace_the_body(app: Application) {
    // Query parameters must not stand in for body fields: the token
    // and the trap belong in the submitted form body.
    let honeypot = app.resolve::<Honeypot>().await;
    let token = honeypot.time_token(now());
    let response = app
        .post(format!("/contact?honeypot_time={token}&extra_email="))
        .form([("message", "hello")])
        .await;
    response.assert_status(422);
}

#[laravel::test(app = create)]
async fn get_requests_are_never_checked(app: Application) {
    // A GET with honeypot-looking query parameters is not a form
    // submission and must not be rejected.
    app.get("/contact?extra_email=bot&honeypot_time=garbage")
        .await
        .assert_ok();
}
