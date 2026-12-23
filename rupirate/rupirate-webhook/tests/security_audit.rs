//! Regression tests from the 2026-12-23 wild-attacker audit (group C).
#![cfg(all(feature = "send", feature = "receive"))]

use std::sync::Arc;

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use rupirate_webhook::receive::{RawDelivery, WebhookReceiver};
use rupirate_webhook::send::{DestinationPolicy, WebhookCall, WebhookFake, Webhooks};
use rupirate_webhook::{SigningSecret, SigningSecrets};

const SECRET: &str = "audit-secret-0123456789";
const NOW: i64 = 1_700_000_000;

fn receiver() -> WebhookReceiver {
    let secrets = SigningSecrets::single(SigningSecret::new(SECRET).unwrap());
    WebhookReceiver::new(secrets).with_clock(|| NOW)
}

/// Sign exactly as the pre-audit scheme did:
/// HMAC over `<ts>.<id>.<event>.<payload>`.
fn legacy_sign(id: &str, event: &str, payload: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(format!("{NOW}.{id}.{event}.").as_bytes());
    mac.update(payload);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("t={NOW},v1={hex}")
}

#[tokio::test]
async fn captured_delivery_cannot_be_resplit_into_another_id_and_event() {
    // Signed for id="wh_audit.b", event="order.paid". The signed bytes are
    // identical for id="wh_audit", event="b.order.paid": a boundary shift
    // that defeats dedup and reroutes processing.
    let payload = br#"{"amount":2000}"#;
    let signature = legacy_sign("wh_audit.b", "order.paid", payload);
    let receiver = receiver();
    let shifted = receiver
        .receive(RawDelivery {
            payload: payload.to_vec(),
            signature: Some(signature.clone()),
            id: Some("wh_audit".to_string()),
            event: Some("b.order.paid".to_string()),
        })
        .await;
    assert!(
        shifted.is_err(),
        "boundary-shifted delivery verified: {shifted:?}"
    );
    // And the legacy dotted construction itself must no longer verify:
    // senders and receivers move to the length-prefixed scheme together.
    let original = receiver
        .receive(RawDelivery {
            payload: payload.to_vec(),
            signature: Some(signature),
            id: Some("wh_audit.b".to_string()),
            event: Some("order.paid".to_string()),
        })
        .await;
    assert!(original.is_err(), "legacy ambiguous signature verified");
}

#[tokio::test]
async fn sender_and_receiver_still_interoperate() {
    let fake = Arc::new(WebhookFake::new());
    let webhooks = Webhooks::new()
        .secret(SigningSecret::new(SECRET).unwrap())
        .sender(fake.clone())
        .with_clock(|| NOW);
    webhooks
        .send(
            WebhookCall::new(
                "https://example.com/hook",
                &serde_json::json!({"amount": 2000}),
            )
            .unwrap()
            .event("order.paid")
            .id("wh_audit.b"),
        )
        .await
        .unwrap();
    let attempt = &fake.sent()[0];
    let header = |name: &str| {
        attempt
            .headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    };
    let receipt = receiver()
        .receive(RawDelivery {
            payload: attempt.payload.clone(),
            signature: header("x-webhook-signature"),
            id: header("x-webhook-id"),
            event: header("x-webhook-event"),
        })
        .await
        .unwrap();
    assert_eq!(receipt.id, "wh_audit.b");
    assert_eq!(receipt.event.as_deref(), Some("order.paid"));
}

#[test]
fn ssrf_embedded_and_translated_addresses_are_refused() {
    let policy = DestinationPolicy::new();
    for url in [
        "https://[::ffff:0:7f00:1]/hook",   // IPv4-translated loopback
        "https://[64:ff9b:1::7f00:1]/hook", // local-use NAT64 loopback
        "https://[fec0::1]/hook",           // deprecated site-local
        "https://[2001:2::1]/hook",         // benchmarking
        "https://[::ffff:169.254.169.254]/hook",
    ] {
        assert!(policy.check(url).is_err(), "accepted {url}");
    }
    assert!(policy.check("https://example.com/hook").is_ok());
}

#[test]
fn ssrf_ipv4_compatible_addresses_are_judged_by_the_embedded_ipv4() {
    let policy = DestinationPolicy::new();
    for url in [
        "https://[::127.0.0.1]/hook",       // compatible loopback
        "https://[::169.254.169.254]/hook", // compatible metadata
        "https://[::10.0.0.5]/hook",        // compatible private
        "https://[::]/hook",                // unspecified
        "https://[::1]/hook",               // loopback proper
    ] {
        assert!(policy.check(url).is_err(), "accepted {url}");
    }
    // A compatible form of a public address is judged public,
    // like the mapped and NAT64 forms.
    assert!(policy.check("https://[::8.8.8.8]/hook").is_ok());
}

#[test]
fn a_stale_claim_cannot_overwrite_the_reclaiming_attempt() {
    use rupirate_webhook::receive::{
        InMemoryWebhookStore, StoredWebhook, WebhookStatus, WebhookStore,
    };
    let store = InMemoryWebhookStore::new(10);
    store
        .store(StoredWebhook {
            id: "wh_fence".to_string(),
            event: Some("order.paid".to_string()),
            payload: b"{}".to_vec(),
            received_at: NOW,
            status: WebhookStatus::Pending,
            attempts: 0,
            last_error: None,
        })
        .unwrap();
    // First claim, then the lease expires and a retry reclaims.
    let first = store.claim("wh_fence", NOW, 300).unwrap();
    let second = store.claim("wh_fence", NOW + 301, 300).unwrap();
    assert!(second.attempts > first.attempts);
    // The stale processor finishes late: its outcome is dropped.
    assert!(!store.update_claimed(
        "wh_fence",
        first.attempts,
        NOW,
        WebhookStatus::Processed,
        None,
    ));
    assert_eq!(
        store.get("wh_fence").unwrap().status,
        WebhookStatus::Processing { since: NOW + 301 }
    );
    // The current claim's outcome applies.
    assert!(store.update_claimed(
        "wh_fence",
        second.attempts,
        NOW + 301,
        WebhookStatus::Processed,
        None,
    ));
    assert_eq!(
        store.get("wh_fence").unwrap().status,
        WebhookStatus::Processed
    );
}
