#![cfg(all(feature = "receive", feature = "laravel"))]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_webhook::receive::{ProcessMode, RawDelivery, WebhookReceiver};
use rupirate_webhook::{SigningSecret, SigningSecrets, WebhookServiceProvider};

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

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("WEBHOOK_SECRET", SECRET)])
        .with_providers(|providers| {
            providers.add(WebhookServiceProvider);
        })
        .create()
}

#[laravel::test(app = create)]
async fn endpoint_verifies_processes_and_deduplicates(app: Application) {
    let receiver = app.resolve::<WebhookReceiver>().await;
    let seen = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&seen);
    receiver.processors().on("order.paid", move |_webhook| {
        let counter = Arc::clone(&counter);
        async move {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    });

    let payload = br#"{"id":"evt_1","type":"order.paid","total":42}"#.to_vec();
    let signature = sign(SECRET, now(), "evt_1", "order.paid", &payload);
    app.post("/webhooks")
        .body(payload.clone())
        .header("content-type", "application/json")
        .header("x-webhook-signature", signature.clone())
        .header("x-webhook-id", "evt_1")
        .header("x-webhook-event", "order.paid")
        .await
        .assert_ok();
    assert_eq!(seen.load(Ordering::SeqCst), 1);

    // The sender retry is a duplicate: 200, no second processing.
    app.post("/webhooks")
        .body(payload.clone())
        .header("content-type", "application/json")
        .header("x-webhook-signature", signature)
        .header("x-webhook-id", "evt_1")
        .header("x-webhook-event", "order.paid")
        .await
        .assert_ok();
    assert_eq!(seen.load(Ordering::SeqCst), 1);

    // A forged signature is a 400 and processes nothing.
    app.post("/webhooks")
        .body(payload)
        .header("content-type", "application/json")
        .header(
            "x-webhook-signature",
            sign("whsec_wrong_secret_12345", now(), "", "", b"{}"),
        )
        .await
        .assert_status(400);
    assert_eq!(seen.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn rotation_accepts_previous_secret_and_rejects_removed_one() {
    let secrets = SigningSecrets::new()
        .with(SigningSecret::new("whsec_current_secret_123").unwrap())
        .unwrap()
        .with(SigningSecret::new(SECRET).unwrap())
        .unwrap();
    let receiver = WebhookReceiver::new(secrets).with_clock(|| NOW);
    receiver.processors().on_any(|_webhook| async { Ok(()) });
    let payload = br#"{"id":"evt_rot"}"#.to_vec();
    let receipt = receiver
        .receive(RawDelivery {
            payload: payload.clone(),
            signature: Some(sign(SECRET, NOW, "evt_rot", "", &payload)),
            id: Some("evt_rot".to_owned()),
            event: None,
        })
        .await
        .unwrap();
    assert!(receipt.processed);

    let receiver = WebhookReceiver::new(SigningSecrets::single(
        SigningSecret::new("whsec_current_secret_123").unwrap(),
    ))
    .with_clock(|| NOW);
    let error = receiver
        .receive(RawDelivery {
            payload: payload.clone(),
            signature: Some(sign(SECRET, NOW, "evt_rot2", "", &payload)),
            id: Some("evt_rot2".to_owned()),
            event: None,
        })
        .await
        .unwrap_err();
    assert_eq!(error.http_status(), 400);
}

#[tokio::test]
async fn deferred_mode_stores_then_drains() {
    let receiver =
        WebhookReceiver::new(SigningSecrets::single(SigningSecret::new(SECRET).unwrap()))
            .mode(ProcessMode::Deferred)
            .with_clock(|| NOW);
    let seen = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&seen);
    receiver.processors().on_any(move |_webhook| {
        let counter = Arc::clone(&counter);
        async move {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    });
    let payload = br#"{"id":"evt_def","type":"order.paid"}"#.to_vec();
    let receipt = receiver
        .receive(RawDelivery {
            payload: payload.clone(),
            signature: Some(sign(SECRET, NOW, "", "", &payload)),
            id: None,
            event: None,
        })
        .await
        .unwrap();
    assert!(!receipt.processed);
    assert_eq!(seen.load(Ordering::SeqCst), 0);
    assert_eq!(receiver.process_pending(10).await, 1);
    assert_eq!(seen.load(Ordering::SeqCst), 1);
    assert_eq!(receiver.process_pending(10).await, 0);
}

#[tokio::test]
async fn failed_processing_reprocesses_on_retry() {
    let receiver =
        WebhookReceiver::new(SigningSecrets::single(SigningSecret::new(SECRET).unwrap()))
            .with_clock(|| NOW);
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&attempts);
    receiver.processors().on_any(move |_webhook| {
        let counter = Arc::clone(&counter);
        async move {
            if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                Err("database is down".to_owned())
            } else {
                Ok(())
            }
        }
    });
    let payload = br#"{"id":"evt_retry"}"#.to_vec();
    let delivery = RawDelivery {
        payload: payload.clone(),
        signature: Some(sign(SECRET, NOW, "evt_retry", "", &payload)),
        id: Some("evt_retry".to_owned()),
        event: None,
    };
    let error = receiver.receive(delivery.clone()).await.unwrap_err();
    assert_eq!(error.http_status(), 500);
    let receipt = receiver.receive(delivery).await.unwrap();
    assert!(receipt.processed);
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
}
