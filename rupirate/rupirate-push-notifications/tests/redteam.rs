use std::sync::Arc;

use base64::Engine;
use rupirate_push_notifications::{
    ApnsProvider, DeviceToken, FcmProvider, Push, PushConfig, PushError, PushFake, PushMessage,
    PushTarget, VapidKeys, WebPushProvider, WebPushSubscription,
};

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn public_key() -> String {
    VapidKeys::generate().unwrap().public_key().to_string()
}

#[test]
fn subscription_endpoints_are_policed_as_ssrf() {
    for refused in [
        "http://push.example.com/sub",
        "https://127.0.0.1/sub",
        "https://10.0.0.5/sub",
        "https://192.168.1.1/sub",
        "https://169.254.169.254/latest/meta-data",
        "https://[::1]/sub",
        "https://localhost/sub",
        "https://intranet/sub",
        "https://service.internal/sub",
        "https://user:pass@push.example.com/sub",
        "https://push.example.com/sub#frag",
    ] {
        let result = WebPushSubscription::new(refused, public_key(), b64(&[1u8; 16]));
        assert!(result.is_err(), "accepted endpoint {refused}");
        let error = result.unwrap_err().to_string();
        assert!(!error.contains("pass"), "error leaked credentials: {error}");
    }
}

#[tokio::test]
async fn allowed_hosts_restricts_push_services() {
    let fake = Arc::new(PushFake::new());
    let driver = WebPushProvider::new(VapidKeys::generate().unwrap(), "mailto:push@example.com")
        .unwrap()
        .with_allowed_hosts(vec!["fcm.googleapis.com".to_string()])
        .with_transport(fake.clone());
    let push = Push::new().with_provider(Arc::new(driver));
    let subscription = WebPushSubscription::new(
        "https://evil.example.com/sub",
        public_key(),
        b64(&[1u8; 16]),
    )
    .unwrap();
    let error = push
        .send(
            &PushTarget::webpush(subscription),
            &PushMessage::alert("Hi", "There"),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, PushError::InvalidMessage(_)), "{error:?}");
    assert_eq!(
        fake.sent_count(),
        0,
        "nothing may be sent to a refused host"
    );
}

#[test]
fn malformed_tokens_are_refused_without_echo() {
    for refused in [
        "",
        "short",
        "has spaces in it........",
        "line\nbreak-token-123456",
    ] {
        let error = DeviceToken::new(refused).unwrap_err();
        assert!(
            !error.to_string().contains(refused) || refused.is_empty(),
            "error echoed the token"
        );
    }
    let token = DeviceToken::new("fcm-token-abcdefghijklmnopqrstuvwxyz").unwrap();
    let debug = format!("{token:?}");
    assert!(!debug.contains("abcdefghijklmnopqrstuvwxyz"), "{debug}");
}

#[tokio::test]
async fn apns_refuses_non_hex_tokens_before_sending() {
    let fake = Arc::new(PushFake::new());
    let rng = ring::rand::SystemRandom::new();
    let document = ring::signature::EcdsaKeyPair::generate_pkcs8(
        &ring::signature::ECDSA_P256_SHA256_FIXED_SIGNING,
        &rng,
    )
    .unwrap();
    let driver = ApnsProvider::new(
        b64(document.as_ref()),
        "ABC123DEFG",
        "TEAM123456",
        "com.example.app",
    )
    .unwrap()
    .with_transport(fake.clone());
    let push = Push::new().with_provider(Arc::new(driver));
    // An FCM-shaped token in the APNs list.
    let target = PushTarget::apns("fcm-token:with-colons-and-dashes-123456").unwrap();
    let error = push
        .send(&target, &PushMessage::alert("Hi", "There"))
        .await
        .unwrap_err();
    assert!(matches!(error, PushError::InvalidMessage(_)), "{error:?}");
    assert_eq!(fake.sent_count(), 0);
}

#[test]
fn message_validation_refuses_reserved_and_oversized() {
    let cases = [
        PushMessage::alert("Hi", "There").data("aps", "x"),
        PushMessage::alert("Hi", "There").data("google.sent_time", "1"),
        PushMessage::new().silent(true).title("Hi"),
        PushMessage::new(),
        PushMessage::alert("Hi", "bad\nbody"),
        PushMessage::alert("x".repeat(300), "There"),
        PushMessage::alert("Hi", "There").ttl_seconds(29 * 24 * 3600),
        PushMessage::alert("Hi", "There").collapse_id("has spaces"),
        PushMessage::alert("Hi", "There").image_url("http://example.com/x.png"),
    ];
    for message in cases {
        assert!(message.validate().is_err(), "accepted {message:?}");
    }
}

#[tokio::test]
async fn payload_caps_fail_before_sending() {
    // A message inside the field limits but over FCM's 4 KiB cap.
    let mut message = PushMessage::alert("Hi", "There");
    for index in 0..8 {
        message = message.data(format!("key_{index}"), "x".repeat(600));
    }
    assert!(message.validate().is_ok());

    let fake = Arc::new(PushFake::new());
    let keys = VapidKeys::generate().unwrap();
    let driver = WebPushProvider::new(keys, "mailto:push@example.com")
        .unwrap()
        .with_transport(fake.clone());
    let push = Push::new().with_provider(Arc::new(driver));
    let subscription = WebPushSubscription::new(
        "https://push.example.com/sub",
        public_key(),
        b64(&[1u8; 16]),
    )
    .unwrap();
    let error = push
        .send(&PushTarget::webpush(subscription), &message)
        .await
        .unwrap_err();
    assert!(matches!(error, PushError::InvalidMessage(_)), "{error:?}");
    assert_eq!(fake.sent_count(), 0);
}

