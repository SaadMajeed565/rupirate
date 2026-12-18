use std::sync::Arc;

use base64::Engine;
use rupirate_push_notifications::{
    ApnsEnvironment, ApnsProvider, FcmProvider, Priority, ProviderKind, Push, PushFake,
    PushMessage, PushProviderFake, PushTarget, Subscriptions, VapidKeys, WebPushProvider,
    WebPushSubscription,
};

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn rsa_private_pem() -> String {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    // Deterministic-ish test key generation is slow at 2048 bits in
    // debug builds; 1024 is enough to prove the signing shape and
    // is never used outside this test.
    let mut rng = getrandom::SysRng;
    let key = rsa::PrivateKey::new(&mut rng, 1024).unwrap();
    key.to_pkcs8_pem(LineEnding::LF).unwrap().to_string()
}

fn ec_private_pem() -> String {
    let rng = ring::rand::SystemRandom::new();
    let document = ring::signature::EcdsaKeyPair::generate_pkcs8(
        &ring::signature::ECDSA_P256_SHA256_FIXED_SIGNING,
        &rng,
    )
    .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD.encode(document.as_ref());
    let mut pem = String::from("-----BEGIN PRIVATE KEY-----\n");
    for chunk in encoded.as_bytes().chunks(64) {
        pem.push_str(std::str::from_utf8(chunk).unwrap());
        pem.push('\n');
    }
    pem.push_str("-----END PRIVATE KEY-----\n");
    pem
}

fn subscription() -> WebPushSubscription {
    // A real P-256 public point from a generated key pair.
    let keys = VapidKeys::generate().unwrap();
    WebPushSubscription::new(
        "https://push.example.com/subscriptions/abc123",
        keys.public_key(),
        b64(&[7u8; 16]),
    )
    .unwrap()
}

