//! Paddle driver tests: the unified concept API billing through
//! Paddle, against HTTP fakes. There is no live Paddle account on
//! this VM, so these prove request shapes, response mapping,
//! webhook verification, and the merchant-of-record differences
//! against fakes shaped like Paddle's documented API, not against
//! Paddle itself. The red-team cases (forged webhooks, replay,
//! provider confusion, secret leakage) live here too.
#![cfg(feature = "paddle")]

use hmac::{Hmac, KeyInit, Mac};
use laravel::cache;
use laravel::event;
use laravel::http::client::{self, Request};
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::Application;
use serde_json::{json, Value as Json};
use sha2::Sha256;

use rupirate_cashier::{
    BillingProvider, Cashier, CashierConfig, CashierServiceProvider, PaddleClient,
    PaddleWebhookEvent, PaddleWebhookReceived,
};

const API_KEY: &str = "pdl_sdbx_apikey_CANARY_SECRET";
const WEBHOOK_SECRET: &str = "pdl_ntfset_test";

fn create() -> Application {
    create_with_envs([
        ("CASHIER_PROVIDER", "paddle"),
        ("PADDLE_API_KEY", API_KEY),
        ("PADDLE_WEBHOOK_SECRET", WEBHOOK_SECRET),
        ("PADDLE_SANDBOX", "true"),
        // Tests sign at the current time; a wider window keeps a
        // slow test machine from flaking. The default is 5.
        ("PADDLE_WEBHOOK_TOLERANCE", "300"),
        ("CASHIER_CURRENCY", "usd"),
    ])
}

fn create_with_envs<const N: usize>(envs: [(&str, &str); N]) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs(envs)
        .with_providers(|providers| {
            providers.add(CashierServiceProvider);
        })
        .create()
}

fn create_empty_secret() -> Application {
    create_with_envs([
        ("CASHIER_PROVIDER", "paddle"),
        ("PADDLE_API_KEY", API_KEY),
        ("PADDLE_WEBHOOK_SECRET", ""),
        ("PADDLE_SANDBOX", "true"),
    ])
}

fn create_discard_store() -> Application {
    create_with_envs([
        ("CASHIER_PROVIDER", "paddle"),
        ("PADDLE_API_KEY", API_KEY),
        ("PADDLE_WEBHOOK_SECRET", WEBHOOK_SECRET),
        ("PADDLE_SANDBOX", "true"),
        ("PADDLE_WEBHOOK_TOLERANCE", "300"),
        ("CACHE_STORE", "discard"),
    ])
}

fn cashier() -> Cashier {
    Cashier::from_config(&CashierConfig {
        provider: "paddle".to_string(),
        paddle_api_key: API_KEY.to_string(),
        paddle_webhook_secret: WEBHOOK_SECRET.to_string(),
        paddle_sandbox: true,
        paddle_webhook_tolerance: 300,
        ..Default::default()
    })
}

/// Wrap a Paddle entity in Paddle's `{data, meta}` envelope.
fn envelope(data: Json) -> Json {
    json!({ "data": data, "meta": { "request_id": "req_test" } })
}

fn subscription_json(status: &str) -> Json {
    json!({
        "id": "sub_01h04vsc0qhwtsbsxh3422wjs4",
        "customer_id": "ctm_01grnn4zta5a1mf02jjze7y2ys",
        "status": status,
        "current_billing_period": {
            "starts_at": "2024-10-12T07:20:50Z",
            "ends_at": "2099-11-12T07:20:50Z",
        },
        "custom_data": { "user_id": "42" },
        "items": [{
            "price": {
                "id": "pri_monthly",
                "unit_price": { "amount": "2000", "currency_code": "USD" },
                "billing_cycle": { "interval": "month", "frequency": 1 },
            },
            "quantity": 1,
        }],
    })
}

fn transaction_json(status: &str) -> Json {
    json!({
        "id": "txn_01h04vsbhqc62t8hmd4z3b578c",
        "status": status,
        "customer_id": "ctm_01grnn4zta5a1mf02jjze7y2ys",
        "subscription_id": "sub_01h04vsc0qhwtsbsxh3422wjs4",
        "invoice_number": "123-45678",
        "currency_code": "USD",
        "created_at": "2024-10-12T07:20:50Z",
        "details": { "totals": { "grand_total": "2400", "tax": "400" } },
        "checkout": { "url": "https://example.com/pay?_ptxn=txn_01h04vsbhqc62t8hmd4z3b578c" },
        "custom_data": { "user_id": "42" },
        "items": [{
            "price": {
                "id": "pri_monthly",
                "billing_cycle": { "interval": "month", "frequency": 1 },
            },
            "quantity": 1,
        }],
    })
}

