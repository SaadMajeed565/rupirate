#![cfg(feature = "mailer")]

//! The mail transport tests, moved from the former
//! `rupirate-mailcoach-mailer` crate with the merge into this crate.
//! They configure the app through the legacy `MAILCOACH_DOMAIN`
//! setting, proving existing mailer deployments keep working.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use laravel::http::client;
use laravel::mail::{self, Attachment, Mailable, Message, Transport};
use laravel::Application;
use rupirate_mailcoach_sdk::{MailcoachOptions, MailcoachServiceProvider, MailcoachTransport};

/// Minimal test application: testing env, Mailcoach credentials
/// (legacy domain form), and the provider.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("MAILCOACH_DOMAIN", "my-app.mailcoach.app")
        .with_env("MAILCOACH_API_TOKEN", "test-token")
        .with_providers(|providers| {
            providers.add(MailcoachServiceProvider);
        })
        .create()
}

/// Same application without a token: sends must fail before any
/// request is posted.
fn create_without_token() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("MAILCOACH_DOMAIN", "my-app.mailcoach.app")
        .with_providers(|providers| {
            providers.add(MailcoachServiceProvider);
        })
        .create()
}

/// SDK-style configuration: MAILCOACH_URL only, no domain. The unified
/// provider must still build a working mailer from it.
fn create_url_only() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("MAILCOACH_URL", "https://my-app.mailcoach.app/api")
        .with_env("MAILCOACH_API_TOKEN", "test-token")
        .with_providers(|providers| {
            providers.add(MailcoachServiceProvider);
        })
        .create()
}

pub struct OrderMail {
    pub name: String,
}

impl Mailable for OrderMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject("Your order shipped")
            .text(format!("Hi {}, your order shipped!", self.name))
            .with(MailcoachOptions {
                mail_name: Some("order-shipped".into()),
                ..Default::default()
            }))
    }
}

/// The fake's single posted body, decoded as JSON.
fn posted_body(http: &client::HttpFake) -> serde_json::Value {
    let sent = http.sent();
    assert_eq!(sent.len(), 1, "exactly one request should be posted");
    sent[0].json().unwrap()
}

#[laravel::test(app = create)]
async fn send_goes_to_mailcoach_api(_app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(serde_json::json!({ "uuid": "send-uuid-123" })),
    );

    let sent = mail::mailer("mailcoach")
        .to("john@example.com")
        .send(OrderMail {
            name: "John".into(),
        })
        .await
        .unwrap();

    assert_eq!(sent.id(), Some("send-uuid-123"));
    http.assert_sent(|request| {
        request.url().contains("/api/transactional-mails/send")
            && request.header("authorization") == Some("Bearer test-token")
    });
    let body = posted_body(&http);
    assert_eq!(body["to"], "john@example.com");
    assert_eq!(body["subject"], "Your order shipped");
    assert_eq!(body["mail_name"], "order-shipped");
    assert_eq!(body["text"], "Hi John, your order shipped!");
}

#[laravel::test(app = create)]
async fn failed_connection_surfaces_as_error(_app: Application) {
    let _http = client::fake().with("my-app.mailcoach.app/*", client::failed_connection());

    let err = mail::mailer("mailcoach")
        .to("john@example.com")
        .send(OrderMail {
            name: "John".into(),
        })
        .await
        .unwrap_err();
    assert!(!err.to_string().is_empty());
}

/// With `store: false` Mailcoach answers an empty 204: accepted, with
/// no UUID to report. The send succeeds instead of failing on the
/// empty body.
#[laravel::test(app = create)]
async fn store_false_empty_204_succeeds(_app: Application) {
    let http = client::fake().with("my-app.mailcoach.app/*", client::response().status(204));

    let message = Message::new()
        .subject("Hi")
        .text("Hello")
        .with(MailcoachOptions::default().store(false));
    let sent = mail::mailer("mailcoach")
        .to("john@example.com")
        .send(message)
        .await
        .unwrap();

    assert_eq!(sent.id(), None);
    assert_eq!(posted_body(&http)["store"], false);
}

/// Attachments are base64-encoded into the payload with their name and
/// content type.
#[laravel::test(app = create)]
async fn attachments_are_base64_encoded(_app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(serde_json::json!({ "uuid": "u1" })),
    );

    let message = Message::new()
        .subject("Invoice")
        .text("See attached.")
        .attach(
            Attachment::from_bytes(b"invoice-bytes".to_vec(), "invoice.pdf")
                .content_type("application/pdf"),
        );
    mail::mailer("mailcoach")
        .to("john@example.com")
        .send(message)
        .await
        .unwrap();

    let body = posted_body(&http);
    let attachments = body["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0]["name"], "invoice.pdf");
    assert_eq!(attachments[0]["content_type"], "application/pdf");
    assert_eq!(attachments[0]["content"], STANDARD.encode(b"invoice-bytes"));
    assert!(attachments[0].get("content_id").is_none());
}

