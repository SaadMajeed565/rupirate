#![cfg(feature = "stripe")]

use hmac::{Hmac, KeyInit, Mac};
use laravel::event;
use laravel::http::client::{self, Request};
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::Application;
use serde_json::{json, Value as Json};
use sha2::Sha256;

use rupirate_cashier::{
    Billable, Cashier, CashierServiceProvider, SubscriptionStatus, WebhookEvent, WebhookReceived,
};

/// Minimal test application: testing env + the cashier provider, with test
/// Stripe keys.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("STRIPE_SECRET", "sk_test_123"),
            ("STRIPE_WEBHOOK_SECRET", "whsec_test"),
            ("CASHIER_CURRENCY", "usd"),
        ])
        .with_providers(|providers| {
            providers.add(CashierServiceProvider);
        })
        .create()
}

fn subscription_json(status: &str, cancel_at_period_end: bool) -> Json {
    json!({
        "id": "sub_123",
        "customer": "cus_123",
        "status": status,
        "current_period_start": 1_700_000_000,
        "current_period_end": 4_102_444_800i64,
        "trial_start": null,
        "trial_end": null,
        "cancel_at_period_end": cancel_at_period_end,
        "canceled_at": null,
        "ended_at": null,
        "items": { "data": [{
            "id": "si_123",
            "price": { "id": "price_monthly", "unit_amount": 2000, "currency": "usd",
                       "recurring": { "interval": "month", "interval_count": 1 } },
            "quantity": 1,
        }]},
    })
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

struct User {
    stripe_id: Option<String>,
    email: String,
}

impl Billable for User {
    fn stripe_customer_id(&self) -> Option<&str> {
        self.stripe_id.as_deref()
    }

    fn billable_email(&self) -> Option<&str> {
        Some(&self.email)
    }

    fn billable_name(&self) -> Option<&str> {
        Some("Taylor")
    }
}

#[laravel::test(app = create)]
async fn cashier_service_is_registered(app: Application) {
    let cashier = app.resolve::<Cashier>().await;
    assert!(cashier.configured());
    assert_eq!(cashier.currency(), "usd");
}

#[laravel::test(app = create)]
async fn create_customer_and_subscribe(app: Application) {
    let _ = app;
    let http = client::fake()
        .with(
            "api.stripe.com/v1/customers",
            json!({ "id": "cus_123", "email": "taylor@example.com", "name": "Taylor", "created": 1_700_000_000 }),
        )
        .with("api.stripe.com/v1/subscriptions", subscription_json("active", false))
        .prevent_stray_requests();

    let cashier = Cashier::from_config(&rupirate_cashier::CashierConfig {
        secret_key: "sk_test_123".to_string(),
        webhook_secret: "whsec_test".to_string(),
        currency: "usd".to_string(),
        webhook_tolerance: 300,
        ..Default::default()
    });
    let customer = cashier
        .customers()
        .create_for(&User {
            stripe_id: None,
            email: "taylor@example.com".to_string(),
        })
        .await
        .unwrap();
    assert_eq!(customer.id, "cus_123");
    assert_eq!(customer.email.as_deref(), Some("taylor@example.com"));

    let subscription = cashier
        .subscriptions()
        .create("cus_123", "price_monthly")
        .await
        .unwrap();
    assert_eq!(subscription.id, "sub_123");
    assert_eq!(subscription.status, SubscriptionStatus::Active);
    assert!(subscription.active());
    assert!(subscription.has_price("price_monthly"));

    http.assert_sent(|request: &Request| {
        request.has_header("authorization", "Bearer sk_test_123")
            && request.has_header("stripe-version", rupirate_cashier::stripe::API_VERSION)
    });
    let creates: Vec<Request> = http
        .sent()
        .into_iter()
        .filter(|request| request.url().contains("/v1/customers"))
        .collect();
    assert_eq!(creates.len(), 1);
    assert_eq!(creates[0].data()["email"], json!("taylor@example.com"));
}

#[laravel::test(app = create)]
async fn cancel_resume_and_swap(app: Application) {
    let _ = app;
    let _http = client::fake()
        .with(
            "api.stripe.com/v1/subscriptions/sub_123",
            subscription_json("active", true),
        )
        .prevent_stray_requests();

    let cashier = Cashier::from_config(&rupirate_cashier::CashierConfig {
        secret_key: "sk_test_123".to_string(),
        webhook_secret: "whsec_test".to_string(),
        currency: "usd".to_string(),
        webhook_tolerance: 300,
        ..Default::default()
    });
    let cancelled = cashier
        .subscriptions()
        .cancel("sub_123", true)
        .await
        .unwrap();
    assert!(cancelled.on_grace_period());

    // The fake answers every call to the subscription with the same body, so
    // resume and swap assert on what was sent, not what came back.
    let http = client::fake()
        .with(
            "api.stripe.com/v1/subscriptions/sub_123",
            subscription_json("active", false),
        )
        .prevent_stray_requests();
    cashier.subscriptions().resume("sub_123").await.unwrap();
    let resumed: Vec<Request> = http
        .sent()
        .into_iter()
        .filter(|request| request.method().as_str() == "POST")
        .collect();
    assert_eq!(resumed[0].data()["cancel_at_period_end"], json!("false"));

    let subscription: rupirate_cashier::Subscription =
        serde_json::from_value(subscription_json("active", false)).unwrap();
    cashier
        .subscriptions()
        .swap_price(&subscription, "price_yearly")
        .await
        .unwrap();
    let swaps: Vec<Request> = http
        .sent()
        .into_iter()
        .filter(|request| request.method().as_str() == "POST")
        .collect();
    assert_eq!(swaps[1].data()["items[0][price]"], json!("price_yearly"));
    assert_eq!(swaps[1].data()["items[0][id]"], json!("si_123"));
}

#[laravel::test(app = create)]
async fn checkout_and_portal_sessions(app: Application) {
    let _ = app;
    let _http = client::fake()
        .with(
            "api.stripe.com/v1/checkout/sessions",
            json!({ "id": "cs_123", "url": "https://checkout.stripe.com/pay/cs_123",
                    "customer": "cus_123", "subscription": null, "mode": "subscription" }),
        )
        .with(
            "api.stripe.com/v1/billing_portal/sessions",
            json!({ "id": "bps_123", "url": "https://billing.stripe.com/session/bps_123", "customer": "cus_123" }),
        )
        .prevent_stray_requests();

    let cashier = Cashier::from_config(&rupirate_cashier::CashierConfig {
        secret_key: "sk_test_123".to_string(),
        webhook_secret: "whsec_test".to_string(),
        currency: "usd".to_string(),
        webhook_tolerance: 300,
        ..Default::default()
    });
    let session = cashier
        .checkout()
        .create(
            Some("cus_123"),
            "price_monthly",
            1,
            "https://example.com/success",
            "https://example.com/cancel",
        )
        .await
        .unwrap();
    assert_eq!(
        session.url.as_deref(),
        Some("https://checkout.stripe.com/pay/cs_123")
    );

    let portal = cashier
        .portal()
        .create("cus_123", "https://example.com/account")
        .await
        .unwrap();
    assert_eq!(portal.url, "https://billing.stripe.com/session/bps_123");
}

#[laravel::test(app = create)]
async fn invoices_list_for_a_customer(app: Application) {
    let _ = app;
    let _http = client::fake()
        .with(
            "api.stripe.com/v1/invoices*",
            json!({ "data": [
                { "id": "in_1", "customer": "cus_123", "status": "paid",
                  "amount_due": 2000, "amount_paid": 2000, "total": 2000,
                  "currency": "usd", "created": 1_700_000_000 },
                { "id": "in_2", "customer": "cus_123", "status": "open",
                  "amount_due": 2000, "amount_paid": 0, "total": 2000,
                  "currency": "usd", "created": 1_700_100_000 },
            ]}),
        )
        .prevent_stray_requests();

    let cashier = Cashier::from_config(&rupirate_cashier::CashierConfig {
        secret_key: "sk_test_123".to_string(),
        webhook_secret: "whsec_test".to_string(),
        currency: "usd".to_string(),
        webhook_tolerance: 300,
        ..Default::default()
    });
    let invoices = cashier.invoices().list("cus_123", 10).await.unwrap();
    assert_eq!(invoices.len(), 2);
    assert!(invoices[0].paid());
    assert!(invoices[1].open());
    assert_eq!(invoices[0].total_major(), 20.0);
}

#[laravel::test(app = create)]
async fn stripe_errors_surface_their_message(app: Application) {
    let _ = app;
    let _http = client::fake()
        .with(
            "api.stripe.com/v1/customers",
            client::response().status(402).json(
                json!({ "error": { "type": "card_error", "message": "Your card was declined." } }),
            ),
        )
        .prevent_stray_requests();

    let cashier = Cashier::from_config(&rupirate_cashier::CashierConfig {
        secret_key: "sk_test_123".to_string(),
        webhook_secret: "whsec_test".to_string(),
        currency: "usd".to_string(),
        webhook_tolerance: 300,
        ..Default::default()
    });
    let error = cashier
        .customers()
        .create("taylor@example.com", None)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Your card was declined."));
}

#[laravel::test(app = create)]
async fn webhook_route_verifies_dispatches_and_rejects(app: Application) {
    let events = event::fake();
    let payload = br#"{"id":"evt_test_replay","livemode":false,"type":"customer.subscription.deleted","data":{"object":{"id":"sub_123","customer":"cus_123","status":"canceled","current_period_start":1,"current_period_end":2,"items":{"data":[]}}}}"#;
    let signature = sign(payload);

    app.post("/stripe/webhook")
        .body(payload.to_vec())
        .header("content-type", "application/json")
        .header("Stripe-Signature", signature.clone())
        .await
        .assert_ok();

    events.assert_dispatched_times::<WebhookReceived>(1);
    let received = events.dispatched::<WebhookReceived>();
    assert!(matches!(
        received[0].event,
        WebhookEvent::SubscriptionDeleted(_)
    ));

    // Stripe retries must not dispatch the same verified event twice.
    app.post("/stripe/webhook")
        .body(payload.to_vec())
        .header("content-type", "application/json")
        .header("Stripe-Signature", signature)
        .await
        .assert_ok();
    events.assert_dispatched_times::<WebhookReceived>(1);

    // A forged signature is a 400 and dispatches nothing.
    app.post("/stripe/webhook")
        .body(payload.to_vec())
        .header("content-type", "application/json")
        .header("Stripe-Signature", "t=1,v1=00")
        .await
        .assert_status(400);
    events.assert_dispatched_times::<WebhookReceived>(1);
}

#[laravel::test(app = create)]
async fn cashier_info_command(app: Application) {
    app.command("cashier:info")
        .await
        .assert_successful()
        .assert_output_contains("Currency: usd")
        .assert_output_contains("Stripe key set: true")
        .assert_output_contains("Webhook endpoint: POST /stripe/webhook");
}

#[test]
fn stripe_client_debug_redacts_secret_key() {
    // QA Phase 4: Debug must never print the Stripe secret key.
    use rupirate_cashier::stripe::StripeClient;
    let client = StripeClient::new("sk_test_CANARY_SECRET_12345");
    let debug = format!("{client:?}");
    assert!(
        !debug.contains("sk_test_CANARY_SECRET_12345"),
        "StripeClient Debug leaked the secret key: {debug}"
    );
}

fn cashier() -> Cashier {
    Cashier::from_config(&rupirate_cashier::CashierConfig {
        secret_key: "sk_test_123".to_string(),
        webhook_secret: "whsec_test".to_string(),
        currency: "usd".to_string(),
        webhook_tolerance: 300,
        ..Default::default()
    })
}

#[laravel::test(app = create)]
async fn subscribe_with_trial_sends_trial_days(app: Application) {
    let _ = app;
    let http = client::fake()
        .with(
            "api.stripe.com/v1/subscriptions",
            subscription_json("trialing", false),
        )
        .prevent_stray_requests();

    let subscription = cashier()
        .subscriptions()
        .create_with_trial("cus_123", "price_monthly", 3, 14)
        .await
        .unwrap();
    assert!(subscription.on_trial());

    let creates: Vec<Request> = http.sent();
    assert_eq!(creates.len(), 1);
    assert_eq!(creates[0].data()["trial_period_days"], json!("14"));
    assert_eq!(creates[0].data()["items[0][quantity]"], json!("3"));
}

#[laravel::test(app = create)]
async fn set_quantity_sends_the_item_and_quantity(app: Application) {
    let _ = app;
    let http = client::fake()
        .with(
            "api.stripe.com/v1/subscriptions/sub_123",
            subscription_json("active", false),
        )
        .prevent_stray_requests();

    let subscription: rupirate_cashier::Subscription =
        serde_json::from_value(subscription_json("active", false)).unwrap();
    cashier()
        .subscriptions()
        .set_quantity(&subscription, 5)
        .await
        .unwrap();

    let posts: Vec<Request> = http
        .sent()
        .into_iter()
        .filter(|request| request.method().as_str() == "POST")
        .collect();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].data()["items[0][id]"], json!("si_123"));
    assert_eq!(posts[0].data()["items[0][quantity]"], json!("5"));
    assert_eq!(
        posts[0].data()["proration_behavior"],
        json!("create_prorations")
    );
}

