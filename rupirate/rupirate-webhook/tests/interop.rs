#![cfg(all(feature = "send", feature = "receive"))]

//! Send-to-receive interop: the test the two old crates never
//! had. A delivery signed by the send side must verify on the
//! receive side with the same secret object, and tampering, a
//! wrong secret, and a stale timestamp must all be refused as
//! the same `InvalidSignature`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use rupirate_webhook::receive::{RawDelivery, WebhookReceiver};
use rupirate_webhook::send::{PreparedAttempt, RetryPolicy, WebhookCall, WebhookFake, Webhooks};
use rupirate_webhook::{SigningSecret, SigningSecrets, WebhookError};
use serde_json::json;

const SECRET: &str = "whsec_test_secret_123456";
const NOW: i64 = 1_700_000_000;

fn secret() -> SigningSecret {
    SigningSecret::new(SECRET).unwrap()
}

/// Send one call through a fake at `sent_at` and return the
/// captured attempt, exactly as it would arrive at a receiver.
async fn send_attempt(sent_at: i64, secret: SigningSecret) -> PreparedAttempt {
    let fake = Arc::new(WebhookFake::new());
    let webhooks = Webhooks::new()
        .secret(secret)
        .sender(fake.clone())
        .retry(RetryPolicy::none())
        .with_clock(move || sent_at);
    let report = webhooks
        .send(
            WebhookCall::new(
                "https://hooks.example.com/orders",
                &json!({ "id": 42, "total": 99 }),
            )
            .unwrap()
            .event("order.paid")
            .id("wh_interop_delivery_1"),
        )
        .await
        .unwrap();
    assert_eq!(report.id, "wh_interop_delivery_1");
    let sent = fake.sent();
    assert_eq!(sent.len(), 1);
    sent.into_iter().next().unwrap()
}

fn header(attempt: &PreparedAttempt, name: &str) -> Option<String> {
    attempt
        .headers
        .iter()
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.clone())
}

/// The captured attempt as the receiver sees it.
fn as_delivery(attempt: &PreparedAttempt) -> RawDelivery {
    RawDelivery {
        payload: attempt.payload.clone(),
        signature: header(attempt, "x-webhook-signature"),
        id: header(attempt, "x-webhook-id"),
        event: header(attempt, "x-webhook-event"),
    }
}

