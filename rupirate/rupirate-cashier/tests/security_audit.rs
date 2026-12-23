//! Regression tests from the 2026-12-23 wild-attacker audit (group C).
#![cfg(feature = "stripe")]

use hmac::{Hmac, KeyInit, Mac};
use laravel::http::client;
use laravel::Application;
use serde_json::json;
use sha2::Sha256;

use rupirate_cashier::webhook::verify_signature;
use rupirate_cashier::{Cashier, CashierServiceProvider, WebhookEvent};

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("STRIPE_SECRET", "sk_test_123"),
            ("STRIPE_WEBHOOK_SECRET", "whsec_test_secret"),
        ])
        .with_providers(|providers| {
            providers.add(CashierServiceProvider);
        })
        .create()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn sign(payload: &[u8], timestamp: i64, secret: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{timestamp}.").as_bytes());
    mac.update(payload);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("t={timestamp},v1={hex}")
}

#[test]
fn weak_or_whitespace_webhook_secret_fails_closed() {
    let payload = b"{}";
    for secret in ["        ", "short", "a"] {
        let header = sign(payload, now(), secret);
        assert!(
            verify_signature(payload, &header, secret, 300).is_err(),
            "secret {secret:?} must not verify"
        );
    }
}

#[test]
fn huge_tolerance_does_not_make_replay_forever() {
    let payload = b"{}";
    let header = sign(payload, now() - 86_400, "whsec_test_secret");
    assert!(verify_signature(payload, &header, "whsec_test_secret", u64::MAX).is_err());
}

#[test]
fn signature_header_candidate_flood_is_refused() {
    let payload = b"{}";
    let good = sign(payload, now(), "whsec_test_secret");
    let flooded =
        format!("{},{}", "v1=".to_string() + &"00".repeat(32) + ",", good).replace(",t=", ",t=");
    // 101 candidates: the valid one last. Verification work must be bounded.
    let mut header = String::new();
    for _ in 0..100 {
        header.push_str(&format!("v1={},", "00".repeat(32)));
    }
    header.push_str(&good);
    let _ = flooded;
    assert!(verify_signature(payload, &header, "whsec_test_secret", 300).is_err());
}

#[test]
fn invoice_paid_event_with_unpaid_object_is_not_trusted() {
    let event = WebhookEvent::from_json(&json!({
        "type": "invoice.paid",
        "data": {"object": {
            "id": "in_1", "customer": "cus_1", "status": "open",
            "amount_due": 2000, "amount_paid": 0, "total": 2000, "currency": "usd"
        }}
    }))
    .unwrap();
    assert!(
        matches!(event, WebhookEvent::Unknown { .. }),
        "status/object mismatch must not arrive as InvoicePaid: {event:?}"
    );
}

#[test]
fn subscription_deleted_event_with_active_object_is_not_trusted() {
    let event = WebhookEvent::from_json(&json!({
        "type": "customer.subscription.deleted",
        "data": {"object": {
            "id": "sub_1", "customer": "cus_1", "status": "active",
            "current_period_start": 1, "current_period_end": 9999999999i64,
            "items": {"data": []}
        }}
    }))
    .unwrap();
    assert!(matches!(event, WebhookEvent::Unknown { .. }), "{event:?}");
}

#[test]
fn active_subscription_past_its_end_is_not_active() {
    let sub: rupirate_cashier::Subscription = serde_json::from_value(json!({
        "id": "sub_1", "customer": "cus_1", "status": "active",
        "current_period_start": 1, "current_period_end": 2,
        "ended_at": 2, "cancel_at_period_end": true,
        "items": {"data": []}
    }))
    .unwrap();
    assert!(!sub.active(), "ended subscription reported active");
    assert!(!sub.on_grace_period());
}

#[test]
fn completed_checkout_session_is_not_paid_until_payment_settles() {
    // checkout.session.completed fires for delayed payment
    // methods while payment_status is still unpaid.
    let event = WebhookEvent::from_json(&json!({
        "type": "checkout.session.completed",
        "data": {"object": {
            "id": "cs_1", "customer": "cus_1", "mode": "payment",
            "status": "complete", "payment_status": "unpaid",
            "amount_total": 2000, "currency": "usd"
        }}
    }))
    .unwrap();
    let WebhookEvent::CheckoutSessionCompleted(session) = event else {
        panic!("expected checkout session, got {event:?}");
    };
    assert!(!session.paid());
    assert_eq!(session.amount_total, Some(2000));
    assert_eq!(session.currency.as_deref(), Some("usd"));
}

