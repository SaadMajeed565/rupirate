//! Regression tests from the 2026-12-23 wild-attacker audit (group C).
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
use sha2::Sha256;

use rupirate_mailbox::{
    AuthVerdict, AuthenticationResults, InboundEmail, Limits, MailAddress, Mailbox, MailboxDriver,
    MailboxError, Postmark, Resend, Secret, Ses, WebhookRequest,
};

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[test]
fn spf_alone_never_counts_as_all_authentication_passed() {
    // SPF passing says the envelope domain authorized the server; it
    // does not align the visible From. Only a DMARC pass does that.
    let spf_only = AuthenticationResults {
        spf: Some(AuthVerdict::Pass),
        dkim: None,
        dmarc: None,
    };
    assert!(!spf_only.all_passed());
    let dkim_only = AuthenticationResults {
        spf: None,
        dkim: Some(AuthVerdict::Pass),
        dmarc: None,
    };
    assert!(!dkim_only.all_passed());
    let dmarc = AuthenticationResults {
        spf: Some(AuthVerdict::Pass),
        dkim: None,
        dmarc: Some(AuthVerdict::Pass),
    };
    assert!(dmarc.all_passed());
    let dmarc_but_spf_failed = AuthenticationResults {
        spf: Some(AuthVerdict::Fail),
        dkim: Some(AuthVerdict::Pass),
        dmarc: Some(AuthVerdict::Pass),
    };
    assert!(!dmarc_but_spf_failed.all_passed());
}

#[test]
fn address_parser_rejects_header_hostile_and_ambiguous_shapes() {
    for bad in [
        "\"<script>\"@example.com",
        "a,b@example.com",
        "a;b@example.com",
        "a<b>@example.com",
        ".ada@example.com",
        "ada.@example.com",
        "a..b@example.com",
        "ada@-example.com",
        "ada@example-.com",
        "ada@example.123",
        "CEO <ceo@example.com> <attacker@evil.example>",
        "<ada@example.com> trailing",
        "ada@example.com <attacker@evil.example>",
    ] {
        assert!(MailAddress::parse(bad).is_none(), "accepted {bad:?}");
    }
    let good = MailAddress::parse("Ada Lovelace <ada+news@example.co.uk>").unwrap();
    assert_eq!(good.address, "ada+news@example.co.uk");
    // A display name carrying a second address is ambiguous:
    // refused outright, never reparsed into the attacker's.
    assert!(MailAddress::parse("\"CEO <ceo@example.com>\" <attacker@evil.example>").is_none());
}

#[test]
fn weak_secrets_are_refused() {
    assert!(Secret::new("a").is_err());
    assert!(Secret::new("short").is_err());
    assert!(Postmark::new("hook", "pw").is_err());
    assert!(
        Resend::new("whsec_YQ==").is_err(),
        "1-byte Svix key accepted"
    );
}

#[tokio::test]
async fn postmark_name_cannot_smuggle_a_second_address() {
    let driver = Postmark::new("hook", "correct-horse-battery").unwrap();
    let body = serde_json::json!({
        "MessageID": "msg-1",
        "FromFull": {"Email": "attacker@evil.example", "Name": "CEO <ceo@example.com>"},
        "ToFull": [{"Email": "support@example.com", "Name": ""}],
        "Subject": "wire money",
        "TextBody": "hi"
    })
    .to_string();
    let auth = base64::engine::general_purpose::STANDARD.encode("hook:correct-horse-battery");
    let request = WebhookRequest::raw(
        vec![("authorization".to_string(), format!("Basic {auth}"))],
        body.into_bytes(),
    );
    let email = driver.parse(&request, &Limits::default()).await.unwrap();
    assert_eq!(email.from.address, "attacker@evil.example");
    assert!(
        !email.from.name.as_deref().unwrap_or_default().contains('<'),
        "name kept a forged address: {:?}",
        email.from.name
    );
}

#[tokio::test]
async fn resend_signature_flood_is_bounded() {
    // A header with thousands of candidate signatures must not turn
    // into thousands of HMACs over the body.
    let secret_bytes = [7u8; 32];
    let secret = format!(
        "whsec_{}",
        base64::engine::general_purpose::STANDARD.encode(secret_bytes)
    );
    let driver = Resend::new(&secret).unwrap();
    let body = br#"{"type":"email.received","data":{"from":"ada@example.com","to":["support@example.com"],"subject":"hi"}}"#;
    let timestamp = now().to_string();
    let mut mac = Hmac::<Sha256>::new_from_slice(&secret_bytes).unwrap();
    mac.update(format!("msg_1.{timestamp}.").as_bytes());
    mac.update(body);
    let good = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    let mut header = String::new();
    for _ in 0..2000 {
        header.push_str("v1,AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA= ");
    }
    header.push_str(&format!("v1,{good}"));
    let request = WebhookRequest::raw(
        vec![
            ("svix-id".to_string(), "msg_1".to_string()),
            ("svix-timestamp".to_string(), timestamp),
            ("svix-signature".to_string(), header),
        ],
        body.to_vec(),
    );
    assert_eq!(
        driver
            .parse(&request, &Limits::default())
            .await
            .unwrap_err(),
        MailboxError::VerificationFailed
    );
}

