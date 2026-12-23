// Every test here drives a real provider driver, so the whole
// file needs all five driver features (the default set). With a
// driver turned off the file compiles to no tests instead of
// failing on the missing driver imports.
#![cfg(all(
    feature = "mailgun",
    feature = "postmark",
    feature = "sendgrid",
    feature = "ses",
    feature = "resend"
))]

mod ses_fixture;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use rupirate_mailbox::{
    AuthVerdict, InboundEmail, Mailbox, MailboxError, Mailgun, Postmark, RawFile, Resend, SendGrid,
    Ses, WebhookRequest,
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

fn hmac_b64(key: &[u8], parts: &[&[u8]]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap();
    for part in parts {
        mac.update(part);
    }
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

fn basic_auth(username: &str, password: &str) -> (String, String) {
    (
        "authorization".to_string(),
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"))
        ),
    )
}

fn mailgun_request(timestamp: i64, token: &str) -> WebhookRequest {
    let signature = hmac_hex(
        b"mg-signing-key",
        &[timestamp.to_string().as_bytes(), token.as_bytes()],
    );
    WebhookRequest::form(
        vec![],
        vec![
            ("timestamp".into(), timestamp.to_string()),
            ("token".into(), token.into()),
            ("signature".into(), signature),
            ("sender".into(), "Ada <ada@example.com>".into()),
            ("recipient".into(), "support@example.com".into()),
            ("subject".into(), "Help with my order".into()),
            ("body-plain".into(), "It never arrived.".into()),
            ("body-html".into(), "<p>It never arrived.</p>".into()),
            (
                "message-headers".into(),
                r#"[["Reply-To","ada@other.example.com"],["Message-Id","<m1@example.com>"]]"#
                    .into(),
            ),
            ("X-Mailgun-Spf".into(), "Pass".into()),
        ],
        vec![RawFile {
            field: "attachment-1".into(),
            filename: "../../receipt.pdf".into(),
            content_type: "application/pdf".into(),
            content: b"%PDF-fake".to_vec(),
        }],
    )
}

#[tokio::test]
async fn mailgun_verified_delivery_routes_and_deduplicates() {
    let handled = Arc::new(AtomicUsize::new(0));
    let counter = handled.clone();
    let mailbox = Mailbox::new();
    mailbox.to("support@example.com", move |email: &InboundEmail| {
        let counter = counter.clone();
        let subject = email.subject.clone();
        let reply = email.reply_recipient().address.clone();
        async move {
            assert_eq!(subject, "Help with my order");
            assert_eq!(reply, "ada@other.example.com");
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    });
    let driver = Mailgun::new("mg-signing-key").unwrap();
    let receipt = mailbox
        .receive(&driver, mailgun_request(now(), "token-1"))
        .await
        .unwrap();
    assert!(receipt.handled);
    assert!(!receipt.duplicate);

    // The provider retry with the same token does not re-run.
    let receipt = mailbox
        .receive(&driver, mailgun_request(now(), "token-1"))
        .await
        .unwrap();
    assert!(receipt.duplicate);
    assert_eq!(handled.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn mailgun_attachment_filename_is_sanitized() {
    let driver = Mailgun::new("mg-signing-key").unwrap();
    let email = rupirate_mailbox::MailboxDriver::parse(
        &driver,
        &mailgun_request(now(), "token-2"),
        &rupirate_mailbox::Limits::default(),
    )
    .await
    .unwrap();
    assert_eq!(email.attachments[0].filename(), "receipt.pdf");
    assert_eq!(email.authentication.spf, Some(AuthVerdict::Pass));
    assert_eq!(email.reply_subject(), "Re: Help with my order");
}

#[tokio::test]
async fn postmark_json_delivery() {
    let body = serde_json::json!({
        "FromFull": {"Email": "ada@example.com", "Name": "Ada"},
        "ToFull": [{"Email": "support@example.com", "Name": ""}],
        "Subject": "Hello",
        "TextBody": "Hi there",
        "HtmlBody": "<p>Hi there</p>",
        "MessageID": "pm-1",
        "Headers": [{"Name": "Reply-To", "Value": "ada@other.example.com"}],
        "Attachments": [{
            "Name": "../evil.html",
            "Content": base64::engine::general_purpose::STANDARD.encode("<script>1</script>"),
            "ContentType": "text/html",
            "ContentLength": 17
        }]
    })
    .to_string();
    let mailbox = Mailbox::new();
    mailbox.fallback(|email: &InboundEmail| {
        let filename = email.attachments[0].filename().to_string();
        let risky = email.attachments[0].has_risky_extension();
        async move {
            assert_eq!(filename, "evil.html");
            assert!(risky);
            Ok(())
        }
    });
    let driver = Postmark::new("hook", "s3cret-pass").unwrap();
    let receipt = mailbox
        .receive(
            &driver,
            WebhookRequest::raw(vec![basic_auth("hook", "s3cret-pass")], body.into_bytes()),
        )
        .await
        .unwrap();
    assert!(receipt.handled);
    assert_eq!(receipt.id.as_deref(), Some("pm-1"));
}

#[tokio::test]
async fn sendgrid_form_delivery_with_verdicts() {
    let mailbox = Mailbox::new();
    mailbox.to("*@example.com", |email: &InboundEmail| {
        let spf = email.authentication.spf;
        let dkim = email.authentication.dkim;
        async move {
            assert_eq!(spf, Some(AuthVerdict::Pass));
            assert_eq!(dkim, Some(AuthVerdict::Pass));
            Ok(())
        }
    });
    let driver = SendGrid::new("hook", "s3cret-pass").unwrap();
    let request = WebhookRequest::form(
        vec![basic_auth("hook", "s3cret-pass")],
        vec![
            ("from".into(), "Ada <ada@sender.example.org>".into()),
            ("to".into(), "support@example.com".into()),
            ("subject".into(), "Invoice question".into()),
            ("text".into(), "Why is it doubled?".into()),
            ("SPF".into(), "pass".into()),
            ("dkim".into(), "{@sender.example.org : pass}".into()),
            (
                "headers".into(),
                "Message-ID: <sg-1@sender.example.org>\r\nX-Test: 1".into(),
            ),
            (
                "envelope".into(),
                r#"{"to":["support@example.com"],"from":"ada@sender.example.org"}"#.into(),
            ),
        ],
        vec![],
    );
    let receipt = mailbox.receive(&driver, request).await.unwrap();
    assert!(receipt.handled);
    assert_eq!(receipt.id.as_deref(), Some("sg-1@sender.example.org"));
}

#[tokio::test]
async fn resend_svix_delivery_and_ignored_events() {
    let secret_bytes = b"resend-test-secret";
    let secret = format!(
        "whsec_{}",
        base64::engine::general_purpose::STANDARD.encode(secret_bytes)
    );
    let driver = Resend::new(&secret).unwrap();
    let mailbox = Mailbox::new();
    mailbox.fallback(|_email: &InboundEmail| async move { Ok(()) });

    let body = serde_json::json!({
        "type": "email.received",
        "data": {
            "email_id": "re-1",
            "from": "ada@example.com",
            "to": ["support@example.com"],
            "subject": "Via Resend"
        }
    })
    .to_string();
    let timestamp = now().to_string();
    let signature = hmac_b64(
        secret_bytes,
        &[b"msg_1", b".", timestamp.as_bytes(), b".", body.as_bytes()],
    );
    let request = WebhookRequest::raw(
        vec![
            ("svix-id".into(), "msg_1".into()),
            ("svix-timestamp".into(), timestamp.clone()),
            ("svix-signature".into(), format!("v1,{signature}")),
        ],
        body.clone().into_bytes(),
    );
    let receipt = mailbox.receive(&driver, request).await.unwrap();
    assert!(receipt.handled);

    // A delivery event is verified, then ignored, not an error
    // the provider would retry forever.
    let body = serde_json::json!({"type": "email.delivered", "data": {}}).to_string();
    let signature = hmac_b64(
        secret_bytes,
        &[b"msg_2", b".", timestamp.as_bytes(), b".", body.as_bytes()],
    );
    let request = WebhookRequest::raw(
        vec![
            ("svix-id".into(), "msg_2".into()),
            ("svix-timestamp".into(), timestamp),
            ("svix-signature".into(), format!("v1,{signature}")),
        ],
        body.into_bytes(),
    );
    let error = mailbox.receive(&driver, request).await.unwrap_err();
    assert!(matches!(error, MailboxError::Ignored(_)));
    assert_eq!(error.http_status(), 200);
}

/// Now as an SNS RFC 3339 timestamp (civil-from-days).
fn rfc3339_now() -> String {
    let secs = now();
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z",
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

fn ses_delivery(message: &str, topic: &str) -> Vec<u8> {
    let key_der = base64::engine::general_purpose::STANDARD
        .decode(ses_fixture::SES_TEST_KEY_PKCS8_B64)
        .unwrap();
    let key_pair = ring::signature::RsaKeyPair::from_pkcs8(&key_der).unwrap();
    let timestamp = rfc3339_now();
    let canonical = format!(
        "Message\n{message}\nMessageId\nsns-1\nTimestamp\n{timestamp}\nTopicArn\n{topic}\nType\nNotification\n"
    );
    let mut signature = vec![0u8; key_pair.public().modulus_len()];
    key_pair
        .sign(
            &ring::signature::RSA_PKCS1_SHA256,
            &ring::rand::SystemRandom::new(),
            canonical.as_bytes(),
            &mut signature,
        )
        .unwrap();
    serde_json::json!({
        "Type": "Notification",
        "MessageId": "sns-1",
        "TopicArn": topic,
        "Message": message,
        "Timestamp": timestamp,
        "SignatureVersion": "2",
        "Signature": base64::engine::general_purpose::STANDARD.encode(signature),
        "SigningCertURL": "https://sns.us-east-1.amazonaws.com/SimpleNotificationService-test.pem"
    })
    .to_string()
    .into_bytes()
}

#[tokio::test]
async fn ses_sns_delivery_with_raw_mime() {
    let raw_email = "From: Ada <ada@example.com>\r\nTo: support@example.com\r\nSubject: =?UTF-8?Q?Caf=C3=A9_order?=\r\nContent-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain\r\n\r\nHello from SES.\r\n--b1\r\nContent-Type: text/plain; name=\"note.txt\"\r\nContent-Disposition: attachment; filename=\"../../note.txt\"\r\nContent-Transfer-Encoding: base64\r\n\r\naGVsbG8=\r\n--b1--\r\n";
    let message = serde_json::json!({
        "notificationType": "Received",
        "mail": {
            "source": "ada@example.com",
            "destination": ["support@example.com"],
            "commonHeaders": {"subject": "Cafe order"}
        },
        "receipt": {
            "spfVerdict": {"status": "PASS"},
            "dkimVerdict": {"status": "PASS"},
            "dmarcVerdict": {"status": "PASS"}
        },
        "content": raw_email
    })
    .to_string();
    let topic = "arn:aws:sns:us-east-1:123456789012:inbound";
    let cert_der = base64::engine::general_purpose::STANDARD
        .decode(ses_fixture::SES_TEST_CERT_DER_B64)
        .unwrap();
    let driver = Ses::new()
        .with_topic_arn(topic)
        .with_cert_fetcher(Arc::new(move |_url| {
            let cert = cert_der.clone();
            Box::pin(async move { Ok(cert) })
        }));
    let mailbox = Mailbox::new();
    mailbox.to("support@example.com", |email: &InboundEmail| {
        let subject = email.subject.clone();
        let text = email.text_body.clone().unwrap_or_default();
        let filename = email.attachments[0].filename().to_string();
        let all_passed = email.authentication.all_passed();
        async move {
            assert_eq!(subject, "Café order");
            assert!(text.contains("Hello from SES."));
            assert_eq!(filename, "note.txt");
            assert!(all_passed);
            Ok(())
        }
    });
    let receipt = mailbox
        .receive(
            &driver,
            WebhookRequest::raw(vec![], ses_delivery(&message, topic)),
        )
        .await
        .unwrap();
    assert!(receipt.handled);
}

#[tokio::test]
async fn handler_failure_releases_the_dedup_claim() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = attempts.clone();
    let mailbox = Mailbox::new();
    mailbox.fallback(move |_email: &InboundEmail| {
        let counter = counter.clone();
        async move {
            if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                Err(MailboxError::Handler("database down"))
            } else {
                Ok(())
            }
        }
    });
    let driver = Mailgun::new("mg-signing-key").unwrap();
    assert!(mailbox
        .receive(&driver, mailgun_request(now(), "token-retry"))
        .await
        .is_err());
    let receipt = mailbox
        .receive(&driver, mailgun_request(now(), "token-retry"))
        .await
        .unwrap();
    assert!(receipt.handled);
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn no_route_match_is_accepted_and_dropped() {
    let mailbox = Mailbox::new();
    mailbox.to("billing@example.com", |_email: &InboundEmail| async move {
        Ok(())
    });
    let driver = Mailgun::new("mg-signing-key").unwrap();
    let receipt = mailbox
        .receive(&driver, mailgun_request(now(), "token-noroute"))
        .await
        .unwrap();
    assert!(!receipt.handled);
    assert!(!receipt.duplicate);
}
