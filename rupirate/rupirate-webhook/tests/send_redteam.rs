#![cfg(feature = "send")]

use std::sync::Arc;
use std::time::Duration;

use rupirate_webhook::send::{
    AttemptOutcome, DeliveryLog, DeliveryRecord, DestinationPolicy, InMemoryDeliveryLog,
    RetryPolicy, WebhookCall, WebhookFake, Webhooks,
};
use rupirate_webhook::{SigningSecret, WebhookError};

const SECRET: &str = "whsec_test_secret_123456";

fn webhooks(fake: Arc<WebhookFake>) -> Webhooks {
    Webhooks::new()
        .secret(SigningSecret::new(SECRET).unwrap())
        .sender(fake)
        .retry(RetryPolicy::none())
}

#[tokio::test]
async fn ssrf_destinations_are_refused_before_any_send() {
    let refused = [
        "https://127.0.0.1/hook",
        "https://2130706433/hook",
        "https://0x7f.0.0.1/hook",
        "https://0177.0.0.1/hook",
        "https://10.0.0.5/hook",
        "https://172.16.0.1/hook",
        "https://192.168.1.1/hook",
        "https://169.254.169.254/latest/meta-data",
        "https://[::1]/hook",
        "https://[::ffff:127.0.0.1]/hook",
        "https://[fe80::1]/hook",
        "https://[fd00::1]/hook",
        "https://[64:ff9b::a9fe:a9fe]/hook",
        "https://[2002:7f00:1::]/hook",
        "https://[2001::1]/hook",
        "https://metadata/hook",
        "https://printer.home.arpa/hook",
        "https://0.0.0.0/hook",
        "https://100.64.0.1/hook",
        "https://localhost/hook",
        "https://api.localhost/hook",
        "https://service.internal/hook",
        "http://hooks.example.com/hook",
        "ftp://hooks.example.com/hook",
        "https://user:pass@hooks.example.com/hook",
        "https://hooks.example.com/hook#fragment",
        "not a url",
    ];
    for url in refused {
        let fake = Arc::new(WebhookFake::new());
        let error = webhooks(fake.clone())
            .send(WebhookCall::raw(url, b"{}".to_vec()))
            .await
            .unwrap_err();
        assert!(
            matches!(error, WebhookError::DestinationRefused(_)),
            "{url} gave {error}"
        );
        assert_eq!(fake.sent_count(), 0, "{url} was sent");
        assert!(!error.to_string().contains("pass"), "{url} leaked");
    }
}

#[tokio::test]
async fn explicit_opt_ins_allow_local_development() {
    let fake = Arc::new(WebhookFake::new());
    let report = webhooks(fake)
        .destination_policy(DestinationPolicy::new().allow_http().allow_private())
        .send(WebhookCall::raw(
            "http://127.0.0.1:9000/hook",
            b"{}".to_vec(),
        ))
        .await
        .unwrap();
    assert_eq!(report.status, 200);
}

#[tokio::test]
async fn unsigned_and_weak_secret_calls_fail_closed() {
    assert!(SigningSecret::new("").is_err());
    assert!(SigningSecret::new("   ").is_err());
    assert!(SigningSecret::new("short").is_err());
    assert!(SigningSecret::new("x".repeat(513)).is_err());
    let fake = Arc::new(WebhookFake::new());
    let error = Webhooks::new()
        .sender(fake.clone())
        .send(WebhookCall::raw(
            "https://hooks.example.com/x",
            b"{}".to_vec(),
        ))
        .await
        .unwrap_err();
    assert!(matches!(error, WebhookError::Invalid(_)));
    assert_eq!(fake.sent_count(), 0);
}

#[tokio::test]
async fn header_injection_and_reserved_headers_are_refused() {
    for call in [
        WebhookCall::raw("https://hooks.example.com/x", b"{}".to_vec())
            .header("x-test", "ok\r\nx-injected: 1"),
        WebhookCall::raw("https://hooks.example.com/x", b"{}".to_vec())
            .header("x-webhook-signature", "t=1,v1=forged"),
        WebhookCall::raw("https://hooks.example.com/x", b"{}".to_vec())
            .header("host", "169.254.169.254"),
        WebhookCall::raw("https://hooks.example.com/x", b"{}".to_vec())
            .header("x-dup", "1")
            .header("X-Dup", "2"),
        WebhookCall::raw("https://hooks.example.com/x", b"{}".to_vec()).event("bad event\r\n"),
    ] {
        let fake = Arc::new(WebhookFake::new());
        assert!(webhooks(fake.clone()).send(call).await.is_err());
        assert_eq!(fake.sent_count(), 0);
    }
}

