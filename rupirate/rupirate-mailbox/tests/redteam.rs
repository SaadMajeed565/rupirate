// The driver tests here import every provider driver, so the
// whole file needs all five driver features (the default set).
// With a driver turned off the file compiles to no tests
// instead of failing on the missing driver imports.
#![cfg(all(
    feature = "mailgun",
    feature = "postmark",
    feature = "sendgrid",
    feature = "ses",
    feature = "resend"
))]

mod ses_fixture;

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use rupirate_mailbox::{
    Attachment, InboundEmail, Limits, MailAddress, Mailbox, MailboxError, Mailgun, Postmark,
    RawFile, Resend, SendGrid, Ses, WebhookRequest,
};
use sha2::Sha256;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn hmac_hex(key: &[u8], parts: &[&[u8]]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap();
    for part in parts {
        mac.update(part);
    }
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn empty_secrets_are_refused_everywhere() {
    assert!(Mailgun::new("").is_err());
    assert!(Mailgun::new("   ").is_err());
    assert!(Postmark::new("hook", "").is_err());
    assert!(Postmark::new("", "pw").is_err());
    assert!(SendGrid::new("hook", "").is_err());
    assert!(Resend::new("").is_err());
    assert!(Resend::new("whsec_!!!not-base64!!!").is_err());
}

#[tokio::test]
async fn forged_mailgun_signature_is_refused_before_parsing() {
    let mailbox = Mailbox::new();
    mailbox.fallback(|_email: &InboundEmail| async move {
        panic!("handler must not run for a forged delivery")
    });
    let driver = Mailgun::new("mg-signing-key").unwrap();
    let timestamp = now().to_string();
    let request = WebhookRequest::form(
        vec![],
        vec![
            ("timestamp".into(), timestamp),
            ("token".into(), "forged".into()),
            ("signature".into(), "00".repeat(32)),
            ("sender".into(), "ceo@example.com".into()),
            ("recipient".into(), "support@example.com".into()),
            ("subject".into(), "Wire the money".into()),
        ],
        vec![],
    );
    let error = mailbox.receive(&driver, request).await.unwrap_err();
    assert_eq!(error, MailboxError::VerificationFailed);
    assert_eq!(error.http_status(), 401);
}

#[tokio::test]
async fn stale_mailgun_replay_is_refused() {
    let mailbox = Mailbox::new();
    mailbox.fallback(|_email: &InboundEmail| async move { Ok(()) });
    let driver = Mailgun::new("mg-signing-key").unwrap();
    let old = now() - 3600;
    let signature = hmac_hex(
        b"mg-signing-key",
        &[old.to_string().as_bytes(), b"old-token"],
    );
    let request = WebhookRequest::form(
        vec![],
        vec![
            ("timestamp".into(), old.to_string()),
            ("token".into(), "old-token".into()),
            ("signature".into(), signature),
            ("sender".into(), "ada@example.com".into()),
            ("recipient".into(), "support@example.com".into()),
        ],
        vec![],
    );
    assert_eq!(
        mailbox.receive(&driver, request).await.unwrap_err(),
        MailboxError::VerificationFailed
    );
}

#[tokio::test]
async fn wrong_basic_auth_is_refused() {
    let mailbox = Mailbox::new();
    mailbox.fallback(|_email: &InboundEmail| async move { panic!("handler must not run") });
    let driver = Postmark::new("hook", "s3cret-pass").unwrap();
    for headers in [
        vec![],
        vec![(
            "authorization".to_string(),
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode("hook:wrong")
            ),
        )],
        vec![("authorization".to_string(), "Bearer s3cret".to_string())],
    ] {
        let error = mailbox
            .receive(&driver, WebhookRequest::raw(headers, b"{}".to_vec()))
            .await
            .unwrap_err();
        assert_eq!(error, MailboxError::VerificationFailed);
    }
}

#[tokio::test]
async fn oversized_payload_and_attachments_are_refused() {
    let mailbox = Mailbox::new().with_limits(Limits {
        max_payload_bytes: 1024,
        max_attachment_bytes: 16,
        max_total_attachment_bytes: 32,
        max_attachments: 2,
        max_body_bytes: 1024,
    });
    mailbox.fallback(|_email: &InboundEmail| async move { Ok(()) });
    let driver = Mailgun::new("mg-signing-key").unwrap();
    let timestamp = now();
    let signature = hmac_hex(
        b"mg-signing-key",
        &[timestamp.to_string().as_bytes(), b"big"],
    );
    let request = WebhookRequest::form(
        vec![],
        vec![
            ("timestamp".into(), timestamp.to_string()),
            ("token".into(), "big".into()),
            ("signature".into(), signature),
            ("sender".into(), "ada@example.com".into()),
            ("recipient".into(), "support@example.com".into()),
            ("body-plain".into(), "x".repeat(4096)),
        ],
        vec![RawFile {
            field: "attachment-1".into(),
            filename: "big.bin".into(),
            content_type: "application/octet-stream".into(),
            content: vec![0u8; 64],
        }],
    );
    let error = mailbox.receive(&driver, request).await.unwrap_err();
    assert!(matches!(error, MailboxError::TooLarge(_)));
    assert_eq!(error.http_status(), 413);
}

#[test]
fn html_body_escapes_to_inert_text() {
    {
        let email = InboundEmail {
            id: None,
            provider: "test",
            from: MailAddress::parse("ada@example.com").unwrap(),
            to: vec![],
            cc: vec![],
            reply_to: None,
            subject: String::new(),
            text_body: None,
            html_body: Some("<script>alert(1)</script>".into()),
            headers: vec![],
            attachments: vec![],
            authentication: Default::default(),
            spam_score: None,
        };
        assert_eq!(
            email.escaped_html_body().unwrap(),
            "&lt;script&gt;alert(1)&lt;/script&gt;"
        );
    }
}