fn make_receiver(secrets: SigningSecrets, seen: Arc<AtomicUsize>) -> WebhookReceiver {
    let receiver = WebhookReceiver::new(secrets).with_clock(|| NOW);
    receiver.processors().on("order.paid", move |webhook| {
        let seen = Arc::clone(&seen);
        async move {
            assert_eq!(webhook.id, "wh_interop_delivery_1");
            seen.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    });
    receiver
}

#[tokio::test]
async fn send_side_signature_verifies_on_receive_side() {
    let attempt = send_attempt(NOW, secret()).await;
    let seen = Arc::new(AtomicUsize::new(0));
    // One secret object, both directions.
    let receiver = make_receiver(SigningSecrets::single(secret()), Arc::clone(&seen));

    let receipt = receiver.receive(as_delivery(&attempt)).await.unwrap();
    assert_eq!(receipt.id, "wh_interop_delivery_1");
    assert_eq!(receipt.event.as_deref(), Some("order.paid"));
    assert!(!receipt.duplicate);
    assert!(receipt.processed);
    assert_eq!(seen.load(Ordering::SeqCst), 1);

    // The same delivery again deduplicates on the signed id.
    let receipt = receiver.receive(as_delivery(&attempt)).await.unwrap();
    assert!(receipt.duplicate);
    assert!(!receipt.processed);
    assert_eq!(seen.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn tampered_payload_is_rejected() {
    let attempt = send_attempt(NOW, secret()).await;
    let seen = Arc::new(AtomicUsize::new(0));
    let receiver = make_receiver(SigningSecrets::single(secret()), Arc::clone(&seen));

    let mut delivery = as_delivery(&attempt);
    delivery.payload = br#"{"id":42,"total":1000000}"#.to_vec();
    let error = receiver.receive(delivery).await.unwrap_err();
    assert_eq!(error, WebhookError::InvalidSignature);
    assert_eq!(seen.load(Ordering::SeqCst), 0);

    // Swapping the signed id or event header breaks it too.
    let mut delivery = as_delivery(&attempt);
    delivery.id = Some("wh_interop_delivery_2".to_owned());
    let error = receiver.receive(delivery).await.unwrap_err();
    assert_eq!(error, WebhookError::InvalidSignature);

    let mut delivery = as_delivery(&attempt);
    delivery.event = Some("order.refunded".to_owned());
    let error = receiver.receive(delivery).await.unwrap_err();
    assert_eq!(error, WebhookError::InvalidSignature);
    assert_eq!(seen.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn wrong_secret_is_rejected() {
    let attempt = send_attempt(NOW, secret()).await;
    let seen = Arc::new(AtomicUsize::new(0));
    let other = SigningSecret::new("whsec_other_secret_123456").unwrap();
    let receiver = make_receiver(SigningSecrets::single(other), Arc::clone(&seen));

    let error = receiver.receive(as_delivery(&attempt)).await.unwrap_err();
    assert_eq!(error, WebhookError::InvalidSignature);
    assert_eq!(seen.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn stale_timestamp_is_rejected() {
    // Signed well outside the receiver's 300 second tolerance:
    // a captured delivery cannot be replayed later, even though
    // the signature itself is genuine.
    let attempt = send_attempt(NOW - 10_000, secret()).await;
    let seen = Arc::new(AtomicUsize::new(0));
    let receiver = make_receiver(SigningSecrets::single(secret()), Arc::clone(&seen));

    let error = receiver.receive(as_delivery(&attempt)).await.unwrap_err();
    assert_eq!(error, WebhookError::InvalidSignature);
    assert_eq!(seen.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn one_rotation_set_configures_both_directions() {
    let previous = SigningSecret::new("whsec_previous_secret_12").unwrap();
    let secrets = SigningSecrets::single(secret())
        .with(previous.clone())
        .unwrap();

    // The send side signs with the set's current secret.
    let fake = Arc::new(WebhookFake::new());
    let webhooks = Webhooks::new()
        .secrets(secrets.clone())
        .sender(fake.clone())
        .retry(RetryPolicy::none())
        .with_clock(|| NOW);
    webhooks
        .send(
            WebhookCall::new("https://hooks.example.com/orders", &json!({ "id": 42 }))
                .unwrap()
                .event("order.paid")
                .id("wh_interop_delivery_1"),
        )
        .await
        .unwrap();
    let attempt = fake.sent().into_iter().next().unwrap();

    let seen = Arc::new(AtomicUsize::new(0));
    let receiver = make_receiver(secrets, Arc::clone(&seen));
    let receipt = receiver.receive(as_delivery(&attempt)).await.unwrap();
    assert!(receipt.processed);

    // And a sender still on the previous secret verifies too.
    let attempt = send_attempt(NOW, previous).await;
    let seen = Arc::new(AtomicUsize::new(0));
    let secrets = SigningSecrets::single(secret())
        .with(SigningSecret::new("whsec_previous_secret_12").unwrap())
        .unwrap();
    let receiver = make_receiver(secrets, Arc::clone(&seen));
    let receipt = receiver.receive(as_delivery(&attempt)).await.unwrap();
    assert!(receipt.processed);
}

#[tokio::test]
async fn hard_payload_cap_is_one_value_for_both_directions() {
    assert_eq!(rupirate_webhook::HARD_MAX_PAYLOAD_BYTES, 1024 * 1024);
    assert_eq!(
        rupirate_webhook::send::HARD_MAX_PAYLOAD_BYTES,
        rupirate_webhook::receive::HARD_MAX_PAYLOAD_BYTES
    );
    assert_eq!(
        rupirate_webhook::send::DEFAULT_MAX_PAYLOAD_BYTES,
        rupirate_webhook::receive::DEFAULT_MAX_PAYLOAD_BYTES
    );

    // Even configured above it, the receiver refuses over the
    // unified hard cap (the old receiver allowed 5 MiB).
    let seen = Arc::new(AtomicUsize::new(0));
    let receiver =
        make_receiver(SigningSecrets::single(secret()), seen).max_payload_bytes(5 * 1024 * 1024);
    let big = format!("{{\"data\":\"{}\"}}", "x".repeat(1024 * 1024));
    let error = receiver
        .receive(RawDelivery {
            payload: big.into_bytes(),
            signature: None,
            id: None,
            event: None,
        })
        .await
        .unwrap_err();
    assert_eq!(error, WebhookError::PayloadTooLarge { limit: 1024 * 1024 });

    // And the sender refuses the same size before sending.
    let fake = Arc::new(WebhookFake::new());
    let webhooks = Webhooks::new()
        .secret(secret())
        .sender(fake.clone())
        .max_payload_bytes(5 * 1024 * 1024);
    let big = format!("{{\"data\":\"{}\"}}", "x".repeat(1024 * 1024));
    let error = webhooks
        .send(WebhookCall::raw(
            "https://hooks.example.com/orders",
            big.into_bytes(),
        ))
        .await
        .unwrap_err();
    assert!(matches!(error, WebhookError::Invalid(_)), "{error}");
    assert_eq!(fake.sent_count(), 0);
}

#[cfg(not(feature = "laravel"))]
#[tokio::test]
async fn without_laravel_no_default_sender_fails_closed() {
    // No framework, no sender set: refuse rather than pretend to
    // deliver through a fake.
    let webhooks = Webhooks::new().secret(secret());
    let error = webhooks
        .send(WebhookCall::new("https://hooks.example.com/orders", &json!({ "id": 42 })).unwrap())
        .await
        .unwrap_err();
    assert!(matches!(error, WebhookError::Invalid(_)), "{error}");
    assert!(error.to_string().contains("no sender"), "{error}");
}