/// Sign `payload` the way Paddle does, at the current time.
fn sign_with(payload: &[u8], secret: &str) -> String {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    sign_at(payload, timestamp, secret)
}

fn sign_at(payload: &[u8], timestamp: i64, secret: &str) -> String {
    let mut signed = format!("{timestamp}:").into_bytes();
    signed.extend_from_slice(payload);
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(&signed);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("ts={timestamp};h1={hex}")
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn subscription_created_payload(event_id: &str) -> Vec<u8> {
    json!({
        "event_id": event_id,
        "event_type": "subscription.created",
        "occurred_at": "2024-10-12T07:20:50Z",
        "notification_id": "ntf_01h04vsc0qhwtsbsxh3422wjs4",
        "data": subscription_json("active"),
    })
    .to_string()
    .into_bytes()
}

async fn post_webhook(
    app: &Application,
    payload: &[u8],
    signature: &str,
) -> laravel::testing::TestResponse {
    app.post("/paddle/webhook")
        .body(payload.to_vec())
        .header("content-type", "application/json")
        .header("Paddle-Signature", signature)
        .await
}

// -- The unified API on Paddle ----------------------------------------------

#[laravel::test(app = create)]
async fn paddle_service_is_registered(app: Application) {
    let cashier = app.resolve::<Cashier>().await;
    assert_eq!(cashier.provider(), BillingProvider::Paddle);
    assert!(cashier.configured());
    assert!(cashier.paddle_client().is_some());
}

#[laravel::test(app = create)]
async fn create_customer_and_checkout(app: Application) {
    let _ = app;
    let http = client::fake()
        .with(
            "sandbox-api.paddle.com/customers",
            envelope(json!({
                "id": "ctm_01grnn4zta5a1mf02jjze7y2ys",
                "email": "ada@example.com",
                "name": "Ada",
                "created_at": "2024-10-12T07:20:50Z",
                "custom_data": { "user_id": "42" },
            })),
        )
        .with(
            "sandbox-api.paddle.com/transactions",
            envelope(transaction_json("ready")),
        )
        .prevent_stray_requests();

    let cashier = cashier();
    let customer = cashier
        .customers()
        .create("ada@example.com", Some("Ada"))
        .await
        .unwrap();
    assert_eq!(customer.id, "ctm_01grnn4zta5a1mf02jjze7y2ys");
    assert_eq!(
        customer.metadata.get("user_id").map(String::as_str),
        Some("42")
    );

    // Checkout is a transaction with a hosted URL; the success and
    // cancel URLs are accepted for API parity and not sent (the
    // Paddle transaction API has no redirect fields).
    let session = cashier
        .checkout()
        .create(
            Some(&customer.id),
            "pri_monthly",
            1,
            "https://example.com/success",
            "https://example.com/cancel",
        )
        .await
        .unwrap();
    assert_eq!(session.mode, "subscription");
    assert!(session.url.as_deref().unwrap().contains("_ptxn="));

    let sent: Vec<Request> = http.sent();
    assert_eq!(sent.len(), 2);
    // Paddle-Version is pinned and the key is a Bearer token.
    assert_eq!(sent[0].header("Paddle-Version"), Some("1"));
    assert_eq!(sent[1].data()["items"][0]["price_id"], json!("pri_monthly"));
    assert!(sent[1].data().get("checkout").is_none());
    assert!(sent[1].data().get("success_url").is_none());
    assert!(sent[1].data().get("cancel_url").is_none());
    // No idempotency header is faked for Paddle.
    assert!(sent[1].header("Idempotency-Key").is_none());
}

#[laravel::test(app = create)]
async fn subscriptions_cancel_pause_resume_swap_and_quantity(app: Application) {
    let _ = app;
    let http = client::fake()
        .with(
            "sandbox-api.paddle.com/subscriptions/sub_01h04vsc0qhwtsbsxh3422wjs4/cancel",
            envelope(subscription_json("active")),
        )
        .with(
            "sandbox-api.paddle.com/subscriptions/sub_01h04vsc0qhwtsbsxh3422wjs4/pause",
            envelope(subscription_json("paused")),
        )
        .with(
            "sandbox-api.paddle.com/subscriptions/sub_01h04vsc0qhwtsbsxh3422wjs4/resume",
            envelope(subscription_json("active")),
        )
        // The bare subscription route answers the resume state
        // read (paused, so resume calls the resume endpoint) and
        // the swap/quantity PATCHes.
        .with(
            "sandbox-api.paddle.com/subscriptions/sub_01h04vsc0qhwtsbsxh3422wjs4",
            envelope(subscription_json("paused")),
        )
        .prevent_stray_requests();

    let cashier = cashier();
    let subscription: rupirate_cashier::Subscription = serde_json::from_value(json!({
        "id": "sub_01h04vsc0qhwtsbsxh3422wjs4",
        "customer": "ctm_01grnn4zta5a1mf02jjze7y2ys",
        "status": "active",
        "items": { "data": [{
            "id": "pri_monthly",
            "price": { "id": "pri_monthly", "unit_amount": 2000, "currency": "usd" },
            "quantity": 1,
        }]},
    }))
    .unwrap();

    cashier
        .subscriptions()
        .cancel(&subscription.id, true)
        .await
        .unwrap();
    let paused = cashier
        .subscriptions()
        .pause(&subscription.id, true)
        .await
        .unwrap();
    assert!(paused.paused());
    // Resume reads the current state first (paused -> resume).
    cashier
        .subscriptions()
        .resume(&subscription.id)
        .await
        .unwrap();
    cashier
        .subscriptions()
        .swap_price(&subscription, "pri_yearly")
        .await
        .unwrap();
    cashier
        .subscriptions()
        .set_quantity(&subscription, 5)
        .await
        .unwrap();

    let sent: Vec<Request> = http.sent();
    let bodies: Vec<Json> = sent.iter().map(|request| request.data()).collect();
    assert_eq!(bodies[0]["effective_from"], json!("next_billing_period"));
    assert_eq!(bodies[1]["effective_from"], json!("next_billing_period"));
    // Resume: a GET to read state, then the resume POST.
    assert_eq!(sent[2].method().as_str(), "GET");
    assert!(sent[3].url().ends_with("/resume"));
    // Swap and quantity are PATCHes with the full item list and a
    // proration mode.
    assert_eq!(sent[4].method().as_str(), "PATCH");
    assert_eq!(bodies[4]["items"][0]["price_id"], json!("pri_yearly"));
    assert_eq!(
        bodies[4]["proration_billing_mode"],
        json!("prorated_immediately")
    );
    assert_eq!(bodies[5]["items"][0]["quantity"], json!(5));
}

#[laravel::test(app = create)]
async fn resume_a_scheduled_cancel_removes_the_scheduled_change(app: Application) {
    let _ = app;
    let mut scheduled = subscription_json("active");
    scheduled["scheduled_change"] = json!({
        "action": "cancel",
        "effective_at": "2024-11-12T07:20:50Z",
    });
    let http = client::fake()
        .with(
            "sandbox-api.paddle.com/subscriptions/sub_01h04vsc0qhwtsbsxh3422wjs4",
            envelope(scheduled),
        )
        .prevent_stray_requests();

    cashier()
        .subscriptions()
        .resume("sub_01h04vsc0qhwtsbsxh3422wjs4")
        .await
        .unwrap();

    let sent: Vec<Request> = http.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].method().as_str(), "PATCH");
    assert_eq!(sent[1].data()["scheduled_change"], Json::Null);
}

