//! Red-team regression tests: the audit's attack traces, kept as tests
//! so the fixed holes stay fixed. Every test here proves a finding from
//! CASHIER-AUDIT.md by attacking the crate the way the audit did.

#![cfg(feature = "stripe")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use laravel::cache;
use laravel::event::{self, listener, Event};
use laravel::testing::MakesHttpRequests;
use laravel::time::ExactDuration;
use laravel::Application;
use sha2::Sha256;

use rupirate_cashier::{Cashier, CashierServiceProvider, WebhookReceived};

/// Test application with a real webhook secret, like production.
fn create() -> Application {
    create_with_envs([
        ("STRIPE_SECRET", "sk_test_123"),
        ("STRIPE_WEBHOOK_SECRET", "whsec_test"),
        ("CASHIER_CURRENCY", "usd"),
    ])
}

/// Test application with the given environment.
fn create_with_envs<const N: usize>(envs: [(&str, &str); N]) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs(envs)
        .with_providers(|providers| {
            providers.add(CashierServiceProvider);
        })
        // Discover the `#[listener]` functions in this test file, so the
        // failing listener below actually registers. The app only
        // discovers its own crate by default; a test file is its own
        // crate (`redteam`).
        .with_events(|events, _| {
            events.discover(env!("CARGO_CRATE_NAME"));
        })
        .create()
}

/// Test application with no webhook secret: the misconfigured state.
fn create_empty_secret() -> Application {
    create_with_envs([
        ("STRIPE_SECRET", "sk_test_123"),
        ("STRIPE_WEBHOOK_SECRET", ""),
        ("CASHIER_CURRENCY", "usd"),
    ])
}

/// Test application whose default cache store is `discard`.
fn create_discard_store() -> Application {
    create_with_envs([
        ("STRIPE_SECRET", "sk_test_123"),
        ("STRIPE_WEBHOOK_SECRET", "whsec_test"),
        ("CASHIER_CURRENCY", "usd"),
        ("CACHE_STORE", "discard"),
    ])
}

/// Sign `payload` the way Stripe does, at the current time, with `secret`.
fn sign_with(payload: &[u8], secret: &str) -> String {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let mut signed = Vec::with_capacity(payload.len() + 16);
    signed.extend_from_slice(timestamp.to_string().as_bytes());
    signed.push(b'.');
    signed.extend_from_slice(payload);
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(&signed);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("t={timestamp},v1={hex}")
}

fn subscription_deleted_payload(event_id: &str) -> Vec<u8> {
    format!(
        r#"{{"id":"{event_id}","livemode":false,"type":"customer.subscription.deleted","data":{{"object":{{"id":"sub_123","customer":"cus_123","status":"canceled","current_period_start":1,"current_period_end":2,"items":{{"data":[]}}}}}}}}"#
    )
    .into_bytes()
}

async fn post_webhook(
    app: &Application,
    payload: &[u8],
    signature: &str,
) -> laravel::testing::TestResponse {
    app.post("/stripe/webhook")
        .body(payload.to_vec())
        .header("content-type", "application/json")
        .header("Stripe-Signature", signature)
        .await
}

// -- R-H1: an empty webhook secret must fail closed ------------------------

#[laravel::test(app = create_empty_secret)]
async fn empty_webhook_secret_rejects_a_forged_webhook(app: Application) {
    let events = event::fake();
    // The attacker signs with the empty key, exactly as the audit did.
    let payload = subscription_deleted_payload("evt_forged");
    let signature = sign_with(&payload, "");

    post_webhook(&app, &payload, &signature)
        .await
        .assert_status(500);
    events.assert_nothing_dispatched();
}

#[laravel::test(app = create)]
async fn empty_webhook_secret_fails_closed_at_the_service_level(app: Application) {
    let cashier = Cashier::from_config(&rupirate_cashier::CashierConfig {
        secret_key: "sk_test_123".to_string(),
        webhook_secret: String::new(),
        currency: "usd".to_string(),
        webhook_tolerance: 300,
        ..Default::default()
    });
    let payload = subscription_deleted_payload("evt_forged");
    let signature = sign_with(&payload, "");
    let error = cashier
        .webhooks()
        .handle(&payload, &signature)
        .await
        .unwrap_err();
    assert!(error
        .to_string()
        .contains("no Stripe webhook secret is configured"));
    let _ = app;
}

