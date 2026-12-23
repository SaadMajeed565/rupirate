#![cfg(all(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]

//! Hostile pass: fail-closed behavior, secret handling, malformed
//! provider answers, and token junk. Every case here must refuse
//! the submission; a pass in any of them is a hole.

use std::sync::Arc;

use rupirate_captcha::{
    Captcha, CaptchaError, CaptchaFake, ProviderAnswer, Recaptcha, SecretKey, VerificationPolicy,
    VerificationRequest, MAX_RESPONSE_BYTES,
};

const SECRET: &str = "super-secret-key-do-not-leak";

fn captcha_with(fake: Arc<CaptchaFake>) -> Captcha {
    Captcha::new(Arc::new(
        Recaptcha::new(SECRET).unwrap().with_transport(fake),
    ))
}

#[tokio::test]
async fn network_failure_and_timeout_fail_closed() {
    let fake = Arc::new(CaptchaFake::new());
    fake.queue([Err(CaptchaError::Unavailable)]);
    let error = captcha_with(fake)
        .verify(VerificationRequest::new("token"))
        .await
        .unwrap_err();
    assert_eq!(error, CaptchaError::Unavailable);
    assert!(!error.is_rejection());
}

#[tokio::test]
async fn malformed_provider_answers_fail_closed() {
    for body in [
        "not json",
        "",
        "[]",
        "{}",
        r#"{"success":"true"}"#,
        r#"{"success":1}"#,
        r#"{"success":null}"#,
        r#"{"success":true,"score":1.5}"#,
        r#"{"success":true,"score":-0.1}"#,
        r#"{"success":true,"score":"0.9"}"#,
    ] {
        let fake = Arc::new(CaptchaFake::new());
        fake.queue_json(body);
        let result = captcha_with(fake)
            .verify(VerificationRequest::new("token"))
            .await;
        assert_eq!(
            result,
            Err(CaptchaError::MalformedResponse),
            "body {body:?} must not pass"
        );
    }
}

#[tokio::test]
async fn non_200_and_oversized_answers_fail_closed() {
    for status in [301_u16, 400, 403, 500, 503] {
        let fake = Arc::new(CaptchaFake::new());
        fake.queue([Ok(ProviderAnswer {
            status,
            body: br#"{"success":true}"#.to_vec(),
        })]);
        assert_eq!(
            captcha_with(fake)
                .verify(VerificationRequest::new("token"))
                .await,
            Err(CaptchaError::Unavailable),
            "status {status} must not pass"
        );
    }
    // An oversized body is refused even before parsing, so a
    // custom transport cannot bypass the cap.
    let fake = Arc::new(CaptchaFake::new());
    fake.queue([Ok(ProviderAnswer {
        status: 200,
        body: vec![b'x'; MAX_RESPONSE_BYTES + 1],
    })]);
    assert!(captcha_with(fake)
        .verify(VerificationRequest::new("token"))
        .await
        .is_err());
}

#[tokio::test]
async fn junk_tokens_never_reach_the_provider() {
    for token in [
        "",
        " ",
        "has space",
        "line\nbreak",
        "tab\ttoken",
        "\u{0}null",
    ] {
        let fake = Arc::new(CaptchaFake::new());
        let result = captcha_with(fake.clone())
            .verify(VerificationRequest::new(token))
            .await;
        assert_eq!(result, Err(CaptchaError::InvalidToken), "token {token:?}");
        assert_eq!(fake.sent_count(), 0, "junk token reached the provider");
    }
    let fake = Arc::new(CaptchaFake::new());
    let long = "a".repeat(100_000);
    assert_eq!(
        captcha_with(fake.clone())
            .verify(VerificationRequest::new(long))
            .await,
        Err(CaptchaError::InvalidToken)
    );
    assert_eq!(fake.sent_count(), 0);
}