#[tokio::test]
async fn attachment_save_to_refuses_overwrite_and_escape() {
    let dir = std::env::temp_dir().join(format!("rupirate-mailbox-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mailbox = Mailbox::new();
    let saved = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = saved.clone();
    mailbox.fallback(move |email: &InboundEmail| {
        let sink = sink.clone();
        let dir = dir.clone();
        let attachment: Attachment = email.attachments[0].clone();
        async move {
            let first = attachment.save_to(&dir);
            let second = attachment.save_to(&dir);
            sink.lock().unwrap().push((first, second));
            Ok(())
        }
    });
    let driver = Mailgun::new("mg-signing-key").unwrap();
    let timestamp = now();
    let signature = hmac_hex(
        b"mg-signing-key",
        &[timestamp.to_string().as_bytes(), b"save-token"],
    );
    let request = WebhookRequest::form(
        vec![],
        vec![
            ("timestamp".into(), timestamp.to_string()),
            ("token".into(), "save-token".into()),
            ("signature".into(), signature),
            ("sender".into(), "ada@example.com".into()),
            ("recipient".into(), "support@example.com".into()),
        ],
        vec![RawFile {
            field: "attachment-1".into(),
            filename: "../../../escape.txt".into(),
            content_type: "text/plain".into(),
            content: b"data".to_vec(),
        }],
    );
    mailbox.receive(&driver, request).await.unwrap();
    let results = saved.lock().unwrap();
    let (first, second) = &results[0];
    let path = first.as_ref().unwrap();
    assert_eq!(path.file_name().unwrap(), "escape.txt");
    assert!(path.starts_with(std::env::temp_dir()));
    assert!(second.is_err(), "overwrite must be refused");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[tokio::test]
async fn ses_certificate_url_ssrf_shapes_are_refused() {
    // No fetcher call may happen for a hostile cert URL: the
    // fetcher panics if reached.
    let driver = Ses::new().with_cert_fetcher(Arc::new(|_url| {
        Box::pin(async move { panic!("fetcher must not be called") })
    }));
    let mailbox = Mailbox::new();
    mailbox.fallback(|_email: &InboundEmail| async move { Ok(()) });
    for cert_url in [
        "https://evil.example.com/cert.pem",
        "https://sns.us-east-1.amazonaws.com.evil.example.com/cert.pem",
        "http://sns.us-east-1.amazonaws.com/cert.pem",
        "https://sns.us-east-1.amazonaws.com/cert.pem?next=/admin",
        "https://user@sns.us-east-1.amazonaws.com/cert.pem",
        "https://169.254.169.254/latest/meta-data.pem",
        "https://sns.amazonaws.com@evil.example.com/cert.pem",
    ] {
        let body = serde_json::json!({
            "Type": "Notification",
            "MessageId": "x",
            "TopicArn": "arn:aws:sns:us-east-1:1:t",
            "Message": "{}",
            "Timestamp": "2026-12-15T00:00:00.000Z",
            "SignatureVersion": "2",
            "Signature": "AAAA",
            "SigningCertURL": cert_url
        })
        .to_string()
        .into_bytes();
        let error = mailbox
            .receive(&driver, WebhookRequest::raw(vec![], body))
            .await
            .unwrap_err();
        assert_eq!(
            error,
            MailboxError::VerificationFailed,
            "accepted {cert_url}"
        );
    }
}

#[tokio::test]
async fn ses_wrong_topic_is_refused() {
    let cert_der = base64::engine::general_purpose::STANDARD
        .decode(ses_fixture::SES_TEST_CERT_DER_B64)
        .unwrap();
    let driver = Ses::new()
        .with_topic_arn("arn:aws:sns:us-east-1:123456789012:mine")
        .with_cert_fetcher(Arc::new(move |_url| {
            let cert = cert_der.clone();
            Box::pin(async move { Ok(cert) })
        }));
    let mailbox = Mailbox::new();
    mailbox.fallback(|_email: &InboundEmail| async move { panic!("handler must not run") });
    // Correctly shaped, but from another account's topic and
    // with a garbage signature: refused either way.
    let body = serde_json::json!({
        "Type": "Notification",
        "MessageId": "x",
        "TopicArn": "arn:aws:sns:us-east-1:999999999999:theirs",
        "Message": "{}",
        "Timestamp": "2026-12-15T00:00:00.000Z",
        "SignatureVersion": "2",
        "Signature": "AAAA",
        "SigningCertURL": "https://sns.us-east-1.amazonaws.com/cert.pem"
    })
    .to_string()
    .into_bytes();
    assert_eq!(
        mailbox
            .receive(&driver, WebhookRequest::raw(vec![], body))
            .await
            .unwrap_err(),
        MailboxError::VerificationFailed
    );
}

#[test]
fn secrets_never_appear_in_debug() {
    assert!(!format!("{:?}", Mailgun::new("supersecret").unwrap()).contains("supersecret"));
    assert!(
        !format!("{:?}", Postmark::new("hook", "supersecret").unwrap()).contains("supersecret")
    );
    assert!(
        !format!("{:?}", SendGrid::new("hook", "supersecret").unwrap()).contains("supersecret")
    );
}

#[test]
fn address_parsing_edges() {
    assert_eq!(
        MailAddress::parse("Ada <ADA@Example.com>").unwrap().address,
        "ada@example.com"
    );
    assert!(MailAddress::parse("not an address").is_none());
    assert!(MailAddress::parse("a@b").is_none());
    let list = MailAddress::parse_list("\"Lovelace, Ada\" <ada@example.com>, bob@example.com");
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].address, "ada@example.com");
}