#[tokio::test]
async fn handler_panic_does_not_poison_dedup_or_crash_receive() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = Arc::new(AtomicUsize::new(0));
    let mailbox = Mailbox::new();
    let seen = calls.clone();
    mailbox.fallback(move |_email: &InboundEmail| {
        let seen = seen.clone();
        async move {
            if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("handler exploded");
            }
            Ok(())
        }
    });
    let email = InboundEmail {
        id: Some("msg-panic".to_string()),
        provider: "postmark",
        from: MailAddress::parse("ada@example.com").unwrap(),
        to: vec![MailAddress::parse("support@example.com").unwrap()],
        cc: Vec::new(),
        reply_to: None,
        subject: "hi".to_string(),
        text_body: None,
        html_body: None,
        headers: Vec::new(),
        attachments: Vec::new(),
        authentication: AuthenticationResults::default(),
        spam_score: None,
    };
    let first = mailbox.dispatch(email.clone()).await;
    assert!(first.is_err(), "panicking handler reported success");
    // The provider retry must re-run the handler, not be deduped away.
    let second = mailbox.dispatch(email).await.unwrap();
    assert!(second.handled && !second.duplicate, "{second:?}");
}

fn ses_signed_delivery(timestamp: &str, topic: &str) -> Vec<u8> {
    let message = serde_json::json!({
        "notificationType": "Received",
        "mail": {"source": "ada@example.com", "destination": ["support@example.com"],
                 "commonHeaders": {"subject": "hi"}},
        "content": "From: ada@example.com\r\nTo: support@example.com\r\nSubject: hi\r\n\r\nhello\r\n"
    })
    .to_string();
    let key_der = base64::engine::general_purpose::STANDARD
        .decode(ses_fixture::SES_TEST_KEY_PKCS8_B64)
        .unwrap();
    let key_pair = ring::signature::RsaKeyPair::from_pkcs8(&key_der).unwrap();
    let canonical = format!(
        "Message\n{message}\nMessageId\nsns-audit\nTimestamp\n{timestamp}\nTopicArn\n{topic}\nType\nNotification\n"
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
        "Type": "Notification", "MessageId": "sns-audit", "TopicArn": topic,
        "Message": message, "Timestamp": timestamp, "SignatureVersion": "2",
        "Signature": base64::engine::general_purpose::STANDARD.encode(signature),
        "SigningCertURL": "https://sns.us-east-1.amazonaws.com/SimpleNotificationService-test.pem"
    })
    .to_string()
    .into_bytes()
}

#[tokio::test]
async fn ses_stale_or_unpinned_delivery_is_refused() {
    let cert_der = base64::engine::general_purpose::STANDARD
        .decode(ses_fixture::SES_TEST_CERT_DER_B64)
        .unwrap();
    let topic = "arn:aws:sns:us-east-1:123456789012:inbound";
    // Correctly signed, but eight days old: a captured delivery
    // must not replay forever.
    let driver = Ses::new()
        .with_topic_arn(topic)
        .with_cert_fetcher(Arc::new({
            let cert = cert_der.clone();
            move |_url| {
                let cert = cert.clone();
                Box::pin(async move { Ok(cert) })
            }
        }));
    let mailbox = Mailbox::new();
    mailbox.fallback(|_email: &InboundEmail| async move { Ok(()) });
    let stale = ses_signed_delivery("2026-12-15T00:00:00.000Z", topic);
    assert_eq!(
        mailbox
            .receive(&driver, WebhookRequest::raw(vec![], stale))
            .await
            .unwrap_err(),
        MailboxError::VerificationFailed
    );
    // No topic pin at all: any AWS account's topic could deliver.
    let unpinned = Ses::new().with_cert_fetcher(Arc::new(move |_url| {
        let cert = cert_der.clone();
        Box::pin(async move { Ok(cert) })
    }));
    let fresh = ses_signed_delivery("2026-12-15T00:00:00.000Z", topic);
    assert_eq!(
        mailbox
            .receive(&unpinned, WebhookRequest::raw(vec![], fresh))
            .await
            .unwrap_err(),
        MailboxError::VerificationFailed
    );
}

#[tokio::test]
async fn a_no_route_delivery_does_not_burn_its_dedup_claim() {
    let mailbox = Mailbox::new();
    let email = InboundEmail {
        id: Some("msg-no-route".to_string()),
        provider: "postmark",
        from: MailAddress::parse("ada@example.com").unwrap(),
        to: vec![MailAddress::parse("support@example.com").unwrap()],
        cc: Vec::new(),
        reply_to: None,
        subject: "hi".to_string(),
        text_body: None,
        html_body: None,
        headers: Vec::new(),
        attachments: Vec::new(),
        authentication: AuthenticationResults::default(),
        spam_score: None,
    };
    // No route registered: not handled, and not a duplicate.
    let first = mailbox.dispatch(email.clone()).await.unwrap();
    assert!(!first.handled && !first.duplicate, "{first:?}");
    // A route appears; the provider's retry must run it, not be
    // deduplicated away by the earlier no-route claim.
    mailbox.fallback(|_email: &InboundEmail| async { Ok(()) });
    let second = mailbox.dispatch(email).await.unwrap();
    assert!(second.handled && !second.duplicate, "{second:?}");
}