#[tokio::test]
async fn payload_and_policy_bounds_are_enforced() {
    let fake = Arc::new(WebhookFake::new());
    let big = vec![b'x'; 300 * 1024];
    assert!(webhooks(fake.clone())
        .send(WebhookCall::raw("https://hooks.example.com/x", big))
        .await
        .is_err());
    assert_eq!(fake.sent_count(), 0);

    let fake = Arc::new(WebhookFake::new());
    let error = webhooks(fake.clone())
        .retry(RetryPolicy::new().max_attempts(1000))
        .send(WebhookCall::raw(
            "https://hooks.example.com/x",
            b"{}".to_vec(),
        ))
        .await
        .unwrap_err();
    assert!(matches!(error, WebhookError::Invalid(_)));
    assert_eq!(fake.sent_count(), 0);

    let fake = Arc::new(WebhookFake::new());
    assert!(webhooks(fake)
        .send(
            WebhookCall::raw("https://hooks.example.com/x", b"{}".to_vec())
                .timeout(Duration::from_secs(3600))
        )
        .await
        .is_err());
}

#[tokio::test]
async fn secrets_and_url_tokens_never_appear_in_errors_or_debug() {
    let fake = Arc::new(WebhookFake::new());
    fake.queue([AttemptOutcome::status(500)]);
    let error = webhooks(fake)
        .send(WebhookCall::raw(
            "https://hooks.example.com/secret-path?token=query-secret",
            b"{}".to_vec(),
        ))
        .await
        .unwrap_err();
    let text = error.to_string();
    assert!(!text.contains(SECRET));
    assert!(!text.contains("secret-path"));
    assert!(!text.contains("query-secret"));
    assert!(text.contains("hooks.example.com"));

    let secret = SigningSecret::new(SECRET).unwrap();
    assert!(!format!("{secret:?}").contains(SECRET));
    let call =
        WebhookCall::raw("https://hooks.example.com/secret-path", b"{}".to_vec()).secret(secret);
    assert!(!format!("{call:?}").contains("secret-path"));
    assert!(!format!("{call:?}").contains(SECRET));
}

#[test]
fn delivery_log_growth_is_bounded_and_prunable() {
    let log = InMemoryDeliveryLog::new(3);
    for i in 0..10 {
        log.record(DeliveryRecord {
            id: format!("wh_{i}"),
            event: None,
            host: "hooks.example.com".to_owned(),
            attempt: 1,
            status: Some(200),
            delivered: true,
            finished_at: i,
        });
    }
    assert_eq!(log.len(), 3);
    assert_eq!(log.recent(10)[0].id, "wh_9");
    assert_eq!(log.prune_before(9), 2);
    assert_eq!(log.len(), 1);
}

#[tokio::test]
async fn private_opt_in_still_refuses_multicast_and_reserved() {
    for url in [
        "https://224.0.0.1/hook",
        "https://255.255.255.255/hook",
        "https://192.0.2.1/hook",
        "https://[ff02::1]/hook",
    ] {
        let fake = Arc::new(WebhookFake::new());
        let error = webhooks(fake.clone())
            .destination_policy(DestinationPolicy::new().allow_private())
            .send(WebhookCall::raw(url, b"{}".to_vec()))
            .await
            .unwrap_err();
        assert!(
            matches!(error, WebhookError::DestinationRefused(_)),
            "{url}"
        );
        assert_eq!(fake.sent_count(), 0);
    }
}

#[tokio::test]
async fn non_json_raw_payload_and_non_ascii_header_are_refused() {
    let fake = Arc::new(WebhookFake::new());
    assert!(webhooks(fake.clone())
        .send(WebhookCall::raw(
            "https://hooks.example.com/x",
            b"not json".to_vec()
        ))
        .await
        .is_err());
    assert!(webhooks(fake.clone())
        .send(
            WebhookCall::raw("https://hooks.example.com/x", b"{}".to_vec())
                .header("x-test", "caf\u{e9}")
        )
        .await
        .is_err());
    assert_eq!(fake.sent_count(), 0);
}

#[test]
fn destination_and_attempt_debug_never_leak_url_or_signature() {
    let destination = DestinationPolicy::new()
        .check("https://hooks.example.com/secret-path?token=query-secret")
        .unwrap();
    let text = format!("{destination:?}");
    assert!(!text.contains("secret-path") && !text.contains("query-secret"));
    let attempt = rupirate_webhook::send::PreparedAttempt {
        url: "https://hooks.example.com/secret-path".to_owned(),
        host: "hooks.example.com".to_owned(),
        headers: vec![("x-webhook-signature".to_owned(), "t=1,v1=abc".to_owned())],
        payload: b"{\"secret\":1}".to_vec(),
        timeout: Duration::from_secs(1),
    };
    let text = format!("{attempt:?}");
    assert!(!text.contains("secret-path") && !text.contains("v1=abc") && !text.contains("secret"));
}