#[tokio::test]
async fn secret_never_appears_in_errors_or_debug() {
    // Error messages.
    let fake = Arc::new(CaptchaFake::new());
    fake.queue_json(r#"{"success":false,"error-codes":["invalid-input-secret"]}"#);
    let error = captcha_with(fake)
        .verify(VerificationRequest::new("token"))
        .await
        .unwrap_err();
    assert!(!format!("{error}").contains(SECRET));
    assert!(!format!("{error:?}").contains(SECRET));

    // A provider that echoes junk in error codes gets sanitized.
    let fake = Arc::new(CaptchaFake::new());
    fake.queue_json(r#"{"success":false,"error-codes":["<script>alert(1)</script>","ok-code"]}"#);
    let error = captcha_with(fake)
        .verify(VerificationRequest::new("token"))
        .await
        .unwrap_err();
    let rendered = format!("{error}");
    assert!(!rendered.contains('<'), "unsanitized code in {rendered}");
    assert!(rendered.contains("ok-code"));

    // SecretKey Debug is a redaction.
    let key = SecretKey::new(SECRET).unwrap();
    assert_eq!(format!("{key:?}"), "SecretKey([redacted])");

    // A recorded call redacts secret and token in Debug.
    let fake = Arc::new(CaptchaFake::new());
    captcha_with(fake.clone())
        .verify(VerificationRequest::new("the-token-value"))
        .await
        .unwrap();
    let debug = format!("{:?}", fake.sent()[0]);
    assert!(!debug.contains(SECRET), "secret in call Debug: {debug}");
    assert!(
        !debug.contains("the-token-value"),
        "token in call Debug: {debug}"
    );
}

#[tokio::test]
async fn hostname_policy_is_exact_not_suffix() {
    for hostname in ["example.com.evil.com", "sub.example.com", "example.co", ""] {
        let fake = Arc::new(CaptchaFake::new());
        fake.queue_json(format!(r#"{{"success":true,"hostname":"{hostname}"}}"#));
        let captcha =
            captcha_with(fake).with_policy(VerificationPolicy::new().hostname("example.com"));
        assert!(
            captcha.verify(VerificationRequest::new("t")).await.is_err(),
            "hostname {hostname:?} must not pass"
        );
    }
}

#[test]
fn secret_validation_refuses_junk() {
    assert!(SecretKey::new("").is_err());
    assert!(SecretKey::new("   ").is_err());
    assert!(SecretKey::new(&"a".repeat(10_000)).is_err());
    assert!(SecretKey::new("line\nbreak").is_err());
    assert!(SecretKey::new("  padded-secret  ").is_ok());
}

#[tokio::test]
async fn score_below_threshold_is_not_rounded_up_into_a_pass() {
    // SECURITY PoC: 0.4996 rounded to 500 permille passed a 0.5 floor.
    let fake = Arc::new(CaptchaFake::new());
    fake.queue_json(r#"{"success":true,"score":0.4996}"#);
    let policy = VerificationPolicy::new().min_score_permille(500);
    assert!(captcha_with(fake)
        .verify_with_policy(VerificationRequest::new("token"), &policy)
        .await
        .is_err());
}

#[tokio::test]
async fn empty_hostname_and_action_never_satisfy_a_policy() {
    // SECURITY PoC: Some("") matched an empty expected value.
    for (body, policy) in [
        (
            r#"{"success":true,"hostname":""}"#,
            VerificationPolicy::new().hostname(""),
        ),
        (
            r#"{"success":true,"action":""}"#,
            VerificationPolicy::new().action(""),
        ),
    ] {
        let fake = Arc::new(CaptchaFake::new());
        fake.queue_json(body);
        assert!(captcha_with(fake)
            .verify_with_policy(VerificationRequest::new("token"), &policy)
            .await
            .is_err());
    }
}

#[tokio::test]
async fn junk_remote_ip_and_idempotency_key_never_reach_the_provider() {
    // SECURITY PoC: unbounded/control remoteip + idempotency values were
    // forwarded verbatim in the provider form.
    for request in [
        VerificationRequest::new("token").remote_ip("not-an-ip\r\nX: y"),
        VerificationRequest::new("token").remote_ip("x".repeat(100_000)),
        VerificationRequest::new("token").idempotency_key("k".repeat(100_000)),
    ] {
        let fake = Arc::new(CaptchaFake::new());
        assert!(captcha_with(fake.clone()).verify(request).await.is_err());
        assert_eq!(fake.sent_count(), 0);
    }
}

#[test]
fn huge_min_score_config_does_not_overflow() {
    // SECURITY PoC: whole*1000 overflowed (panic in debug, wrap in
    // release) for a large whole part.
    let config = rupirate_captcha::CaptchaConfig {
        min_score: "4294968.0".to_string(),
        ..Default::default()
    };
    assert!(config.policy().is_err());
}
