#![cfg(all(feature = "send", feature = "laravel"))]

use std::sync::Arc;
use std::time::Duration;

use laravel::http::client::{self, Request};
use laravel::Application;
use rupirate_webhook::send::{AttemptOutcome, RetryPolicy, WebhookCall, WebhookFake, Webhooks};
use rupirate_webhook::{SigningSecret, WebhookServiceProvider};
use serde_json::json;

const SECRET: &str = "whsec_test_secret_123456";

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("WEBHOOK_SECRET", SECRET)])
        .with_providers(|providers| {
            providers.add(WebhookServiceProvider);
        })
        .create()
}

fn fast_retry() -> RetryPolicy {
    RetryPolicy::new()
        .max_attempts(3)
        .base_delay(Duration::ZERO)
        .max_delay(Duration::ZERO)
}

#[laravel::test(app = create)]
async fn provider_registers_webhooks_and_framework_fake_intercepts(app: Application) {
    let http = client::fake()
        .with("hooks.example.com/*", json!({ "ok": true }))
        .prevent_stray_requests();
    let webhooks = app.resolve::<Webhooks>().await;
    let report = webhooks
        .send(
            WebhookCall::new(
                "https://hooks.example.com/orders?token=path-secret",
                &json!({ "id": 42 }),
            )
            .unwrap()
            .event("order.paid"),
        )
        .await
        .unwrap();
    assert_eq!(report.status, 200);
    assert_eq!(report.attempts, 1);
    assert_eq!(report.host, "hooks.example.com");
    http.assert_sent(|request: &Request| {
        request.has_header("x-webhook-event", "order.paid")
            && request.header("x-webhook-signature").is_some()
            && request.header("x-webhook-id").is_some()
    });
    let records = webhooks.log().recent(10);
    assert_eq!(records.len(), 1);
    assert!(records[0].delivered);
    assert_eq!(records[0].host, "hooks.example.com");
}

#[tokio::test]
async fn signature_matches_framework_hmac_and_id_is_stable_across_retries() {
    let fake = Arc::new(WebhookFake::new());
    fake.queue([AttemptOutcome::status(500), AttemptOutcome::status(200)]);
    let webhooks = Webhooks::new()
        .secret(SigningSecret::new(SECRET).unwrap())
        .sender(fake.clone())
        .retry(fast_retry())
        .with_clock(|| 1_700_000_000);
    let report = webhooks
        .send(
            WebhookCall::raw("https://hooks.example.com/x", br#"{"id":1}"#.to_vec())
                .event("order.paid")
                .id("wh_test_delivery_1"),
        )
        .await
        .unwrap();
    assert_eq!(report.attempts, 2);
    let sent = fake.sent();
    assert_eq!(sent.len(), 2);
    let header = |attempt: usize, name: &str| {
        sent[attempt]
            .headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .unwrap()
    };
    // Independently computed HMAC-SHA256 of the length-prefixed
    // scheme under the test secret.
    assert_eq!(
        header(0, "x-webhook-signature"),
        format!("t=1700000000,v1={}", expected_signature())
    );
    assert_eq!(header(0, "x-webhook-id"), header(1, "x-webhook-id"));
    assert_eq!(report.id, header(0, "x-webhook-id"));
}

#[tokio::test]
async fn client_errors_do_not_retry_and_server_errors_exhaust() {
    let fake = Arc::new(WebhookFake::new());
    fake.queue([AttemptOutcome::status(422)]);
    let webhooks = Webhooks::new()
        .secret(SigningSecret::new(SECRET).unwrap())
        .sender(fake.clone())
        .retry(fast_retry());
    let error = webhooks
        .send(WebhookCall::raw(
            "https://hooks.example.com/x",
            b"{}".to_vec(),
        ))
        .await
        .unwrap_err();
    assert_eq!(fake.sent_count(), 1);
    assert!(error.to_string().contains("422"));
    assert!(error.is_retryable());

    let fake = Arc::new(WebhookFake::new());
    fake.queue([
        AttemptOutcome::no_response(),
        AttemptOutcome::status(503),
        AttemptOutcome::status(503),
    ]);
    let webhooks = Webhooks::new()
        .secret(SigningSecret::new(SECRET).unwrap())
        .sender(fake.clone())
        .retry(fast_retry());
    let error = webhooks
        .send(WebhookCall::raw(
            "https://hooks.example.com/x",
            b"{}".to_vec(),
        ))
        .await
        .unwrap_err();
    assert_eq!(fake.sent_count(), 3);
    assert!(error.to_string().contains("3 attempt"));
    assert_eq!(webhooks.log().recent(10).len(), 3);
}

#[test]
fn retry_after_is_honored_up_to_the_cap() {
    let policy = RetryPolicy::new()
        .max_attempts(5)
        .base_delay(Duration::from_secs(10))
        .max_delay(Duration::from_secs(60));
    assert_eq!(policy.delay_after(1, None), Duration::from_secs(10));
    assert_eq!(policy.delay_after(2, None), Duration::from_secs(20));
    assert_eq!(
        policy.delay_after(1, Some(Duration::from_secs(30))),
        Duration::from_secs(30)
    );
    assert_eq!(
        policy.delay_after(1, Some(Duration::from_secs(86_400))),
        Duration::from_secs(60)
    );
    assert!(policy.should_retry_status(429));
    assert!(policy.should_retry_status(500));
    assert!(!policy.should_retry_status(404));
    assert!(!policy.should_retry_status(302));
}

fn expected_signature() -> String {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(b"rupirate-webhook/v2");
    for part in [
        b"1700000000".as_slice(),
        b"wh_test_delivery_1".as_slice(),
        b"order.paid".as_slice(),
        br#"{"id":1}"#.as_slice(),
    ] {
        mac.update(&(part.len() as u64).to_be_bytes());
        mac.update(part);
    }
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