#[laravel::test(app = create)]
async fn empty_ids_and_zero_quantity_never_reach_stripe(app: Application) {
    let _ = app;
    let http = client::fake()
        .with(
            "api.stripe.com/*",
            json!({"id": "cus_1", "customer": "cus_1", "url": "https://example.com"}),
        )
        .prevent_stray_requests();
    let cashier = Cashier::from_config(&rupirate_cashier::CashierConfig {
        provider: "stripe".to_string(),
        secret_key: "sk_test_123".to_string(),
        webhook_secret: "whsec_test_secret".to_string(),
        ..Default::default()
    });
    assert!(cashier.customers().get("").await.is_err());
    assert!(cashier.customers().get("..").await.is_err());
    assert!(cashier
        .customers()
        .update("", Some("victim@example.com"), None)
        .await
        .is_err());
    assert!(cashier
        .checkout()
        .create(
            Some("cus_1"),
            "price_1",
            0,
            "https://example.com/ok",
            "https://example.com/no"
        )
        .await
        .is_err());
    assert!(cashier
        .checkout()
        .create(
            Some("cus_1"),
            "price_1",
            1,
            "https://exa mple.com/ok",
            "https://example.com/no"
        )
        .await
        .is_err());
    assert!(cashier
        .portal()
        .create("cus_1", "javascript:alert(1)")
        .await
        .is_err());
    assert!(cashier.invoices().list("cus_1", u64::MAX).await.is_err());
    assert_eq!(http.sent().len(), 0, "invalid calls reached the provider");
}

#[cfg(feature = "paddle")]
mod paddle {
    use rupirate_cashier::paddle::PaddleWebhookEvent;
    use serde_json::json;

    #[test]
    fn paddle_huge_rfc3339_year_does_not_panic() {
        let event = PaddleWebhookEvent::from_json(&json!({
            "event_type": "subscription.activated",
            "data": {
                "id": "sub_1", "customer_id": "ctm_1", "status": "active",
                "current_billing_period": {
                    "starts_at": "9999999999999999-01-01T00:00:00Z",
                    "ends_at": "9999999999999999-02-31T00:00:00+999999999:00"
                },
                "items": []
            }
        }))
        .unwrap();
        if let PaddleWebhookEvent::SubscriptionActivated(sub) = event {
            assert_eq!(sub.current_period_start, 0);
            // Present-but-malformed period end maps to 1 (long
            // past), never 0/unknown, so it cannot grant access.
            assert_eq!(sub.current_period_end, 1);
        }
    }

    #[test]
    fn paddle_type_confused_amount_is_not_a_paid_zero() {
        for grand_total in [
            json!(2000),
            json!("20.00"),
            json!("99999999999999999999"),
            json!("-5"),
        ] {
            let event = PaddleWebhookEvent::from_json(&json!({
                "event_type": "transaction.paid",
                "data": {
                    "id": "txn_1", "status": "paid", "customer_id": "ctm_1",
                    "currency_code": "USD",
                    "details": {"totals": {"grand_total": grand_total, "tax": "0"}}
                }
            }))
            .unwrap();
            assert!(
                matches!(event, PaddleWebhookEvent::Unknown { .. }),
                "bad amount must not arrive as TransactionPaid: {event:?}"
            );
        }
    }

    #[test]
    fn paddle_bad_quantity_grants_no_seats() {
        for quantity in [json!(-5), json!("3"), json!(1.5), json!(0)] {
            let event = PaddleWebhookEvent::from_json(&json!({
                "event_type": "subscription.activated",
                "data": {
                    "id": "sub_1", "customer_id": "ctm_1", "status": "active",
                    "items": [{"quantity": quantity, "price": {"id": "pri_1",
                        "unit_price": {"amount": "2000", "currency_code": "USD"}}}]
                }
            }))
            .unwrap();
            if let PaddleWebhookEvent::SubscriptionActivated(sub) = event {
                assert_eq!(sub.items.data[0].quantity, 0, "quantity {quantity}");
            }
        }
    }

    #[test]
    fn paddle_paid_event_with_draft_object_is_not_trusted() {
        let event = PaddleWebhookEvent::from_json(&json!({
            "event_type": "transaction.paid",
            "data": {"id": "txn_1", "status": "draft", "customer_id": "ctm_1",
                     "details": {"totals": {"grand_total": "2000", "tax": "0"}}}
        }))
        .unwrap();
        assert!(
            matches!(event, PaddleWebhookEvent::Unknown { .. }),
            "{event:?}"
        );
    }
}