/// An inline image keeps its content ID so the HTML `cid:` reference
/// resolves.
#[laravel::test(app = create)]
async fn inline_image_keeps_content_id(_app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(serde_json::json!({ "uuid": "u1" })),
    );

    let message = Message::new()
        .subject("Hi")
        .html(r#"<img src="cid:logo" alt="Acme">"#)
        .embed(
            "logo",
            Attachment::from_bytes(b"png-bytes".to_vec(), "logo.png").content_type("image/png"),
        );
    mail::mailer("mailcoach")
        .to("john@example.com")
        .send(message)
        .await
        .unwrap();

    let body = posted_body(&http);
    assert_eq!(body["attachments"][0]["content_id"], "logo");
    assert_eq!(
        body["attachments"][0]["content"],
        STANDARD.encode(b"png-bytes")
    );
}

/// A URL attachment is downloaded by the transport and encoded like
/// any other attachment.
#[laravel::test(app = create)]
async fn url_attachment_is_downloaded(_app: Application) {
    let http = client::fake()
        .with(
            "my-app.mailcoach.app/*",
            client::response().json(serde_json::json!({ "uuid": "u1" })),
        )
        .with(
            "cdn.example.com/*",
            client::response().body("brochure-bytes"),
        );

    let message = Message::new()
        .subject("Brochure")
        .text("See attached.")
        .attach(Attachment::from_url("https://cdn.example.com/brochure.pdf"));
    mail::mailer("mailcoach")
        .to("john@example.com")
        .send(message)
        .await
        .unwrap();

    let sent = http.sent();
    assert_eq!(sent.len(), 2, "one download plus one post");
    let post = sent
        .iter()
        .find(|request| request.url().contains("/api/transactional-mails/send"))
        .expect("the Mailcoach post");
    let body: serde_json::Value = post.json().unwrap();
    assert_eq!(body["attachments"][0]["name"], "brochure.pdf");
    assert_eq!(
        body["attachments"][0]["content"],
        STANDARD.encode(b"brochure-bytes")
    );
}

/// Attachments over 25 MiB combined fail before anything is posted.
#[laravel::test(app = create)]
async fn attachments_over_25mib_fail_before_posting(_app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(serde_json::json!({ "uuid": "u1" })),
    );

    let message = Message::new()
        .subject("Too big")
        .text("See attached.")
        .attach(Attachment::from_bytes(
            vec![0u8; 26 * 1024 * 1024],
            "big.bin",
        ));
    let err = mail::mailer("mailcoach")
        .to("john@example.com")
        .send(message)
        .await
        .unwrap_err();

    assert!(err.to_string().contains("25 MiB"), "error: {err}");
    assert!(http.sent().is_empty(), "nothing should be posted");
}

/// Custom headers are rejected instead of being dropped silently:
/// Mailcoach's endpoint has no field for them.
#[laravel::test(app = create)]
async fn custom_headers_are_rejected(_app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(serde_json::json!({ "uuid": "u1" })),
    );

    let message = Message::new()
        .subject("Hi")
        .text("Hello")
        .header("X-Campaign", "launch");
    let err = mail::mailer("mailcoach")
        .to("john@example.com")
        .send(message)
        .await
        .unwrap_err();

    assert!(err.to_string().contains("headers"), "error: {err}");
    assert!(http.sent().is_empty(), "nothing should be posted");
}

/// Tags are rejected the same way as headers.
#[laravel::test(app = create)]
async fn tags_are_rejected(_app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(serde_json::json!({ "uuid": "u1" })),
    );

    let message = Message::new()
        .subject("Hi")
        .text("Hello")
        .tag("campaign", "launch");
    let err = mail::mailer("mailcoach")
        .to("john@example.com")
        .send(message)
        .await
        .unwrap_err();

    assert!(err.to_string().contains("tags"), "error: {err}");
    assert!(http.sent().is_empty(), "nothing should be posted");
}

/// Template placeholders reach the payload as `replacements`,
/// including nested JSON values.
#[laravel::test(app = create)]
async fn replacements_reach_the_payload(_app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(serde_json::json!({ "uuid": "u1" })),
    );

    let message = Message::new().with(
        MailcoachOptions::new("order-shipped")
            .replacement("first_name", "Jane")
            .replacement("order", serde_json::json!({"number": 42})),
    );
    mail::mailer("mailcoach")
        .to("jane@example.com")
        .send(message)
        .await
        .unwrap();

    let body = posted_body(&http);
    assert_eq!(body["mail_name"], "order-shipped");
    assert_eq!(body["replacements"]["first_name"], "Jane");
    assert_eq!(body["replacements"]["order"]["number"], 42);
    // A saved template supplies the subject, so none is sent.
    assert!(body.get("subject").is_none());
}

/// A display name with a comma is quoted, so Mailcoach sees one
/// recipient, not two.
#[laravel::test(app = create)]
async fn comma_name_is_quoted(_app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(serde_json::json!({ "uuid": "u1" })),
    );

    let message = Message::new()
        .from(("sender@example.com", "Doe, Jane"))
        .subject("Hi")
        .text("Hello");
    mail::mailer("mailcoach")
        .to("john@example.com")
        .send(message)
        .await
        .unwrap();

    assert_eq!(
        posted_body(&http)["from"],
        "\"Doe, Jane\" <sender@example.com>"
    );
}