#[laravel::test(app = create)]
async fn portal_and_invoices(app: Application) {
    let _ = app;
    let _http = client::fake()
        .with(
            "sandbox-api.paddle.com/customers/ctm_1/portal-sessions",
            envelope(json!({
                "id": "cpls_01h4ge9r64c22exjsx0fy8b48b",
                "customer_id": "ctm_1",
                "urls": {
                    "general": { "overview": "https://customer-portal.paddle.com/cpl_1?action=overview&token=x" },
                    "subscriptions": [],
                },
            })),
        )
        .with(
            "sandbox-api.paddle.com/transactions*",
            envelope(json!([transaction_json("completed")])),
        )
        .prevent_stray_requests();

    let cashier = cashier();
    let portal = cashier
        .portal()
        .create("ctm_1", "https://example.com/account")
        .await
        .unwrap();
    assert!(portal.url.contains("customer-portal.paddle.com"));

    // Invoices are Paddle transactions, mapped: Paddle issued
    // them, tax included in the total.
    let invoices = cashier.invoices().list("ctm_1", 10).await.unwrap();
    assert_eq!(invoices.len(), 1);
    assert!(invoices[0].paid());
    assert_eq!(invoices[0].total, 2400);
    assert_eq!(invoices[0].number.as_deref(), Some("123-45678"));
}

