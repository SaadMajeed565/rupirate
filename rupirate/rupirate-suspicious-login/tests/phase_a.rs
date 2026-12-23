//! Phase A hostile/DX tests that need no application fixture.
use std::time::SystemTime;

use rupirate_suspicious_login::device_cookie::{issue, issue_signed, recognize, recognize_signed};
use rupirate_suspicious_login::{
    is_valid_email, normalize_identifier, sanitize_text, AttemptStore, InMemoryAttemptStore,
    NewAttempt, Policy,
};

#[test]
fn signed_device_cookie_cannot_be_forged() {
    let key = b"a-stable-application-secret";
    let signed = issue_signed(key, "user-1", "Chrome on macOS");
    assert_eq!(
        recognize_signed(key, &signed, "user-1").as_deref(),
        Some("Chrome on macOS")
    );
    // Unsigned legacy value, wrong key, other user, tampering: all fail.
    assert_eq!(
        recognize_signed(key, &issue("user-1", "Chrome on macOS"), "user-1"),
        None
    );
    assert_eq!(
        recognize_signed(b"wrong-key-wrong-key", &signed, "user-1"),
        None
    );
    assert_eq!(recognize_signed(key, &signed, "user-2"), None);
    let tampered = signed.replacen("Chrome", "Firefox", 1);
    assert_eq!(recognize_signed(key, &tampered, "user-1"), None);
    // Unsigned recognition still works for the encrypted-cookie path,
    // but a short forged token no longer counts.
    assert!(recognize(&issue("user-1", "Chrome on macOS"), "user-1").is_some());
    let forged = serde_json::json!({"v":1,"u":"user-1","d":"Chrome on macOS","t":"x"}).to_string();
    assert_eq!(recognize(&forged, "user-1"), None);
}

#[test]
fn email_validation_blocks_header_injection() {
    assert!(is_valid_email("user@example.com"));
    for bad in [
        "user@example.com\r\nBcc: victim@example.com",
        "user@example.com, other@example.com",
        "user@@example.com",
        "user@example",
        "@example.com",
        "user@.example.com",
        "user name@example.com",
    ] {
        assert!(!is_valid_email(bad), "{bad:?}");
    }
}

#[test]
fn sanitize_and_normalize() {
    assert_eq!(sanitize_text("a\nb\u{1b}[31mc", 80), "a b [31mc");
    assert_eq!(
        normalize_identifier("  USER@Example.COM "),
        "user@example.com"
    );
    // Non-email identifiers lowercase too: case variants of one
    // login name are one identifier for matching.
    assert_eq!(normalize_identifier("  Admin "), "admin");
    assert_eq!(normalize_identifier("ADMIN"), normalize_identifier("admin"));
}

#[test]
fn preset_typos_and_huge_scores_are_safe() {
    assert!(Policy::try_from_preset("monitor-only").is_err());
    assert!(Policy::try_from_preset("monitor_only").is_ok());
    let policy = Policy {
        high_threshold: 101,
        ..Policy::default()
    };
    assert!(policy.validate().is_err());
}

fn attempt(user: &str, at: SystemTime) -> NewAttempt {
    NewAttempt {
        user_id: Some(user.to_string()),
        identifier: "user@example.com".to_string(),
        email: None,
        ip: "203.0.113.10".to_string(),
        user_agent: "Test".to_string(),
        device: "Chrome on macOS".to_string(),
        network: "203.0.113.0/24".to_string(),
        country_code: None,
        city: None,
        latitude: None,
        longitude: None,
        success: true,
        blocked: false,
        device_cookie: false,
        risk_score: None,
        reasons: None,
        properties: None,
        observed_at: at,
    }
}

#[tokio::test]
async fn history_returns_the_most_recent_window() {
    let store = InMemoryAttemptStore::new();
    let base = SystemTime::now() - std::time::Duration::from_secs(10_000);
    for i in 0..250u64 {
        store
            .record(attempt("user-1", base + std::time::Duration::from_secs(i)))
            .await
            .unwrap();
    }
    let history = store.history_for_user("user-1", 200).await.unwrap();
    assert_eq!(history.len(), 200);
    // Oldest-first within the recent window: ids 51..=250, not 1..=200.
    assert_eq!(history.first().unwrap().id, 51);
    assert_eq!(history.last().unwrap().id, 250);
    // Erasure by identifier reaches rows forget_user would miss.
    let mut failed = attempt("ignored", SystemTime::now());
    failed.user_id = None;
    failed.identifier = "victim@example.com".to_string();
    failed.success = false;
    store.record(failed).await.unwrap();
    assert_eq!(
        store.forget_identifier("victim@example.com").await.unwrap(),
        1
    );
}

#[test]
fn config_validation_rejects_spam_and_wipe_typos() {
    use rupirate_suspicious_login::SuspiciousLoginConfig;
    let mut config = SuspiciousLoginConfig::default();
    assert!(config.validate().is_ok());
    config.medium_threshold = 0;
    assert!(config.validate().is_err());
    config = SuspiciousLoginConfig::default();
    config.prune_after_days = 0;
    assert!(config.validate().is_err());
    config = SuspiciousLoginConfig::default();
    config.failed_attempt_window_minutes = 0;
    assert!(config.validate().is_err());
}

#[test]
fn email_labels_and_bidi_sanitizing() {
    assert!(!is_valid_email("user@b..com"));
    assert!(!is_valid_email("user@-bad.com"));
    assert!(!is_valid_email("us..er@example.com"));
    assert!(is_valid_email("user.name+tag@example.co.uk"));
    assert_eq!(sanitize_text("a\u{202e}b", 10), "a b");
}

#[test]
fn short_device_cookie_keys_are_refused() {
    let signed = issue_signed(b"a-stable-application-secret", "user-1", "Chrome on macOS");
    assert_eq!(recognize_signed(b"short", &signed, "user-1"), None);
}
