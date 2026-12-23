#![cfg(feature = "receive")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rupirate_webhook::receive::{
    InMemoryWebhookStore, PayloadOnlyValidator, RawDelivery, StoredWebhook, WebhookReceiver,
    WebhookStatus, WebhookStore,
};
use rupirate_webhook::{SigningSecret, SigningSecrets, WebhookError};

const SECRET: &str = "whsec_test_secret_123456";
const NOW: i64 = 1_700_000_000;

fn sign(secret: &str, timestamp: i64, id: &str, event: &str, payload: &[u8]) -> String {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(b"rupirate-webhook/v2");
    for part in [
        timestamp.to_string().as_bytes(),
        id.as_bytes(),
        event.as_bytes(),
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
    format!("t={timestamp},v1={signature}")
}

fn receiver() -> WebhookReceiver {
    WebhookReceiver::new(SigningSecrets::single(SigningSecret::new(SECRET).unwrap()))
        .with_clock(|| NOW)
}

fn delivery(payload: &[u8], signature: Option<String>) -> RawDelivery {
    RawDelivery {
        payload: payload.to_vec(),
        signature,
        id: Some("evt_test".to_owned()),
        event: Some("order.paid".to_owned()),
    }
}

#[tokio::test]
async fn forged_stale_and_malformed_signatures_all_fail_the_same() {
    let payload = br#"{"id":"evt_test"}"#;
    let good = sign(SECRET, NOW, "evt_test", "order.paid", payload);
    let cases: Vec<Option<String>> = vec![
        None,
        Some(String::new()),
        Some("garbage".to_owned()),
        Some(sign(
            "whsec_wrong_secret_12345",
            NOW,
            "evt_test",
            "order.paid",
            payload,
        )),
        Some(sign(
            SECRET,
            NOW - 10_000,
            "evt_test",
            "order.paid",
            payload,
        )),
        Some(sign(
            SECRET,
            NOW + 10_000,
            "evt_test",
            "order.paid",
            payload,
        )),
        Some(sign(
            SECRET,
            NOW,
            "evt_test",
            "order.paid",
            br#"{"id":"other"}"#,
        )),
        Some(format!("{good},t={NOW}")),
        Some(format!("{good},v0=abcd")),
        Some(format!("t={NOW},v1=zz")),
        Some(format!("t=notanumber,v1={}", "a".repeat(64))),
        Some(format!(" t={NOW} , v1={}", "a".repeat(64))),
    ];
    for signature in cases {
        let seen = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&seen);
        let receiver = receiver();
        receiver.processors().on_any(move |_webhook| {
            let counter = Arc::clone(&counter);
            async move {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        });
        let error = receiver
            .receive(delivery(payload, signature))
            .await
            .unwrap_err();
        assert_eq!(error, WebhookError::InvalidSignature);
        assert_eq!(error.http_status(), 400);
        assert_eq!(seen.load(Ordering::SeqCst), 0);
        assert!(receiver.webhook_store().get("evt_test").is_none());
    }
}

#[tokio::test]
async fn empty_secret_fails_closed_with_500() {
    let receiver = WebhookReceiver::new(SigningSecrets::new()).with_clock(|| NOW);
    let payload = br#"{"id":"evt_test"}"#;
    let error = receiver
        .receive(delivery(
            payload,
            Some(sign(SECRET, NOW, "evt_test", "order.paid", payload)),
        ))
        .await
        .unwrap_err();
    assert_eq!(error, WebhookError::MissingSecret);
    assert_eq!(error.http_status(), 500);
    assert!(SigningSecret::new("").is_err());
    assert!(SigningSecret::new("short").is_err());
}

#[tokio::test]
async fn oversized_and_malformed_payloads_are_refused() {
    let big = vec![b'x'; 300 * 1024];
    let error = receiver()
        .receive(delivery(
            &big,
            Some(sign(SECRET, NOW, "evt_test", "order.paid", &big)),
        ))
        .await
        .unwrap_err();
    assert_eq!(error.http_status(), 413);

    let payload = b"not json";
    let error = receiver()
        .receive(delivery(
            payload,
            Some(sign(SECRET, NOW, "evt_test", "order.paid", payload)),
        ))
        .await
        .unwrap_err();
    assert_eq!(error, WebhookError::MalformedPayload);
    assert_eq!(error.http_status(), 400);
}

#[tokio::test]
async fn replay_without_id_deduplicates_on_signature() {
    let seen = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&seen);
    let receiver = receiver();
    receiver.processors().on_any(move |_webhook| {
        let counter = Arc::clone(&counter);
        async move {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    });
    let payload = br#"{"total":42}"#.to_vec();
    let raw = RawDelivery {
        payload: payload.clone(),
        signature: Some(sign(SECRET, NOW, "", "", &payload)),
        id: None,
        event: None,
    };
    let first = receiver.receive(raw.clone()).await.unwrap();
    let second = receiver.receive(raw).await.unwrap();
    assert!(!first.duplicate);
    assert!(second.duplicate);
    assert_eq!(seen.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn slow_processor_times_out_and_marks_failed() {
    let receiver = receiver().process_timeout(Duration::from_millis(50));
    receiver.processors().on_any(|_webhook| async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        Ok(())
    });
    let payload = br#"{"id":"evt_test"}"#;
    let error = receiver
        .receive(delivery(
            payload,
            Some(sign(SECRET, NOW, "evt_test", "order.paid", payload)),
        ))
        .await
        .unwrap_err();
    assert_eq!(error.http_status(), 500);
    let stored = receiver.webhook_store().get("evt_test").unwrap();
    assert_eq!(stored.status, WebhookStatus::Failed);
    assert!(stored.last_error.unwrap().contains("timed out"));
}

#[tokio::test]
async fn malformed_id_and_event_are_refused() {
    let payload = br#"{"id":"evt_test"}"#;
    let mut raw = delivery(
        payload,
        Some(sign(SECRET, NOW, "evt_test", "order.paid", payload)),
    );
    raw.id = Some("bad id\r\ninjected".to_owned());
    assert_eq!(
        receiver().receive(raw).await.unwrap_err().http_status(),
        400
    );
    let mut raw = delivery(
        payload,
        Some(sign(SECRET, NOW, "evt_test", "order.paid", payload)),
    );
    raw.event = Some("bad event".to_owned());
    assert_eq!(
        receiver().receive(raw).await.unwrap_err().http_status(),
        400
    );
}

#[test]
fn store_growth_is_bounded_and_never_evicts_unprocessed() {
    let store = InMemoryWebhookStore::new(2);
    let make = |id: &str, status: WebhookStatus| StoredWebhook {
        id: id.to_owned(),
        event: None,
        payload: b"{}".to_vec(),
        received_at: NOW,
        status,
        attempts: 0,
        last_error: None,
    };
    store.store(make("a", WebhookStatus::Pending)).unwrap();
    store.store(make("b", WebhookStatus::Pending)).unwrap();
    // Full of unprocessed work: refuse, do not drop.
    assert_eq!(
        store.store(make("c", WebhookStatus::Pending)).unwrap_err(),
        WebhookError::StoreFull
    );
    store.update("a", WebhookStatus::Processed, None);
    store.store(make("c", WebhookStatus::Pending)).unwrap();
    assert!(store.get("a").is_none());
    assert_eq!(store.len(), 2);
    assert_eq!(store.prune_processed_before(NOW + 1), 0);
}

#[test]
fn secrets_never_appear_in_debug() {
    let secret = SigningSecret::new(SECRET).unwrap();
    assert!(!format!("{secret:?}").contains(SECRET));
    let secrets = SigningSecrets::single(secret);
    assert!(!format!("{secrets:?}").contains(SECRET));
}

#[tokio::test]
async fn panicking_processor_marks_failed_not_crash() {
    let receiver = receiver();
    receiver.processors().on_any(|_webhook| async {
        panic!("processor bug");
        #[allow(unreachable_code)]
        Ok(())
    });
    let payload = br#"{"id":"evt_test"}"#;
    let error = receiver
        .receive(delivery(
            payload,
            Some(sign(SECRET, NOW, "evt_test", "order.paid", payload)),
        ))
        .await
        .unwrap_err();
    assert_eq!(error.http_status(), 500);
    let stored = receiver.webhook_store().get("evt_test").unwrap();
    assert_eq!(stored.status, WebhookStatus::Failed);
}

#[tokio::test]
async fn swapped_id_or_event_header_breaks_the_signature() {
    // A captured delivery replayed with a fresh id (to defeat
    // deduplication) or a different event (to reroute processing)
    // must not verify: both headers are inside the signature.
    let payload = br#"{"id":"evt_test","type":"order.paid"}"#;
    let signature = sign(SECRET, NOW, "evt_test", "order.paid", payload);
    for (id, event) in [("evt_fresh", "order.paid"), ("evt_test", "order.refunded")] {
        let receiver = receiver();
        receiver.processors().on_any(|_webhook| async { Ok(()) });
        let error = receiver
            .receive(RawDelivery {
                payload: payload.to_vec(),
                signature: Some(signature.clone()),
                id: Some(id.to_owned()),
                event: Some(event.to_owned()),
            })
            .await
            .unwrap_err();
        assert_eq!(error, WebhookError::InvalidSignature);
    }
}

#[tokio::test]
async fn payload_only_validator_ignores_unsigned_headers() {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
    let secrets = SigningSecrets::single(SigningSecret::new(SECRET).unwrap());
    let receiver = WebhookReceiver::new(secrets.clone())
        .validator(Arc::new(PayloadOnlyValidator::new(secrets)))
        .with_clock(|| NOW);
    let seen = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&seen);
    receiver.processors().on("order.paid", move |_webhook| {
        let counter = Arc::clone(&counter);
        async move {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    });
    let payload = br#"{"type":"order.paid"}"#.to_vec();
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(&payload);
    let signature: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    // Attacker-chosen id and event headers are ignored: routing
    // comes from the payload and deduplication from the signature.
    for id in ["evt_a", "evt_b"] {
        receiver
            .receive(RawDelivery {
                payload: payload.clone(),
                signature: Some(signature.clone()),
                id: Some(id.to_owned()),
                event: Some("order.refunded".to_owned()),
            })
            .await
            .unwrap();
    }
    assert_eq!(seen.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn no_processor_leaves_delivery_pending_for_a_later_drain() {
    let receiver = receiver();
    let payload = br#"{"id":"evt_test","type":"order.paid"}"#;
    let receipt = receiver
        .receive(delivery(
            payload,
            Some(sign(SECRET, NOW, "evt_test", "order.paid", payload)),
        ))
        .await
        .unwrap();
    assert!(!receipt.processed);
    assert_eq!(
        receiver.webhook_store().get("evt_test").unwrap().status,
        WebhookStatus::Pending
    );
    receiver.processors().on_any(|_webhook| async { Ok(()) });
    assert_eq!(receiver.process_pending(10).await, 1);
    assert_eq!(
        receiver.webhook_store().get("evt_test").unwrap().status,
        WebhookStatus::Processed
    );
}

#[test]
fn claim_is_atomic_and_lease_bounded() {
    let store = InMemoryWebhookStore::new(10);
    store
        .store(StoredWebhook {
            id: "a".to_owned(),
            event: None,
            payload: b"{}".to_vec(),
            received_at: NOW,
            status: WebhookStatus::Pending,
            attempts: 0,
            last_error: None,
        })
        .unwrap();
    assert!(store.claim("a", NOW, 300).is_some());
    // A second claim inside the lease loses.
    assert!(store.claim("a", NOW + 10, 300).is_none());
    // After the lease it may be reclaimed, and it is drainable.
    assert_eq!(store.drainable(10, NOW + 301, 300).len(), 1);
    assert!(store.claim("a", NOW + 301, 300).is_some());
    store.update("a", WebhookStatus::Processed, None);
    assert!(store.claim("a", NOW + 1000, 300).is_none());
}

#[tokio::test]
async fn timed_out_processor_is_aborted_not_detached() {
    let receiver = receiver().process_timeout(Duration::from_millis(50));
    let applied = Arc::new(AtomicUsize::new(0));
    let flag = Arc::clone(&applied);
    receiver.processors().on_any(move |_webhook| {
        let flag = Arc::clone(&flag);
        async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            flag.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    });
    let payload = br#"{"id":"evt_test"}"#;
    assert!(receiver
        .receive(delivery(
            payload,
            Some(sign(SECRET, NOW, "evt_test", "order.paid", payload)),
        ))
        .await
        .is_err());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(applied.load(Ordering::SeqCst), 0);
}