#[laravel::test(app = create)]
async fn paddle_errors_surface_code_and_detail_without_the_key(app: Application) {
    let _ = app;
    let _http = client::fake()
        .with(
            "sandbox-api.paddle.com/customers",
            client::response().status(409).json(json!({
                "error": {
                    "type": "request_error",
                    "code": "customer_already_exists",
                    "detail": "A customer with this email already exists.",
                },
                "meta": { "request_id": "req_1" },
            })),
        )
        .prevent_stray_requests();

    let error = cashier()
        .customers()
        .create("ada@example.com", None)
        .await
        .unwrap_err();
    let message = error.to_string();
    assert!(message.contains("customer_already_exists"), "{message}");
    assert!(message.contains("already exists"), "{message}");
    assert!(
        !message.contains("CANARY"),
        "error leaked the key: {message}"
    );
}

#[test]
fn paddle_client_debug_redacts_the_api_key() {
    let client = PaddleClient::new(API_KEY);
    let debug = format!("{client:?}");
    assert!(!debug.contains("CANARY"), "Debug leaked the key: {debug}");
}

// -- Merchant-of-record differences are errors, not fakes -------------------

#[laravel::test(app = create)]
async fn creating_a_subscription_directly_is_rejected_with_a_pointer(app: Application) {
    let _ = app;
    // No fake route: if the driver tried HTTP, the fake would fail.
    let _http = client::fake().prevent_stray_requests();
    let cashier = cashier();

    let error = cashier
        .subscriptions()
        .create("ctm_1", "pri_monthly")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("checkout"), "{error}");

    let error = cashier
        .subscriptions()
        .create_with_trial("ctm_1", "pri_monthly", 1, 14)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("trial"), "{error}");
}

