//! Live Redis proof for webhook deduplication.
//!
//! The dedup claim lives in the default cache store, so this test
//! runs the real webhook route twice against a real Redis-backed
//! store (`CACHE_STORE=redis`) and asserts the event dispatches once
//! and the dedup key is present in Redis afterwards.
//!
//! Gated: set `CASHIER_TEST_REDIS_URL` (for example
//! `redis://127.0.0.1:16379`) to run it. Without the variable the
//! test returns immediately, so the normal suite needs no Redis.
//! Point it at a throwaway Redis only: the test writes one dedup key
//! with a 7-day TTL.
#![cfg(feature = "stripe")]

use hmac::{Hmac, KeyInit, Mac};
use laravel::event;
use laravel::testing::MakesHttpRequests;
use laravel::Application;
use sha2::Sha256;

use rupirate_cashier::{CashierServiceProvider, WebhookReceived};

fn redis_url() -> Option<String> {
    std::env::var("CASHIER_TEST_REDIS_URL")
        .ok()
        .filter(|url| !url.is_empty())
}

fn create() -> Application {
    let url = redis_url().unwrap_or_else(|| "redis://127.0.0.1:6379".to_string());
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("STRIPE_SECRET", "sk_test_123"),
            ("STRIPE_WEBHOOK_SECRET", "whsec_test"),
            ("CASHIER_CURRENCY", "usd"),
            ("CACHE_STORE", "redis"),
            ("REDIS_URL", url.as_str()),
        ])
        .with_providers(|providers| {
            providers.add(CashierServiceProvider);
        })
        .create()
}

/// Sign `payload` the way Stripe does, at the current time.
fn sign(payload: &[u8]) -> String {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let signed = format!("{timestamp}.{}", String::from_utf8_lossy(payload));
    let mut mac = Hmac::<Sha256>::new_from_slice(b"whsec_test").unwrap();
    mac.update(signed.as_bytes());
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("t={timestamp},v1={hex}")
}

#[laravel::test(app = create)]
async fn webhook_dedup_on_live_redis_dispatches_once(app: Application) {
    if redis_url().is_none() {
        eprintln!("CASHIER_TEST_REDIS_URL unset: skipping live Redis dedup proof");
        return;
    }
    let events = event::fake();
    // A unique event id per run, so a dedup key left by an earlier
    // proof run cannot make the first delivery look like a duplicate.
    let event_id = format!(
        "evt_live_redis_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let payload = format!(
        r#"{{"id":"{event_id}","livemode":false,"type":"customer.subscription.deleted","data":{{"object":{{"id":"sub_123","customer":"cus_123","status":"canceled","current_period_start":1,"current_period_end":2,"items":{{"data":[]}}}}}}}}"#
    );
    let signature = sign(payload.as_bytes());

    for _ in 0..2 {
        app.post("/stripe/webhook")
            .body(payload.clone().into_bytes())
            .header("content-type", "application/json")
            .header("Stripe-Signature", signature.clone())
            .await
            .assert_ok();
    }

    // Stripe's retry must not dispatch the same verified event twice,
    // with the claim held in Redis rather than process memory.
    events.assert_dispatched_times::<WebhookReceived>(1);

    // The dedup key itself is in the Redis-backed store, upgraded to
    // the 7-day "done" record after dispatch.
    let key = format!("cashier:webhook:{event_id}");
    let stored: Option<String> = laravel::cache::get(&key).await.unwrap();
    assert_eq!(stored.as_deref(), Some("done"));
}