#[tokio::test]
async fn provider_errors_never_echo_secrets_or_payloads() {
    // FCM token exchange refused, with a body that echoes junk.
    let fake = Arc::new(PushFake::new());
    fake.queue_json(
        400,
        r#"{"error":"invalid_grant","error_description":"token ya29.secret and payload Invoice paid"}"#,
    );
    let mut rng = getrandom::SysRng;
    let key = rsa::PrivateKey::new(&mut rng, 1024).unwrap();
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    let pem = key.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
    let driver = FcmProvider::new(
        "demo-project",
        "firebase-adminsdk@demo-project.iam.gserviceaccount.com",
        pem,
    )
    .unwrap()
    .with_transport(fake);
    let push = Push::new().with_provider(Arc::new(driver));
    let target = PushTarget::fcm("fcm-token-abcdefghijklmnopqrstuvwxyz").unwrap();
    let error = push
        .send(&target, &PushMessage::alert("Invoice paid", "Secret body"))
        .await
        .unwrap_err();
    assert!(
        matches!(error, PushError::Authentication { .. }),
        "{error:?}"
    );
    let text = error.to_string();
    assert!(!text.contains("ya29.secret"), "{text}");
    assert!(!text.contains("Invoice paid"), "{text}");
    assert!(!text.contains("abcdefghijklmnopqrstuvwxyz"), "{text}");
}

#[tokio::test]
async fn gone_and_unavailable_map_for_pruning_and_retry() {
    // APNs 410 is Gone; 429 with Retry-After is Unavailable.
    let rng = ring::rand::SystemRandom::new();
    let document = ring::signature::EcdsaKeyPair::generate_pkcs8(
        &ring::signature::ECDSA_P256_SHA256_FIXED_SIGNING,
        &rng,
    )
    .unwrap();
    let fake = Arc::new(PushFake::new());
    fake.queue_json(410, r#"{"reason":"Unregistered"}"#);
    fake.queue_with_headers(
        429,
        vec![("retry-after".to_string(), "120".to_string())],
        r#"{"reason":"TooManyRequests"}"#,
    );
    let driver = ApnsProvider::new(
        b64(document.as_ref()),
        "ABC123DEFG",
        "TEAM123456",
        "com.example.app",
    )
    .unwrap()
    .with_transport(fake);
    let push = Push::new().with_provider(Arc::new(driver));
    let target = PushTarget::apns("a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4").unwrap();
    let message = PushMessage::alert("Hi", "There");

    let error = push.send(&target, &message).await.unwrap_err();
    assert!(error.should_prune(), "{error:?}");
    assert_eq!(error.status(), 422);

    let error = push.send(&target, &message).await.unwrap_err();
    assert!(error.is_retryable(), "{error:?}");
    assert_eq!(error.status(), 429);
    assert!(error.to_string().contains("120"), "{error}");
}

#[test]
fn half_configured_providers_fail_with_the_setting_named() {
    let config = PushConfig {
        fcm_service_account_json: String::new(),
        fcm_project_id: "demo".to_string(),
        fcm_client_email: String::new(),
        fcm_private_key: String::new(),
        apns_private_key: String::new(),
        apns_key_id: String::new(),
        apns_team_id: String::new(),
        apns_bundle_id: String::new(),
        apns_environment: "production".to_string(),
        vapid_private_key: String::new(),
        vapid_public_key: String::new(),
        vapid_subject: String::new(),
        webpush_allowed_hosts: String::new(),
        timeout_seconds: 10,
    };
    let error = config.push().unwrap_err();
    assert!(
        error.to_string().contains("PUSH_FCM_CLIENT_EMAIL"),
        "{error}"
    );
}

#[test]
fn vapid_key_mismatch_is_refused() {
    let one = VapidKeys::generate().unwrap();
    let two = VapidKeys::generate().unwrap();
    let error = VapidKeys::from_parts(one.private_key().expose(), two.public_key()).unwrap_err();
    assert!(matches!(error, PushError::Configuration(_)), "{error:?}");
    assert!(!error.to_string().contains(one.private_key().expose()));
}

#[tokio::test]
async fn unconfigured_provider_is_an_error_not_a_skip() {
    let push = Push::new();
    let target = PushTarget::fcm("fcm-token-abcdefghijklmnopqrstuvwxyz").unwrap();
    let error = push
        .send(&target, &PushMessage::alert("Hi", "There"))
        .await
        .unwrap_err();
    assert!(
        matches!(error, PushError::ProviderNotConfigured { .. }),
        "{error:?}"
    );
}

#[test]
fn credentials_stay_out_of_debug_output() {
    let keys = VapidKeys::generate().unwrap();
    let debug = format!("{keys:?}");
    assert!(!debug.contains(keys.private_key().expose()), "{debug}");
    let subscription = WebPushSubscription::new(
        "https://push.example.com/subscriptions/secret-capability",
        keys.public_key(),
        b64(&[3u8; 16]),
    )
    .unwrap();
    let debug = format!("{subscription:?}");
    assert!(!debug.contains("secret-capability"), "{debug}");
}