#[laravel::test(app = create)]
async fn promotion_codes_are_rejected_not_ignored(app: Application) {
    let _ = app;
    let _http = client::fake().prevent_stray_requests();
    let error = cashier()
        .checkout()
        .create_with_options(
            None,
            "pri_monthly",
            1,
            "https://example.com/success",
            "https://example.com/cancel",
            rupirate_cashier::CheckoutOptions {
                allow_promotion_codes: true,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("promotion"), "{error}");
}

#[laravel::test(app = create)]
async fn swapping_an_unknown_item_is_rejected_before_http(app: Application) {
    let _ = app;
    let _http = client::fake().prevent_stray_requests();
    let subscription: rupirate_cashier::Subscription = serde_json::from_value(json!({
        "id": "sub_1", "customer": "ctm_1", "status": "active",
        "items": { "data": [{
            "id": "pri_monthly",
            "price": { "id": "pri_monthly", "currency": "usd" },
            "quantity": 1,
        }]},
    }))
    .unwrap();
    let error = cashier()
        .subscriptions()
        .swap_item_price(
            &subscription,
            "pri_nope",
            "pri_yearly",
            rupirate_cashier::ProrationBehavior::CreateProrations,
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("pri_nope"), "{error}");
}

// -- Webhooks: verify, dispatch, dedup --------------------------------------

#[laravel::test(app = create)]
async fn webhook_route_verifies_dispatches_and_deduplicates(app: Application) {
    let events = event::fake();
    let payload = subscription_created_payload("evt_paddle_1");
    let signature = sign_with(&payload, WEBHOOK_SECRET);

    post_webhook(&app, &payload, &signature)
        .await
        .assert_status(200);
    // A replay inside the tolerance window is absorbed by dedup:
    // 200, but no second dispatch.
    post_webhook(&app, &payload, &signature)
        .await
        .assert_status(200);
    events.assert_dispatched_times::<PaddleWebhookReceived>(1);

    // A forged signature is a 400 and dispatches nothing.
    let forged = sign_with(&payload, "pdl_ntfset_attacker");
    post_webhook(&app, &payload, &forged)
        .await
        .assert_status(400);
    events.assert_dispatched_times::<PaddleWebhookReceived>(1);
}

#[laravel::test(app = create)]
async fn webhook_event_parses_into_the_typed_variant(app: Application) {
    let _ = app;
    let payload = subscription_created_payload("evt_paddle_typed");
    let signature = sign_with(&payload, WEBHOOK_SECRET);
    let event = cashier()
        .webhooks()
        .handle_paddle(&payload, &signature)
        .await
        .unwrap();
    assert_eq!(event.kind(), "subscription.created");
    match event {
        PaddleWebhookEvent::SubscriptionCreated(subscription) => {
            assert!(subscription.active());
            assert_eq!(
                subscription.metadata.get("user_id").map(String::as_str),
                Some("42")
            );
        }
        other => panic!("expected SubscriptionCreated, got {other:?}"),
    }
    // The dedup key is namespaced away from Stripe's.
    assert!(cache::has("cashier:webhook:paddle:evt_paddle_typed")
        .await
        .unwrap());
}

#[laravel::test(app = create)]
async fn concurrent_deliveries_dispatch_once(app: Application) {
    let events = event::fake();
    let payload = subscription_created_payload("evt_paddle_concurrent");
    let signature = sign_with(&payload, WEBHOOK_SECRET);
    let cashier = cashier();
    let first_hooks = cashier.webhooks();
    let second_hooks = cashier.webhooks();
    let (first, second) = tokio::join!(
        first_hooks.handle_paddle(&payload, &signature),
        second_hooks.handle_paddle(&payload, &signature),
    );
    assert!(first.is_ok() && second.is_ok());
    events.assert_dispatched_times::<PaddleWebhookReceived>(1);
    let _ = app;
}

#[laravel::test(app = create_discard_store)]
async fn discard_cache_store_refuses_paddle_webhooks(app: Application) {
    let events = event::fake();
    let payload = subscription_created_payload("evt_paddle_discard");
    let signature = sign_with(&payload, WEBHOOK_SECRET);
    // Fail closed: a 500 Paddle retries, never a silent 200 drop.
    post_webhook(&app, &payload, &signature)
        .await
        .assert_status(500);
    events.assert_dispatched_times::<PaddleWebhookReceived>(0);
}

#[laravel::test(app = create)]
async fn webhook_without_an_event_id_is_rejected(app: Application) {
    let events = event::fake();
    let payload = json!({
        "event_type": "subscription.created",
        "data": subscription_json("active"),
    })
    .to_string()
    .into_bytes();
    let signature = sign_with(&payload, WEBHOOK_SECRET);
    post_webhook(&app, &payload, &signature)
        .await
        .assert_status(400);
    events.assert_dispatched_times::<PaddleWebhookReceived>(0);
}

#[laravel::test(app = create)]
async fn stale_timestamp_is_rejected(app: Application) {
    let events = event::fake();
    let payload = subscription_created_payload("evt_paddle_stale");
    let signature = sign_at(&payload, now() - 10_000, WEBHOOK_SECRET);
    post_webhook(&app, &payload, &signature)
        .await
        .assert_status(400);
    events.assert_dispatched_times::<PaddleWebhookReceived>(0);
}

// -- Red team: empty secret, provider confusion -----------------------------

#[laravel::test(app = create_empty_secret)]
async fn empty_webhook_secret_rejects_a_forged_webhook(app: Application) {
    let events = event::fake();
    // The attacker signs with the empty key.
    let payload = subscription_created_payload("evt_paddle_forged");
    let signature = sign_with(&payload, "");
    post_webhook(&app, &payload, &signature)
        .await
        .assert_status(500);
    events.assert_dispatched_times::<PaddleWebhookReceived>(0);
}

#[cfg(feature = "stripe")]
#[laravel::test(app = create)]
async fn a_stripe_delivery_to_a_paddle_app_is_rejected(app: Application) {
    // Provider confusion: even a correctly Stripe-signed webhook
    // (with the Paddle secret as the HMAC key, the best an attacker
    // who learned one secret could do) is rejected before
    // verification, because this app bills through Paddle.
    let payload = br#"{"id":"evt_stripe_1","type":"customer.subscription.deleted","data":{"object":{"id":"sub_1","customer":"cus_1","status":"canceled","items":{"data":[]}}}}"#
        .to_vec();
    let timestamp = now();
    let mut signed = format!("{timestamp}.").into_bytes();
    signed.extend_from_slice(&payload);
    let mut mac = Hmac::<Sha256>::new_from_slice(WEBHOOK_SECRET.as_bytes()).unwrap();
    mac.update(&signed);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let error = cashier()
        .webhooks()
        .handle(&payload, &format!("t={timestamp},v1={hex}"))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Paddle"), "{error}");
    let _ = app;
}

#[laravel::test(app = create)]
async fn a_stripe_shaped_signature_header_is_rejected(app: Application) {
    let events = event::fake();
    let payload = subscription_created_payload("evt_paddle_confused");
    // Stripe's header shape at the Paddle endpoint.
    post_webhook(&app, &payload, "t=1700000000,v1=abcd")
        .await
        .assert_status(400);
    events.assert_dispatched_times::<PaddleWebhookReceived>(0);
}

#[laravel::test(app = create)]
async fn selecting_an_uncompiled_or_unknown_provider_fails_clearly(app: Application) {
    let _ = app;
    let _http = client::fake().prevent_stray_requests();
    let cashier = Cashier::from_config(&CashierConfig {
        provider: "braintree".to_string(),
        ..Default::default()
    });
    assert!(!cashier.configured());
    let error = cashier
        .customers()
        .create("ada@example.com", None)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("braintree"), "{error}");
}

