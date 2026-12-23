//! Request-based webhook helpers: a handler hands the framework
//! `Request` over and the package reads the exact raw body and
//! the signature header itself. These tests build framework
//! requests the way a handler receives one (body not read yet,
//! as in middleware) and prove the signature is checked over
//! the exact bytes that arrived, never a re-serialized body.

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn hmac_hex(secret: &str, signed: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(signed);
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A framework request carrying `body` and `headers`, with the
/// body not read yet. The helper under test must read it.
fn framework_request(body: &[u8], headers: &[(&str, &str)]) -> laravel::http::Request {
    let mut builder = laravel::axum::http::Request::builder()
        .method("POST")
        .uri("/webhook")
        .header("content-type", "application/json");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder
        .body(laravel::axum::body::Body::from(body.to_vec()))
        .unwrap();
    laravel::http::Request::from_http(request)
}

/// The same JSON, re-serialized: different spacing and key
/// order, so different bytes. A signature over the original
/// must not verify over this, and the reverse.
fn reserialized(body: &[u8]) -> Vec<u8> {
    let value: serde_json::Value = serde_json::from_slice(body).unwrap();
    let bytes = serde_json::to_vec(&value).unwrap();
    assert_ne!(bytes, body, "the fixture must change when re-serialized");
    bytes
}

#[cfg(feature = "stripe")]
mod stripe {
    use super::*;
    use laravel::Application;
    use rupirate_cashier::{verify_and_parse_request, Cashier, CashierServiceProvider};

    const SECRET: &str = "whsec_test";

    // Pretty-printed, keys out of alphabetical order, a number
    // with a trailing zero: re-serializing changes the bytes.
    const PAYLOAD: &[u8] = br#"{
  "type" : "payment_intent.succeeded",
  "livemode" : false,
  "id" : "evt_request_raw",
  "data" : { "object" : { "id" : "pi_1", "amount" : 1.50 } }
}"#;

    fn sign(payload: &[u8]) -> String {
        let timestamp = now();
        let mut signed = format!("{timestamp}.").into_bytes();
        signed.extend_from_slice(payload);
        format!("t={timestamp},v1={}", hmac_hex(SECRET, &signed))
    }

    fn create() -> Application {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([
                ("STRIPE_SECRET", "sk_test_123"),
                ("STRIPE_WEBHOOK_SECRET", SECRET),
                ("CASHIER_CURRENCY", "usd"),
            ])
            .with_providers(|providers| {
                providers.add(CashierServiceProvider);
            })
            .create()
    }

    #[tokio::test]
    async fn verify_and_parse_request_checks_the_exact_raw_bytes() {
        let signature = sign(PAYLOAD);
        let mut request = framework_request(PAYLOAD, &[("Stripe-Signature", &signature)]);
        let event = verify_and_parse_request(&mut request, SECRET, 300)
            .await
            .unwrap();
        assert_eq!(event.kind(), "payment_intent.succeeded");

        // The handler shape: the framework already read the body
        // before the helper runs. Still verifies.
        let mut request = framework_request(PAYLOAD, &[("Stripe-Signature", &signature)]);
        request.load_input().await.unwrap();
        assert!(verify_and_parse_request(&mut request, SECRET, 300)
            .await
            .is_ok());

        // The same signature over the re-serialized body fails:
        // verification runs over the bytes that arrived.
        let mut request =
            framework_request(&reserialized(PAYLOAD), &[("Stripe-Signature", &signature)]);
        assert!(verify_and_parse_request(&mut request, SECRET, 300)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn verify_and_parse_request_rejects_tampered_and_unsigned() {
        let signature = sign(PAYLOAD);

        let tampered = String::from_utf8(PAYLOAD.to_vec())
            .unwrap()
            .replace("pi_1", "pi_2")
            .into_bytes();
        let mut request = framework_request(&tampered, &[("Stripe-Signature", &signature)]);
        assert!(verify_and_parse_request(&mut request, SECRET, 300)
            .await
            .is_err());

        // No signature header at all.
        let mut request = framework_request(PAYLOAD, &[]);
        let error = verify_and_parse_request(&mut request, SECRET, 300)
            .await
            .unwrap_err();
        assert_eq!(error.status().as_u16(), 400);

        // A malformed signature header.
        let mut request = framework_request(PAYLOAD, &[("Stripe-Signature", "not-a-signature")]);
        assert!(verify_and_parse_request(&mut request, SECRET, 300)
            .await
            .is_err());
    }

    #[laravel::test(app = create)]
    async fn handle_request_verifies_dispatches_and_rejects(app: Application) {
        let cashier = app.resolve::<Cashier>().await;
        let signature = sign(PAYLOAD);

        let mut request = framework_request(PAYLOAD, &[("Stripe-Signature", &signature)]);
        let event = cashier
            .webhooks()
            .handle_request(&mut request)
            .await
            .unwrap();
        assert_eq!(event.kind(), "payment_intent.succeeded");

        // A forged signature is refused through the same path.
        let mut request = framework_request(PAYLOAD, &[("Stripe-Signature", "t=1,v1=00")]);
        assert!(cashier
            .webhooks()
            .handle_request(&mut request)
            .await
            .is_err());

        // And a missing header.
        let mut request = framework_request(PAYLOAD, &[]);
        assert!(cashier
            .webhooks()
            .handle_request(&mut request)
            .await
            .is_err());
    }
}

#[cfg(feature = "paddle")]
mod paddle {
    use super::*;
    use laravel::Application;
    use rupirate_cashier::{verify_and_parse_paddle_request, Cashier, CashierServiceProvider};

    const SECRET: &str = "pdl_ntfset_test";

    const PAYLOAD: &[u8] = br#"{
  "event_type" : "adjustment.created",
  "event_id" : "evt_request_raw_paddle",
  "data" : { "id" : "adj_1", "amount" : "1.50" }
}"#;

    fn sign(payload: &[u8]) -> String {
        let timestamp = now();
        let mut signed = format!("{timestamp}:").into_bytes();
        signed.extend_from_slice(payload);
        format!("ts={timestamp};h1={}", hmac_hex(SECRET, &signed))
    }

    fn create() -> Application {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([
                ("CASHIER_PROVIDER", "paddle"),
                ("PADDLE_API_KEY", "pdl_sdbx_apikey_test"),
                ("PADDLE_WEBHOOK_SECRET", SECRET),
                ("PADDLE_SANDBOX", "true"),
                ("PADDLE_WEBHOOK_TOLERANCE", "300"),
                ("CASHIER_CURRENCY", "usd"),
            ])
            .with_providers(|providers| {
                providers.add(CashierServiceProvider);
            })
            .create()
    }

    #[tokio::test]
    async fn verify_and_parse_paddle_request_checks_the_exact_raw_bytes() {
        let signature = sign(PAYLOAD);
        let mut request = framework_request(PAYLOAD, &[("Paddle-Signature", &signature)]);
        let event = verify_and_parse_paddle_request(&mut request, SECRET, 300)
            .await
            .unwrap();
        assert_eq!(event.kind(), "adjustment.created");

        let mut request =
            framework_request(&reserialized(PAYLOAD), &[("Paddle-Signature", &signature)]);
        assert!(verify_and_parse_paddle_request(&mut request, SECRET, 300)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn verify_and_parse_paddle_request_rejects_tampered_and_unsigned() {
        let signature = sign(PAYLOAD);

        let tampered = String::from_utf8(PAYLOAD.to_vec())
            .unwrap()
            .replace("adj_1", "adj_2")
            .into_bytes();
        let mut request = framework_request(&tampered, &[("Paddle-Signature", &signature)]);
        assert!(verify_and_parse_paddle_request(&mut request, SECRET, 300)
            .await
            .is_err());

        let mut request = framework_request(PAYLOAD, &[]);
        let error = verify_and_parse_paddle_request(&mut request, SECRET, 300)
            .await
            .unwrap_err();
        assert_eq!(error.status().as_u16(), 400);

        let mut request = framework_request(PAYLOAD, &[("Paddle-Signature", "not-a-signature")]);
        assert!(verify_and_parse_paddle_request(&mut request, SECRET, 300)
            .await
            .is_err());
    }

    #[laravel::test(app = create)]
    async fn handle_paddle_request_verifies_dispatches_and_rejects(app: Application) {
        let cashier = app.resolve::<Cashier>().await;
        let signature = sign(PAYLOAD);

        let mut request = framework_request(PAYLOAD, &[("Paddle-Signature", &signature)]);
        let event = cashier
            .webhooks()
            .handle_paddle_request(&mut request)
            .await
            .unwrap();
        assert_eq!(event.kind(), "adjustment.created");

        let mut request = framework_request(PAYLOAD, &[("Paddle-Signature", "ts=1;h1=00")]);
        assert!(cashier
            .webhooks()
            .handle_paddle_request(&mut request)
            .await
            .is_err());

        let mut request = framework_request(PAYLOAD, &[]);
        assert!(cashier
            .webhooks()
            .handle_paddle_request(&mut request)
            .await
            .is_err());
    }
}
