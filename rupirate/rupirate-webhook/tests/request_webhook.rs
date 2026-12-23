#![cfg(all(feature = "receive", feature = "laravel"))]
//! Request-based receiving: a handler hands the framework
//! `Request` over and the receiver reads the exact raw body and
//! the signature, id, and event headers itself. These tests
//! build framework requests with the body not read yet (the
//! middleware shape) and prove the signature is checked over
//! the exact bytes that arrived, never a re-serialized body.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use hmac::{Hmac, KeyInit, Mac};
use rupirate_webhook::receive::{RawDelivery, WebhookReceiver};
use rupirate_webhook::{SigningSecret, SigningSecrets, WebhookError};
use sha2::Sha256;

const SECRET: &str = "whsec_test_secret_123456";
const NOW: i64 = 1_700_000_000;

// Pretty-printed, keys out of alphabetical order: re-serializing
// changes the bytes.
const PAYLOAD: &[u8] = br#"{
  "type" : "order.paid",
  "id" : "evt_request_raw",
  "total" : 42
}"#;

fn sign(payload: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(b"rupirate-webhook/v2");
    for part in [
        NOW.to_string().as_bytes(),
        b"evt_request_raw".as_slice(),
        b"order.paid".as_slice(),
        payload,
    ] {
        mac.update(&(part.len() as u64).to_be_bytes());
        mac.update(part);
    }
    let signature: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("t={NOW},v1={signature}")
}

fn framework_request(body: &[u8], headers: &[(&str, &str)]) -> laravel::http::Request {
    let mut builder = laravel::axum::http::Request::builder()
        .method("POST")
        .uri("/webhooks")
        .header("content-type", "application/json");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder
        .body(laravel::axum::body::Body::from(body.to_vec()))
        .unwrap();
    laravel::http::Request::from_http(request)
}

fn receiver(seen: Arc<AtomicUsize>) -> WebhookReceiver {
    let receiver =
        WebhookReceiver::new(SigningSecrets::single(SigningSecret::new(SECRET).unwrap()))
            .with_clock(|| NOW);
    receiver.processors().on("order.paid", move |_webhook| {
        let seen = Arc::clone(&seen);
        async move {
            seen.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    });
    receiver
}

fn signed_headers(signature: &str) -> [(&str, &str); 3] {
    [
        ("x-webhook-signature", signature),
        ("x-webhook-id", "evt_request_raw"),
        ("x-webhook-event", "order.paid"),
    ]
}

#[tokio::test]
async fn receive_request_checks_the_exact_raw_bytes() {
    let seen = Arc::new(AtomicUsize::new(0));
    let receiver = receiver(Arc::clone(&seen));
    let signature = sign(PAYLOAD);

    let mut request = framework_request(PAYLOAD, &signed_headers(&signature));
    let receipt = receiver.receive_request(&mut request).await.unwrap();
    assert_eq!(receipt.id, "evt_request_raw");
    assert!(receipt.processed);
    assert_eq!(seen.load(Ordering::SeqCst), 1);

    // The stored payload is the exact bytes that arrived.
    let stored = receiver.webhook_store().get("evt_request_raw").unwrap();
    assert_eq!(stored.payload, PAYLOAD);

    // The same signature over the re-serialized body fails:
    // verification runs over the bytes that arrived.
    let value: serde_json::Value = serde_json::from_slice(PAYLOAD).unwrap();
    let reserialized = serde_json::to_vec(&value).unwrap();
    assert_ne!(reserialized, PAYLOAD);
    let mut request = framework_request(&reserialized, &signed_headers(&signature));
    assert_eq!(
        receiver.receive_request(&mut request).await,
        Err(WebhookError::InvalidSignature)
    );
    assert_eq!(seen.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn receive_request_rejects_tampered_and_unsigned() {
    let seen = Arc::new(AtomicUsize::new(0));
    let receiver = receiver(Arc::clone(&seen));
    let signature = sign(PAYLOAD);

    let tampered = String::from_utf8(PAYLOAD.to_vec())
        .unwrap()
        .replace("42", "43")
        .into_bytes();
    let mut request = framework_request(&tampered, &signed_headers(&signature));
    assert_eq!(
        receiver.receive_request(&mut request).await,
        Err(WebhookError::InvalidSignature)
    );

    // No signature header at all.
    let mut request = framework_request(
        PAYLOAD,
        &[
            ("x-webhook-id", "evt_request_raw"),
            ("x-webhook-event", "order.paid"),
        ],
    );
    assert_eq!(
        receiver.receive_request(&mut request).await,
        Err(WebhookError::InvalidSignature)
    );

    // A malformed signature header.
    let mut request = framework_request(PAYLOAD, &signed_headers("not-a-signature"));
    assert_eq!(
        receiver.receive_request(&mut request).await,
        Err(WebhookError::InvalidSignature)
    );

    assert_eq!(seen.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn raw_delivery_from_request_carries_the_exact_bytes_and_headers() {
    let signature = sign(PAYLOAD);
    let mut request = framework_request(PAYLOAD, &signed_headers(&signature));
    // The handler shape: the framework already read the body.
    request.load_input().await.unwrap();
    let delivery = RawDelivery::from_request(&mut request, "x-webhook-signature")
        .await
        .unwrap();
    assert_eq!(delivery.payload, PAYLOAD);
    assert_eq!(delivery.signature.as_deref(), Some(signature.as_str()));
    assert_eq!(delivery.id.as_deref(), Some("evt_request_raw"));
    assert_eq!(delivery.event.as_deref(), Some("order.paid"));
}

#[tokio::test]
async fn receive_request_refuses_a_multipart_body() {
    let seen = Arc::new(AtomicUsize::new(0));
    let receiver = receiver(seen);
    let signature = sign(PAYLOAD);
    let mut request = laravel::http::Request::from_http(
        laravel::axum::http::Request::builder()
            .method("POST")
            .uri("/webhooks")
            .header("content-type", "multipart/form-data; boundary=abc")
            .header("x-webhook-signature", signature)
            .body(laravel::axum::body::Body::from(PAYLOAD.to_vec()))
            .unwrap(),
    );
    assert_eq!(
        receiver.receive_request(&mut request).await,
        Err(WebhookError::MalformedPayload)
    );
}