// -- R-M3: the discard cache driver must fail loudly -----------------------

#[laravel::test(app = create_discard_store)]
async fn discard_cache_store_refuses_webhooks(app: Application) {
    let events = event::fake();
    let payload = subscription_deleted_payload("evt_discard");
    let signature = sign_with(&payload, "whsec_test");

    // Not a silent 200 with no dispatch: a loud 500.
    post_webhook(&app, &payload, &signature)
        .await
        .assert_status(500);
    events.assert_nothing_dispatched();
}

#[laravel::test(app = create_discard_store)]
async fn discard_cache_store_fails_at_the_service_level(app: Application) {
    let cashier = app.resolve::<Cashier>().await;
    let payload = subscription_deleted_payload("evt_discard");
    let signature = sign_with(&payload, "whsec_test");
    let error = cashier
        .webhooks()
        .handle(&payload, &signature)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("not durable"));
}

// -- R-L1: a verified webhook without an id is rejected --------------------

#[laravel::test(app = create)]
async fn webhook_without_an_event_id_is_rejected(app: Application) {
    let events = event::fake();
    // A complete invoice object, but no envelope id: the rejection must
    // come from the missing id, not from a parse failure.
    let payload = br#"{"livemode":false,"type":"invoice.paid","data":{"object":{"id":"in_1","customer":"cus_123","status":"paid","amount_due":2000,"amount_paid":2000,"total":2000,"currency":"usd","created":1}}}"#;
    let signature = sign_with(payload, "whsec_test");

    post_webhook(&app, payload, &signature)
        .await
        .assert_status(400);
    events.assert_nothing_dispatched();
}

// -- Dedup under concurrency ----------------------------------------------

#[laravel::test(app = create)]
async fn concurrent_deliveries_dispatch_once(app: Application) {
    let events = event::fake();
    let payload = subscription_deleted_payload("evt_concurrent");
    let signature = sign_with(&payload, "whsec_test");

    let (first, second, third, fourth) = tokio::join!(
        post_webhook(&app, &payload, &signature),
        post_webhook(&app, &payload, &signature),
        post_webhook(&app, &payload, &signature),
        post_webhook(&app, &payload, &signature),
    );
    first.assert_ok();
    second.assert_ok();
    third.assert_ok();
    fourth.assert_ok();
    events.assert_dispatched_times::<WebhookReceived>(1);
}

// -- R-M2: the processing lease -------------------------------------------