/// A 422 keeps the server's readable message and field errors, not
/// just the raw JSON body.
#[laravel::test(app = create)]
async fn validation_error_is_readable(_app: Application) {
    let _http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().status(422).json(serde_json::json!({
            "message": "The given data was invalid.",
            "errors": { "to": ["The to field is required."] }
        })),
    );

    let err = mail::mailer("mailcoach")
        .to("john@example.com")
        .send(OrderMail {
            name: "John".into(),
        })
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(
        text.contains("Mailcoach rejected the email"),
        "error: {text}"
    );
    assert!(
        text.contains("The given data was invalid."),
        "error: {text}"
    );
    assert!(
        text.contains("to: The to field is required."),
        "error: {text}"
    );
    assert!(text.contains("422"), "error: {text}");
}

/// Without a token the send fails before any request is posted.
#[laravel::test(app = create_without_token)]
async fn missing_token_fails_before_posting(_app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(serde_json::json!({ "uuid": "u1" })),
    );

    let err = mail::mailer("mailcoach")
        .to("john@example.com")
        .send(OrderMail {
            name: "John".into(),
        })
        .await
        .unwrap_err();

    assert!(
        err.to_string().contains("MAILCOACH_API_TOKEN"),
        "error: {err}"
    );
    assert!(http.sent().is_empty(), "nothing should be posted");
}

/// An attachment with no file name fails before anything is posted.
#[laravel::test(app = create)]
async fn unnamed_attachment_is_rejected(_app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(serde_json::json!({ "uuid": "u1" })),
    );

    let message = Message::new()
        .subject("Hi")
        .text("Hello")
        .attach(Attachment::from_bytes(b"data".to_vec(), ""));
    let err = mail::mailer("mailcoach")
        .to("john@example.com")
        .send(message)
        .await
        .unwrap_err();

    assert!(err.to_string().contains("no file name"), "error: {err}");
    assert!(http.sent().is_empty(), "nothing should be posted");
}

/// A rendered email with no recipients fails in the transport, not at
/// Mailcoach.
#[laravel::test(app = create)]
async fn no_recipients_is_rejected(_app: Application) {
    let email = mail::render(Message::new().subject("Hi").text("Hello")).unwrap();
    let transport = MailcoachTransport::new("my-app.mailcoach.app", "test-token", "");

    let err = transport.send(&email).await.unwrap_err();
    assert!(err.to_string().contains("no recipients"), "error: {err}");
}

/// A message with neither a saved template nor a body fails before
/// anything is posted.
#[laravel::test(app = create)]
async fn no_template_and_no_body_is_rejected(_app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(serde_json::json!({ "uuid": "u1" })),
    );

    let err = mail::mailer("mailcoach")
        .to("john@example.com")
        .send(Message::new().subject("Hi"))
        .await
        .unwrap_err();

    assert!(err.to_string().contains("mail_name"), "error: {err}");
    assert!(http.sent().is_empty(), "nothing should be posted");
}

/// With only MAILCOACH_URL configured (no legacy domain), the mailer
/// still sends to the right endpoint, without doubling `/api`.
#[laravel::test(app = create_url_only)]
async fn send_works_with_url_only_config(_app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(serde_json::json!({ "uuid": "send-uuid-456" })),
    );

    let sent = mail::mailer("mailcoach")
        .to("john@example.com")
        .send(OrderMail {
            name: "John".into(),
        })
        .await
        .unwrap();

    assert_eq!(sent.id(), Some("send-uuid-456"));
    http.assert_sent(|request| {
        request.url() == "https://my-app.mailcoach.app/api/transactional-mails/send"
    });
}

/// A line break in an attachment's file name, content type, or
/// content ID is refused before anything is posted: those values
/// become MIME headers downstream.
#[laravel::test(app = create)]
async fn attachment_header_injection_is_refused(_app: Application) {
    let _http = client::fake().prevent_stray_requests();
    for message in [
        Message::new().subject("Hi").text("x").attach(
            Attachment::from_bytes(b"bytes".to_vec(), "invoice.pdf\r\nX-Injected: 1")
                .content_type("application/pdf"),
        ),
        Message::new().subject("Hi").text("x").attach(
            Attachment::from_bytes(b"bytes".to_vec(), "invoice.pdf")
                .content_type("application/pdf\r\nX-Injected: 1"),
        ),
        Message::new().subject("Hi").html("<p>x</p>").embed(
            "logo\r\nX-Injected: 1",
            Attachment::from_bytes(b"bytes".to_vec(), "logo.png").content_type("image/png"),
        ),
    ] {
        let result = mail::mailer("mailcoach")
            .to("john@example.com")
            .send(message)
            .await;
        assert!(result.is_err(), "attachment injection was sent");
    }
}