#[laravel::test(app = create)]
async fn webhook_missing_body_and_signature_are_400(app: Application) {
    let events = event::fake();

    // No body at all.
    app.post("/stripe/webhook")
        .header("content-type", "application/json")
        .header("Stripe-Signature", "t=1,v1=00")
        .await
        .assert_status(400);

    // A body but no signature header.
    app.post("/stripe/webhook")
        .body(br#"{"id":"evt_1","type":"invoice.paid","data":{"object":{"id":"in_1"}}}"#.to_vec())
        .header("content-type", "application/json")
        .await
        .assert_status(400);

    events.assert_nothing_dispatched();
}

#[laravel::test(app = create)]
async fn webhook_unknown_event_type_dispatches_as_unknown(app: Application) {
    let events = event::fake();
    let payload = br#"{"id":"evt_unknown_type","livemode":false,"type":"payment_intent.succeeded","data":{"object":{"id":"pi_1"}}}"#;
    let signature = sign(payload);

    app.post("/stripe/webhook")
        .body(payload.to_vec())
        .header("content-type", "application/json")
        .header("Stripe-Signature", signature)
        .await
        .assert_ok();

    events.assert_dispatched_times::<WebhookReceived>(1);
    let received = events.dispatched::<WebhookReceived>();
    assert_eq!(received[0].event.kind(), "payment_intent.succeeded");
    assert!(matches!(received[0].event, WebhookEvent::Unknown { .. }));
    assert_eq!(received[0].id.as_deref(), Some("evt_unknown_type"));
}

#[laravel::test(app = create)]
async fn webhook_unknown_subscription_status_dispatches(app: Application) {
    // A status Stripe added after this crate was written must parse
    // (as Unknown) instead of 500ing the webhook for ~3 days.
    let events = event::fake();
    let payload = br#"{"id":"evt_unknown_status","livemode":false,"type":"customer.subscription.updated","data":{"object":{"id":"sub_123","customer":"cus_123","status":"paused_forever","current_period_start":1,"current_period_end":2,"items":{"data":[]}}}}"#;
    let signature = sign(payload);

    app.post("/stripe/webhook")
        .body(payload.to_vec())
        .header("content-type", "application/json")
        .header("Stripe-Signature", signature)
        .await
        .assert_ok();

    events.assert_dispatched_times::<WebhookReceived>(1);
    let received = events.dispatched::<WebhookReceived>();
    assert!(matches!(
        received[0].event,
        WebhookEvent::SubscriptionUpdated(ref sub)
            if sub.status == SubscriptionStatus::Unknown
    ));
}

#[laravel::test(app = create)]
async fn subscribed_and_subscription_for(app: Application) {
    let _ = app;
    let _http = client::fake()
        .with(
            "api.stripe.com/v1/subscriptions*",
            json!({ "data": [subscription_json("active", false)] }),
        )
        .prevent_stray_requests();

    let user = User {
        stripe_id: Some("cus_123".to_string()),
        email: "taylor@example.com".to_string(),
    };
    assert!(cashier()
        .subscriptions()
        .is_subscribed(&user)
        .await
        .unwrap());
    let subscription = cashier().subscriptions().for_billable(&user).await.unwrap();
    assert_eq!(subscription.map(|sub| sub.id), Some("sub_123".to_string()));

    // No Stripe customer id: not subscribed, no subscription.
    let guest = User {
        stripe_id: None,
        email: "guest@example.com".to_string(),
    };
    assert!(!cashier()
        .subscriptions()
        .is_subscribed(&guest)
        .await
        .unwrap());
    assert!(cashier()
        .subscriptions()
        .for_billable(&guest)
        .await
        .unwrap()
        .is_none());
}

#[laravel::test(app = create)]
async fn subscribed_is_false_when_nothing_is_current(app: Application) {
    let _ = app;
    let _http = client::fake()
        .with(
            "api.stripe.com/v1/subscriptions*",
            json!({ "data": [subscription_json("canceled", false)] }),
        )
        .prevent_stray_requests();

    let user = User {
        stripe_id: Some("cus_123".to_string()),
        email: "taylor@example.com".to_string(),
    };
    assert!(!cashier()
        .subscriptions()
        .is_subscribed(&user)
        .await
        .unwrap());
    assert!(cashier()
        .subscriptions()
        .for_billable(&user)
        .await
        .unwrap()
        .is_none());
}

#[laravel::test(app = create)]
async fn update_customer_and_get_invoice_wrappers(app: Application) {
    let _ = app;
    let http = client::fake()
        .with(
            "api.stripe.com/v1/customers/cus_123",
            json!({ "id": "cus_123", "email": "new@example.com", "created": 1_700_000_000 }),
        )
        .with(
            "api.stripe.com/v1/invoices/in_1",
            json!({ "id": "in_1", "customer": "cus_123", "status": "paid",
                    "amount_due": 2000, "amount_paid": 2000, "total": 2000,
                    "currency": "usd", "created": 1_700_000_000 }),
        )
        .prevent_stray_requests();

    let updated = cashier()
        .customers()
        .update("cus_123", Some("new@example.com"), None)
        .await
        .unwrap();
    assert_eq!(updated.email.as_deref(), Some("new@example.com"));

    let invoice = cashier().invoices().get("in_1").await.unwrap();
    assert!(invoice.paid());
    assert_eq!(invoice.total_major(), 20.0);

    let _ = http;
}

#[laravel::test(app = create)]
async fn checkout_payment_uses_payment_mode(app: Application) {
    let _ = app;
    let http = client::fake()
        .with(
            "api.stripe.com/v1/checkout/sessions",
            json!({ "id": "cs_123", "url": "https://checkout.stripe.com/pay/cs_123",
                    "customer": "cus_123", "subscription": null, "mode": "payment" }),
        )
        .prevent_stray_requests();

    let session = cashier()
        .checkout()
        .create_payment(
            Some("cus_123"),
            "price_once",
            1,
            "https://example.com/success",
            "https://example.com/cancel",
        )
        .await
        .unwrap();
    assert_eq!(session.mode, "payment");

    let posts: Vec<Request> = http.sent();
    assert_eq!(posts[0].data()["mode"], json!("payment"));
}

#[laravel::test(app = create)]
async fn checkout_with_options_sends_promotion_codes(app: Application) {
    let _ = app;
    let http = client::fake()
        .with(
            "api.stripe.com/v1/checkout/sessions",
            json!({ "id": "cs_123", "url": "https://checkout.stripe.com/pay/cs_123",
                    "customer": "cus_123", "subscription": null, "mode": "subscription" }),
        )
        .prevent_stray_requests();

    cashier()
        .checkout()
        .create_with_options(
            Some("cus_123"),
            "price_monthly",
            1,
            "https://example.com/success",
            "https://example.com/cancel",
            rupirate_cashier::CheckoutOptions {
                mode: rupirate_cashier::CheckoutMode::Subscription,
                allow_promotion_codes: true,
            },
        )
        .await
        .unwrap();

    let posts: Vec<Request> = http.sent();
    assert_eq!(posts[0].data()["allow_promotion_codes"], json!("true"));
}

#[laravel::test(app = create)]
async fn mutating_calls_send_an_idempotency_key(app: Application) {
    let _ = app;
    let http = client::fake()
        .with(
            "api.stripe.com/v1/customers",
            json!({ "id": "cus_123", "email": "taylor@example.com", "created": 1_700_000_000 }),
        )
        .prevent_stray_requests();

    cashier()
        .customers()
        .create("taylor@example.com", None)
        .await
        .unwrap();
    cashier()
        .customers()
        .create("taylor@example.com", None)
        .await
        .unwrap();

    let posts: Vec<Request> = http.sent();
    assert_eq!(posts.len(), 2);
    let first = posts[0].header("Idempotency-Key").expect("a key is sent");
    let second = posts[1].header("Idempotency-Key").expect("a key is sent");
    assert_eq!(first.len(), 32, "16 random bytes as hex");
    assert_ne!(first, second, "each call gets a fresh key by default");

    // A client built with a fixed key reuses it on every call, so an
    // app-level retry carries the same key.
    let keyed = Cashier::from_config(&rupirate_cashier::CashierConfig {
        secret_key: "sk_test_123".to_string(),
        webhook_secret: "whsec_test".to_string(),
        currency: "usd".to_string(),
        webhook_tolerance: 300,
        ..Default::default()
    })
    .with_idempotency_key("order_42_subscribe");
    keyed
        .customers()
        .create("taylor@example.com", None)
        .await
        .unwrap();
    keyed
        .customers()
        .create("taylor@example.com", None)
        .await
        .unwrap();
    let posts: Vec<Request> = http.sent();
    assert_eq!(
        posts[2].header("Idempotency-Key"),
        Some("order_42_subscribe")
    );
    assert_eq!(
        posts[3].header("Idempotency-Key"),
        Some("order_42_subscribe")
    );
}

#[laravel::test(app = create)]
async fn negative_quantity_is_rejected_before_any_http_call(app: Application) {
    let _ = app;
    // No fake route is registered and stray requests are prevented: if
    // the client tried to send the call, the fake would fail the test.
    let _http = client::fake().prevent_stray_requests();

    let error = cashier()
        .subscriptions()
        .create_with_trial("cus_123", "price_monthly", -2, 14)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("must not be negative"));
}

#[laravel::test(app = create)]
async fn stripe_ids_are_percent_encoded_in_urls(app: Application) {
    let _ = app;
    let http = client::fake()
        .with(
            "api.stripe.com/v1/customers/*",
            json!({ "id": "cus_1", "created": 1_700_000_000 }),
        )
        .prevent_stray_requests();

    cashier().customers().get("cus_1/2?x=1&y=2").await.unwrap();

    let gets: Vec<Request> = http.sent();
    assert_eq!(gets.len(), 1);
    assert!(
        gets[0].url().contains("cus_1%2F2%3Fx%3D1%26y%3D2"),
        "the id must not break out of its path segment: {}",
        gets[0].url()
    );
}

#[laravel::test(app = create)]
async fn cashier_info_shows_the_dedup_store(app: Application) {
    app.command("cashier:info")
        .await
        .assert_successful()
        .assert_output_contains("Webhook dedup store: memory");
}