#[cfg(feature = "stripe")]
#[laravel::test(app = create)]
async fn a_paddle_delivery_to_a_stripe_app_is_rejected(app: Application) {
    // The reverse confusion: a correctly Paddle-signed webhook
    // handed to a Stripe-billing Cashier is rejected before
    // verification.
    let stripe_cashier = Cashier::from_config(&CashierConfig {
        provider: "stripe".to_string(),
        secret_key: "sk_test_123".to_string(),
        webhook_secret: "whsec_test".to_string(),
        paddle_webhook_secret: WEBHOOK_SECRET.to_string(),
        paddle_webhook_tolerance: 300,
        ..Default::default()
    });
    let payload = subscription_created_payload("evt_paddle_confused_reverse");
    let signature = sign_with(&payload, WEBHOOK_SECRET);
    let error = stripe_cashier
        .webhooks()
        .handle_paddle(&payload, &signature)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Stripe"), "{error}");
    let _ = app;
}

#[laravel::test(app = create)]
async fn tampered_payload_and_future_timestamp_are_rejected(app: Application) {
    let events = event::fake();
    let payload = subscription_created_payload("evt_paddle_tampered");
    let signature = sign_with(&payload, WEBHOOK_SECRET);
    // Sign one payload, send another: the HMAC covers the raw bytes.
    let tampered = subscription_created_payload("evt_paddle_tampered_other");
    post_webhook(&app, &tampered, &signature)
        .await
        .assert_status(400);
    // A correctly signed but far-future timestamp is outside the
    // tolerance window, exactly like a stale one.
    let future = sign_at(&payload, now() + 10_000, WEBHOOK_SECRET);
    post_webhook(&app, &payload, &future)
        .await
        .assert_status(400);
    events.assert_dispatched_times::<PaddleWebhookReceived>(0);
}

#[laravel::test(app = create)]
async fn cashier_info_never_prints_paddle_secrets(app: Application) {
    app.command("cashier:info")
        .await
        .assert_successful()
        .assert_output_contains("Provider: paddle")
        .assert_output_contains("Paddle API key set: true")
        .assert_output_missing("CANARY")
        .assert_output_missing(WEBHOOK_SECRET);
}

#[laravel::test(app = create)]
async fn escape_hatch_checkout_url_override_and_validations(app: Application) {
    let _ = app;
    let http = client::fake()
        .with(
            "sandbox-api.paddle.com/transactions",
            envelope(transaction_json("ready")),
        )
        .prevent_stray_requests();
    let service = cashier();
    let client = service.paddle_client().unwrap().clone();
    // checkout_url names another approved payment-link page; it is
    // sent as checkout.url, the one writable checkout field.
    client
        .create_checkout_transaction(
            None,
            "pri_monthly",
            1,
            Some("https://example.com/pay"),
            Some(json!({ "user_id": "42" })),
        )
        .await
        .unwrap();
    let sent: Vec<Request> = http.sent();
    assert_eq!(
        sent[0].data()["checkout"]["url"],
        json!("https://example.com/pay")
    );
    assert_eq!(sent[0].data()["custom_data"]["user_id"], json!("42"));

    // Validations fail before any HTTP call (the fake would reject
    // a stray request): empty/zero charge items, >25 portal ids,
    // and a zero list limit.
    let no_items: &[rupirate_cashier::PaddleSubscriptionItem] = &[];
    assert!(client
        .create_subscription_charge(
            "sub_1",
            no_items,
            rupirate_cashier::PaddleEffectiveFrom::Immediately,
        )
        .await
        .is_err());
    let many_ids = ["sub_1"; 26];
    assert!(client
        .create_portal_session("ctm_1", &many_ids)
        .await
        .is_err());
    assert!(client.list_transactions("ctm_1", 0).await.is_err());
}