#[tokio::test]
async fn fcm_exchanges_token_once_and_sends() {
    let fake = Arc::new(PushFake::new());
    fake.queue_json(
        200,
        r#"{"access_token":"ya29.test-token","expires_in":3600,"token_type":"Bearer"}"#,
    );
    fake.queue_json(200, r#"{"name":"projects/demo/messages/123"}"#);
    fake.queue_json(200, r#"{"name":"projects/demo/messages/124"}"#);
    let driver = FcmProvider::new(
        "demo-project",
        "firebase-adminsdk@demo-project.iam.gserviceaccount.com",
        rsa_private_pem(),
    )
    .unwrap()
    .with_transport(fake.clone());
    let push = Push::new().with_provider(Arc::new(driver));
    let target = PushTarget::fcm("fcm-token-abcdefghijklmnopqrstuvwxyz").unwrap();
    let message = PushMessage::alert("Invoice paid", "Your invoice is paid.")
        .data("invoice_id", "42")
        .priority(Priority::High)
        .ttl_seconds(3600)
        .collapse_id("invoice-42");

    let receipt = push.send(&target, &message).await.unwrap();
    assert_eq!(
        receipt.message_id.as_deref(),
        Some("projects/demo/messages/123")
    );
    push.send(&target, &message).await.unwrap();

    let sent = fake.sent();
    assert_eq!(sent.len(), 3, "token exchange plus two sends");
    assert_eq!(sent[0].url(), "https://oauth2.googleapis.com/token");
    let form = String::from_utf8_lossy(sent[0].body()).into_owned();
    assert!(form.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer"));
    // The assertion is a three-part RS256 JWT.
    let assertion = form.split("assertion=").nth(1).unwrap();
    assert_eq!(assertion.matches('.').count(), 2);
    assert_eq!(
        sent[1].url(),
        "https://fcm.googleapis.com/v1/projects/demo-project/messages:send"
    );
    assert_eq!(
        sent[1].header("authorization"),
        Some("Bearer ya29.test-token")
    );
    let payload: serde_json::Value = serde_json::from_slice(sent[1].body()).unwrap();
    assert_eq!(payload["message"]["notification"]["title"], "Invoice paid");
    assert_eq!(payload["message"]["data"]["invoice_id"], "42");
    assert_eq!(payload["message"]["android"]["priority"], "HIGH");
    assert_eq!(payload["message"]["android"]["ttl"], "3600s");
    assert_eq!(payload["message"]["android"]["collapse_key"], "invoice-42");
}

#[tokio::test]
async fn apns_sends_with_topic_and_priority() {
    let fake = Arc::new(PushFake::new());
    fake.queue_with_headers(
        200,
        vec![("apns-id".to_string(), "apns-message-1".to_string())],
        "",
    );
    let driver = ApnsProvider::new(
        ec_private_pem(),
        "ABC123DEFG",
        "TEAM123456",
        "com.example.app",
    )
    .unwrap()
    .with_environment(ApnsEnvironment::Sandbox)
    .with_transport(fake.clone());
    let push = Push::new().with_provider(Arc::new(driver));
    let target = PushTarget::apns("a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4").unwrap();
    let message = PushMessage::alert("Invoice paid", "Your invoice is paid.")
        .badge(3)
        .sound("default")
        .data("invoice_id", "42")
        .collapse_id("invoice-42");
    let receipt = push.send(&target, &message).await.unwrap();
    assert_eq!(receipt.message_id.as_deref(), Some("apns-message-1"));

    let sent = fake.sent();
    assert_eq!(
        sent[0].url(),
        "https://api.sandbox.push.apple.com/3/device/a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4"
    );
    assert_eq!(sent[0].header("apns-topic"), Some("com.example.app"));
    assert_eq!(sent[0].header("apns-push-type"), Some("alert"));
    assert_eq!(sent[0].header("apns-priority"), Some("10"));
    assert_eq!(sent[0].header("apns-collapse-id"), Some("invoice-42"));
    let authorization = sent[0].header("authorization").unwrap();
    assert!(authorization.starts_with("bearer "));
    assert_eq!(authorization.matches('.').count(), 2);
    let payload: serde_json::Value = serde_json::from_slice(sent[0].body()).unwrap();
    assert_eq!(payload["aps"]["alert"]["title"], "Invoice paid");
    assert_eq!(payload["aps"]["badge"], 3);
    assert_eq!(payload["invoice_id"], "42");
}

#[tokio::test]
async fn apns_refreshes_expired_provider_token_once() {
    let fake = Arc::new(PushFake::new());
    fake.queue_json(403, r#"{"reason":"ExpiredProviderToken"}"#);
    fake.queue_json(200, "");
    let driver = ApnsProvider::new(
        ec_private_pem(),
        "ABC123DEFG",
        "TEAM123456",
        "com.example.app",
    )
    .unwrap()
    .with_transport(fake.clone());
    let push = Push::new().with_provider(Arc::new(driver));
    let target = PushTarget::apns("a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4").unwrap();
    push.send(&target, &PushMessage::alert("Hi", "There"))
        .await
        .unwrap();
    assert_eq!(fake.sent_count(), 2);
}

#[tokio::test]
async fn webpush_encrypts_and_signs_vapid() {
    let fake = Arc::new(PushFake::new());
    fake.queue_json(201, "");
    let keys = VapidKeys::generate().unwrap();
    let public = keys.public_key().to_string();
    let driver = WebPushProvider::new(keys, "mailto:push@example.com")
        .unwrap()
        .with_transport(fake.clone());
    let push = Push::new().with_provider(Arc::new(driver));
    let target = PushTarget::webpush(subscription());
    let message = PushMessage::alert("Invoice paid", "Your invoice is paid.")
        .data("invoice_id", "42")
        .ttl_seconds(3600)
        .priority(Priority::High)
        .collapse_id("invoice-42");
    push.send(&target, &message).await.unwrap();

    let sent = fake.sent();
    assert_eq!(
        sent[0].url(),
        "https://push.example.com/subscriptions/abc123"
    );
    assert_eq!(sent[0].header("content-encoding"), Some("aes128gcm"));
    assert_eq!(sent[0].header("ttl"), Some("3600"));
    assert_eq!(sent[0].header("urgency"), Some("high"));
    assert_eq!(sent[0].header("topic"), Some("invoice-42"));
    let authorization = sent[0].header("authorization").unwrap();
    assert!(authorization.starts_with("vapid t="));
    assert!(authorization.contains(&format!("k={public}")));
    // The VAPID JWT claims bind the audience to the push origin.
    let token = authorization
        .strip_prefix("vapid t=")
        .unwrap()
        .split(',')
        .next()
        .unwrap();
    let claims_part = token.split('.').nth(1).unwrap();
    let claims: serde_json::Value = serde_json::from_slice(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(claims_part)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(claims["aud"], "https://push.example.com");
    assert_eq!(claims["sub"], "mailto:push@example.com");

    // aes128gcm body: salt(16) | record size(4) | key length(1) |
    // server public key(65) | ciphertext(plaintext + delimiter + tag).
    let body = sent[0].body();
    assert_eq!(
        u32::from_be_bytes([body[16], body[17], body[18], body[19]]),
        4096
    );
    assert_eq!(body[20], 65);
    assert_eq!(body[21], 0x04);
    let plaintext_len = serde_json::json!({
        "title": "Invoice paid",
        "body": "Your invoice is paid.",
        "data": { "invoice_id": "42" }
    })
    .to_string()
    .len();
    assert_eq!(body.len(), 16 + 4 + 1 + 65 + plaintext_len + 1 + 16);
    // The plaintext does not appear in the body.
    assert!(!String::from_utf8_lossy(body).contains("Invoice paid"));
}

#[tokio::test]
async fn subscriptions_deliver_and_prune_dead_targets() {
    let gone = Arc::new(PushProviderFake::new(ProviderKind::Fcm));
    gone.fail_with(rupirate_push_notifications::PushError::Gone {
        provider: ProviderKind::Fcm,
        reason: "UNREGISTERED".to_string(),
    });
    let push = Push::new().with_provider(gone);
    let subscriptions = Subscriptions::new();
    let target = PushTarget::fcm("fcm-token-abcdefghijklmnopqrstuvwxyz").unwrap();
    subscriptions.register("user-1", target.clone()).unwrap();
    // Registering the same target again dedupes.
    subscriptions.register("user-1", target).unwrap();
    assert_eq!(subscriptions.targets_for("user-1").len(), 1);

    let outcomes = subscriptions
        .deliver(&push, "user-1", &PushMessage::alert("Hi", "There"))
        .await
        .unwrap();
    assert_eq!(outcomes.len(), 1);
    assert!(outcomes[0].should_prune());
    assert_eq!(subscriptions.targets_for("user-1").len(), 0);
}

#[test]
fn vapid_keys_generate_and_round_trip() {
    let keys = VapidKeys::generate().unwrap();
    let loaded = VapidKeys::from_parts(keys.private_key().expose(), keys.public_key()).unwrap();
    assert_eq!(loaded.public_key(), keys.public_key());
    // The public key is a 65 byte uncompressed point.
    let public = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(keys.public_key())
        .unwrap();
    assert_eq!(public.len(), 65);
    assert_eq!(public[0], 0x04);
}

#[test]
fn subscription_parses_browser_json() {
    let keys = VapidKeys::generate().unwrap();
    let json = format!(
        r#"{{"endpoint":"https://push.example.com/sub/1","expirationTime":null,"keys":{{"p256dh":"{}","auth":"{}"}}}}"#,
        keys.public_key(),
        b64(&[9u8; 16])
    );
    let subscription = WebPushSubscription::from_json(&json).unwrap();
    assert_eq!(subscription.origin(), "https://push.example.com");
    assert_eq!(subscription.host(), "push.example.com");
}

#[test]
fn vapid_raw_scalar_keys_are_refused_honestly() {
    // A raw scalar carries no public key; the package refuses it
    // with the setting named instead of deriving one by hand.
    let error = VapidKeys::from_parts(b64(&[42u8; 32]), "").unwrap_err();
    assert!(
        error.to_string().contains("PUSH_VAPID_PRIVATE_KEY"),
        "{error}"
    );
}
