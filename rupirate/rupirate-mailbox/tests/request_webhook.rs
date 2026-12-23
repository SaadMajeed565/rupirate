//! Request-based receiving: a handler hands the framework
//! `Request` over and the mailbox reads the exact raw body and
//! the headers itself. These tests build framework requests
//! with the body not read yet (the middleware shape) and prove
//! a signature over the raw body is checked over the exact
//! bytes that arrived, never a re-serialized body. Multipart
//! deliveries (Mailgun, SendGrid) have no raw bytes to read
//! back and are refused with a pointer to `WebhookRequest::form`.

#[cfg(any(feature = "resend", feature = "postmark", feature = "mailgun"))]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(any(feature = "resend", feature = "postmark", feature = "mailgun"))]
use std::sync::Arc;
#[cfg(any(feature = "resend", feature = "mailgun"))]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(any(feature = "resend", feature = "postmark", feature = "mailgun"))]
use rupirate_mailbox::{InboundEmail, Mailbox};
use rupirate_mailbox::{MailboxError, WebhookRequest};

#[cfg(any(feature = "resend", feature = "mailgun"))]
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn framework_request(
    body: &[u8],
    content_type: &str,
    headers: &[(&str, &str)],
) -> laravel::http::Request {
    let mut builder = laravel::axum::http::Request::builder()
        .method("POST")
        .uri("/mailbox/inbound")
        .header("content-type", content_type);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder
        .body(laravel::axum::body::Body::from(body.to_vec()))
        .unwrap();
    laravel::http::Request::from_http(request)
}

#[cfg(any(feature = "resend", feature = "postmark", feature = "mailgun"))]
fn mailbox(seen: Arc<AtomicUsize>) -> Mailbox {
    let mailbox = Mailbox::new();
    mailbox.fallback(move |_email: &InboundEmail| {
        let seen = Arc::clone(&seen);
        async move {
            seen.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    });
    mailbox
}

#[cfg(feature = "resend")]
mod resend {
    use super::*;
    use base64::Engine;
    use hmac::{Hmac, KeyInit, Mac};
    use rupirate_mailbox::Resend;
    use sha2::Sha256;

    // Pretty-printed, keys out of alphabetical order:
    // re-serializing changes the bytes the Svix signature covers.
    const PAYLOAD: &[u8] = br#"{
  "type" : "email.received",
  "data" : {
    "subject" : "Via Resend",
    "to" : [ "support@example.com" ],
    "from" : "ada@example.com",
    "email_id" : "re-request-raw"
  }
}"#;

    fn driver() -> Resend {
        let secret = format!(
            "whsec_{}",
            base64::engine::general_purpose::STANDARD.encode(b"resend-test-secret")
        );
        Resend::new(&secret).unwrap()
    }

    fn sign(id: &str, timestamp: &str, payload: &[u8]) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(b"resend-test-secret").unwrap();
        mac.update(id.as_bytes());
        mac.update(b".");
        mac.update(timestamp.as_bytes());
        mac.update(b".");
        mac.update(payload);
        format!(
            "v1,{}",
            base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
        )
    }

    fn headers<'a>(id: &'a str, timestamp: &'a str, signature: &'a str) -> [(&'a str, &'a str); 3] {
        [
            ("svix-id", id),
            ("svix-timestamp", timestamp),
            ("svix-signature", signature),
        ]
    }

    #[tokio::test]
    async fn receive_request_checks_the_exact_raw_bytes() {
        let seen = Arc::new(AtomicUsize::new(0));
        let mailbox = mailbox(Arc::clone(&seen));
        let driver = driver();
        let timestamp = now().to_string();
        let signature = sign("msg_request_raw", &timestamp, PAYLOAD);

        let mut request = framework_request(
            PAYLOAD,
            "application/json",
            &headers("msg_request_raw", &timestamp, &signature),
        );
        let receipt = mailbox
            .receive_request(&driver, &mut request)
            .await
            .unwrap();
        assert!(receipt.handled);
        assert_eq!(seen.load(Ordering::SeqCst), 1);

        // The same signature over the re-serialized body fails:
        // verification runs over the bytes that arrived.
        let value: serde_json::Value = serde_json::from_slice(PAYLOAD).unwrap();
        let reserialized = serde_json::to_vec(&value).unwrap();
        assert_ne!(reserialized, PAYLOAD);
        let mut request = framework_request(
            &reserialized,
            "application/json",
            &headers("msg_request_raw_2", &timestamp, &signature),
        );
        assert_eq!(
            mailbox.receive_request(&driver, &mut request).await,
            Err(MailboxError::VerificationFailed)
        );
        assert_eq!(seen.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn receive_request_rejects_tampered_and_unsigned() {
        let seen = Arc::new(AtomicUsize::new(0));
        let mailbox = mailbox(Arc::clone(&seen));
        let driver = driver();
        let timestamp = now().to_string();
        let signature = sign("msg_request_tamper", &timestamp, PAYLOAD);

        let tampered = String::from_utf8(PAYLOAD.to_vec())
            .unwrap()
            .replace("ada@example.com", "eve@example.com")
            .into_bytes();
        let mut request = framework_request(
            &tampered,
            "application/json",
            &headers("msg_request_tamper", &timestamp, &signature),
        );
        assert_eq!(
            mailbox.receive_request(&driver, &mut request).await,
            Err(MailboxError::VerificationFailed)
        );

        // No signature header at all.
        let mut request = framework_request(
            PAYLOAD,
            "application/json",
            &[
                ("svix-id", "msg_request_tamper"),
                ("svix-timestamp", &timestamp),
            ],
        );
        assert_eq!(
            mailbox.receive_request(&driver, &mut request).await,
            Err(MailboxError::VerificationFailed)
        );

        // A malformed signature header.
        let mut request = framework_request(
            PAYLOAD,
            "application/json",
            &headers("msg_request_tamper", &timestamp, "v1,not-a-signature"),
        );
        assert_eq!(
            mailbox.receive_request(&driver, &mut request).await,
            Err(MailboxError::VerificationFailed)
        );

        assert_eq!(seen.load(Ordering::SeqCst), 0);
    }
}

#[cfg(feature = "postmark")]
mod postmark {
    use super::*;
    use base64::Engine;
    use rupirate_mailbox::Postmark;

    const PAYLOAD: &[u8] = br#"{
  "Subject" : "Hello",
  "MessageID" : "pm-request-raw",
  "FromFull" : { "Email" : "ada@example.com", "Name" : "Ada" },
  "ToFull" : [ { "Email" : "support@example.com", "Name" : "" } ],
  "TextBody" : "Hi there"
}"#;

    fn basic_auth() -> String {
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode("hook:s3cret-pass")
        )
    }

    #[tokio::test]
    async fn receive_request_carries_the_authorization_header() {
        let seen = Arc::new(AtomicUsize::new(0));
        let mailbox = mailbox(Arc::clone(&seen));
        let driver = Postmark::new("hook", "s3cret-pass").unwrap();
        let auth = basic_auth();

        let mut request =
            framework_request(PAYLOAD, "application/json", &[("authorization", &auth)]);
        let receipt = mailbox
            .receive_request(&driver, &mut request)
            .await
            .unwrap();
        assert!(receipt.handled);
        assert_eq!(receipt.id.as_deref(), Some("pm-request-raw"));

        // Missing credentials are refused before parsing.
        let mut request = framework_request(PAYLOAD, "application/json", &[]);
        assert_eq!(
            mailbox.receive_request(&driver, &mut request).await,
            Err(MailboxError::VerificationFailed)
        );
        assert_eq!(seen.load(Ordering::SeqCst), 1);
    }
}