#[laravel::test(app = create)]
async fn an_expired_processing_claim_is_retried(app: Application) {
    let events = event::fake();
    // Simulate a crash mid-dispatch: the key was claimed as
    // "processing" with a tiny lease, then the process died. Once the
    // lease expires, Stripe's retry must dispatch again.
    cache::put(
        "cashier:webhook:evt_lease_expired",
        "processing",
        ExactDuration::from(Duration::from_millis(1)),
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;

    let payload = subscription_deleted_payload("evt_lease_expired");
    let signature = sign_with(&payload, "whsec_test");
    post_webhook(&app, &payload, &signature).await.assert_ok();
    events.assert_dispatched_times::<WebhookReceived>(1);
}

#[laravel::test(app = create)]
async fn a_live_processing_claim_is_dropped_as_a_duplicate(app: Application) {
    let events = event::fake();
    // A delivery is still in flight (its lease has not expired): the
    // duplicate is dropped, not dispatched twice.
    cache::put(
        "cashier:webhook:evt_lease_live",
        "processing",
        ExactDuration::from(Duration::from_secs(300)),
    )
    .await
    .unwrap();

    let payload = subscription_deleted_payload("evt_lease_live");
    let signature = sign_with(&payload, "whsec_test");
    post_webhook(&app, &payload, &signature).await.assert_ok();
    events.assert_nothing_dispatched();
}

#[laravel::test(app = create)]
async fn a_dispatched_webhook_is_recorded_as_done(app: Application) {
    let events = event::fake();
    let payload = subscription_deleted_payload("evt_done");
    let signature = sign_with(&payload, "whsec_test");
    post_webhook(&app, &payload, &signature).await.assert_ok();
    events.assert_dispatched_times::<WebhookReceived>(1);

    // The claim was upgraded from the short processing lease to the
    // full 7-day dedup window.
    let stored: Option<String> = cache::get("cashier:webhook:evt_done").await.unwrap();
    assert_eq!(stored.as_deref(), Some("done"));
}

// -- Listener failure: the claim is released, the retry re-fires -----------

/// How many times the failing listener ran. It fails for one event id
/// only, so the other tests in this file are unaffected.
static FAILING_LISTENER_RUNS: AtomicUsize = AtomicUsize::new(0);

/// A listener that fails for `evt_listener_fails` and passes every
/// other event through. Registered for every test app in this file
/// (inventory discovery), so it must be selective.
#[listener]
async fn fail_for_one_event(event: Event<WebhookReceived>) -> laravel::Result<()> {
    if event.id.as_deref() == Some("evt_listener_fails") {
        FAILING_LISTENER_RUNS.fetch_add(1, Ordering::SeqCst);
        return Err(laravel::Error::msg("the listener failed on purpose"));
    }
    Ok(())
}

#[laravel::test(app = create)]
async fn a_failed_dispatch_releases_the_claim_so_the_retry_refires(app: Application) {
    // No event fake here: the listener must really run and fail.
    let payload = subscription_deleted_payload("evt_listener_fails");
    let signature = sign_with(&payload, "whsec_test");

    // First delivery: the listener fails, so the route is a 500.
    post_webhook(&app, &payload, &signature)
        .await
        .assert_status(500);
    assert_eq!(FAILING_LISTENER_RUNS.load(Ordering::SeqCst), 1);

    // The dedup claim was released, not kept: a retry re-fires the
    // listener instead of being dropped as a duplicate.
    assert!(
        !cache::has("cashier:webhook:evt_listener_fails")
            .await
            .unwrap(),
        "the failed delivery must not leave a dedup key behind"
    );
    post_webhook(&app, &payload, &signature)
        .await
        .assert_status(500);
    assert_eq!(FAILING_LISTENER_RUNS.load(Ordering::SeqCst), 2);
}

// -- Livemode: restricted keys and a missing field -------------------------

#[laravel::test(app = create)]
async fn livemode_must_match_the_key_including_restricted_keys(app: Application) {
    let _ = app;
    let payload = |livemode: &str| {
        format!(
            r#"{{"id":"evt_livemode","livemode":{livemode},"type":"customer.subscription.deleted","data":{{"object":{{"id":"sub_123","customer":"cus_123","status":"canceled","items":{{"data":[]}}}}}}}}"#
        )
        .into_bytes()
    };
    let missing = br#"{"id":"evt_livemode_missing","type":"customer.subscription.deleted","data":{"object":{"id":"sub_123","customer":"cus_123","status":"canceled","items":{"data":[]}}}}"#;
    for (key, body) in [
        // Restricted keys carry the same live/test split.
        ("rk_live_123", payload("false")),
        ("rk_test_123", payload("true")),
        ("sk_live_123", payload("false")),
        // A missing livemode matches neither side.
        ("sk_test_123", missing.to_vec()),
        ("rk_test_123", missing.to_vec()),
        ("rk_live_123", missing.to_vec()),
    ] {
        let cashier = Cashier::from_config(&rupirate_cashier::CashierConfig {
            secret_key: key.to_string(),
            webhook_secret: "whsec_test".to_string(),
            currency: "usd".to_string(),
            webhook_tolerance: 300,
            ..Default::default()
        });
        let signature = sign_with(&body, "whsec_test");
        let error = cashier
            .webhooks()
            .handle(&body, &signature)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("livemode"), "{key}: {error}");
    }
}