#[cfg(feature = "mailgun")]
mod mailgun_form {
    use super::*;
    use hmac::{Hmac, KeyInit, Mac};
    use rupirate_mailbox::Mailgun;
    use sha2::Sha256;

    #[tokio::test]
    async fn receive_request_parses_a_form_encoded_delivery() {
        let seen = Arc::new(AtomicUsize::new(0));
        let mailbox = mailbox(Arc::clone(&seen));
        let driver = Mailgun::new("mg-signing-key").unwrap();
        let timestamp = now();
        let token = "token-request-form";
        let mut mac = Hmac::<Sha256>::new_from_slice(b"mg-signing-key").unwrap();
        mac.update(timestamp.to_string().as_bytes());
        mac.update(token.as_bytes());
        let signature: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let body = format!(
            "timestamp={timestamp}&token={token}&signature={signature}\
             &sender=ada%40example.com&recipient=support%40example.com\
             &subject=Help&body-plain=It+never+arrived."
        );

        let mut request =
            framework_request(body.as_bytes(), "application/x-www-form-urlencoded", &[]);
        let receipt = mailbox
            .receive_request(&driver, &mut request)
            .await
            .unwrap();
        assert!(receipt.handled);
        assert_eq!(seen.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn from_request_carries_the_exact_bytes_and_every_header() {
    let body = br#"{ "type" : "email.received" }"#;
    let mut request = framework_request(
        body,
        "application/json",
        &[("svix-id", "msg_1"), ("x-custom-signature", "abc")],
    );
    // The handler shape: the framework already read the body.
    request.load_input().await.unwrap();
    let delivery = WebhookRequest::from_request(&mut request).await.unwrap();
    assert_eq!(delivery.body(), body);
    assert_eq!(delivery.header("svix-id"), Some("msg_1"));
    assert_eq!(delivery.header("x-custom-signature"), Some("abc"));
}

#[tokio::test]
async fn from_request_refuses_a_multipart_body() {
    let mut request = framework_request(
        b"--abc\r\nContent-Disposition: form-data; name=\"subject\"\r\n\r\nHi\r\n--abc--\r\n",
        "multipart/form-data; boundary=abc",
        &[],
    );
    let error = WebhookRequest::from_request(&mut request)
        .await
        .unwrap_err();
    assert!(matches!(error, MailboxError::MalformedPayload(_)));
    assert!(error.to_string().contains("WebhookRequest::form"));
}
