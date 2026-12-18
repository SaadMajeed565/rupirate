use std::sync::Arc;

use rupirate_newsletter::{
    Brevo, EmailAddress, Mailchimp, Mailcoach, Newsletter, NewsletterError, NewsletterFake,
    ProviderAnswer, SubscribeOptions,
};

#[test]
fn hostile_emails_are_refused() {
    for bad in [
        "",
        "plainaddress",
        "a@b",
        "a@b.c",
        "a b@example.com",
        "a@example.com\r\nBcc: victim@example.com",
        "a@@example.com",
        ".a@example.com",
        "a.@example.com",
        "a..b@example.com",
        "a@-example.com",
        "a@example-.com",
        "a@example..com",
        "\"quoted\"@example.com",
        "a@[127.0.0.1]",
        "a@example.com,other@example.com",
        "a@example.com;other@example.com",
    ] {
        assert!(EmailAddress::new(bad).is_err(), "accepted {bad:?}");
    }
    let long = format!("{}@example.com", "a".repeat(65));
    assert!(EmailAddress::new(&long).is_err());
    assert_eq!(
        EmailAddress::new("  Reader+News@Example.COM ")
            .unwrap()
            .as_str(),
        "reader+news@example.com"
    );
}

#[test]
fn mailchimp_datacenter_cannot_escape_the_host() {
    for bad in [
        "key",
        "key-",
        "key-us",
        "key-1",
        "key-us1.evil.com",
        "key-evil.com",
        "key-US1",
        "key-us123",
        "key-../us1",
    ] {
        assert!(Mailchimp::new(bad).is_err(), "accepted {bad}");
    }
    assert!(Mailchimp::new("abc-us1").is_ok());
    assert!(Mailchimp::new("abc-eu2").is_ok());
}

#[test]
fn mailcoach_endpoint_ssrf_shapes_are_refused() {
    for bad in [
        "http://mail.example.com",
        "https://169.254.169.254",
        "https://metadata.google.internal",
        "https://user:pass@mail.example.com",
        "https://mail.example.com?next=/admin",
        "https://mail.example.com#fragment",
        "https://mail.example.com/../admin",
        "ftp://mail.example.com",
        "mail.example.com",
        "https://intranet",
        "",
    ] {
        assert!(
            Mailcoach::new("token", bad).is_err(),
            "accepted endpoint {bad}"
        );
    }
    assert!(Mailcoach::new("token", "https://mail.example.com").is_ok());
    assert!(Mailcoach::new("token", "http://127.0.0.1:8000").is_ok());
    assert!(Mailcoach::new("token", "http://localhost:8000").is_ok());
}

#[test]
fn api_keys_never_appear_in_debug() {
    let mailchimp = Mailchimp::new("supersecretkey-us1").unwrap();
    assert!(!format!("{mailchimp:?}").contains("supersecretkey"));
    let brevo = Brevo::new("supersecretkey").unwrap();
    assert!(!format!("{brevo:?}").contains("supersecretkey"));
    let mailcoach = Mailcoach::new("supersecretkey", "https://mail.example.com").unwrap();
    assert!(!format!("{mailcoach:?}").contains("supersecretkey"));
    let newsletter = Newsletter::new(Arc::new(mailchimp));
    assert!(!format!("{newsletter:?}").contains("supersecretkey"));
}

#[tokio::test]
async fn provider_call_debug_redacts_credentials_and_body() {
    let fake = Arc::new(NewsletterFake::new());
    fake.queue_json(r#"{"email_address":"reader@example.com","status":"subscribed"}"#);
    let newsletter = Newsletter::new(Arc::new(
        Mailchimp::new("supersecretkey-us1")
            .unwrap()
            .with_transport(fake.clone()),
    ))
    .with_default_list("list1")
    .unwrap();
    newsletter.subscribe("reader@example.com").await.unwrap();
    let debug = format!("{:?}", fake.sent()[0]);
    assert!(!debug.contains("supersecretkey"));
    assert!(!debug.contains("reader@example.com"));
}

#[tokio::test]
async fn hostile_options_never_reach_the_network() {
    let fake = Arc::new(NewsletterFake::new());
    let newsletter = Newsletter::new(Arc::new(
        Mailchimp::new("abc-us1")
            .unwrap()
            .with_transport(fake.clone()),
    ))
    .with_default_list("list1")
    .unwrap();
    for options in [
        SubscribeOptions::new().first_name("Ada\r\nBcc: victim@example.com"),
        SubscribeOptions::new().tags(["<script>"]),
        SubscribeOptions::new().merge_field("BAD KEY!", "value"),
        SubscribeOptions::new().merge_field("KEY", "value\nwith newline"),
    ] {
        assert!(newsletter
            .subscribers()
            .subscribe("reader@example.com", &options)
            .await
            .is_err());
    }
    assert!(newsletter.subscribe("not-an-email").await.is_err());
    assert_eq!(fake.sent_count(), 0);
}

#[tokio::test]
async fn oversized_and_malformed_responses_fail_closed() {
    let fake = Arc::new(NewsletterFake::new());
    fake.queue([Ok(ProviderAnswer {
        status: 200,
        body: vec![b'x'; rupirate_newsletter::MAX_RESPONSE_BYTES + 1],
        retry_after_seconds: None,
    })]);
    fake.queue_json("not json at all");
    fake.queue_json(r#"{"email_address":"someone-else@example.com","status":"subscribed"}"#);
    fake.queue_json(r#"{"email_address":"reader@example.com","status":"weird-new-status"}"#);
    let newsletter = Newsletter::new(Arc::new(
        Mailchimp::new("abc-us1").unwrap().with_transport(fake),
    ))
    .with_default_list("list1")
    .unwrap();
    for _ in 0..3 {
        let error = newsletter
            .subscribe("reader@example.com")
            .await
            .unwrap_err();
        assert!(
            matches!(error, NewsletterError::MalformedResponse { .. }),
            "got {error:?}"
        );
    }
    // An unknown provider status is reported as unknown, never
    // upgraded to subscribed.
    let subscriber = newsletter.subscribe("reader@example.com").await.unwrap();
    assert!(!subscriber.status.is_subscribed());
}

#[tokio::test]
async fn mailcoach_lookup_mismatch_never_unsubscribes_a_stranger() {
    let fake = Arc::new(NewsletterFake::new());
    fake.queue_json(
        r#"{"data":[{"uuid":"sub-9","email":"victim@example.com","status":"subscribed"}]}"#,
    );
    let newsletter = Newsletter::new(Arc::new(
        Mailcoach::new("token", "https://mail.example.com")
            .unwrap()
            .with_transport(fake.clone()),
    ))
    .with_default_list("list-1")
    .unwrap();
    newsletter.unsubscribe("reader@example.com").await.unwrap();
    assert_eq!(
        fake.sent_count(),
        1,
        "only the lookup ran; no unsubscribe call for the stranger"
    );
}

#[tokio::test]
async fn no_default_list_fails_closed() {
    let fake = Arc::new(NewsletterFake::new());
    let newsletter = Newsletter::new(Arc::new(
        Mailchimp::new("abc-us1")
            .unwrap()
            .with_transport(fake.clone()),
    ));
    assert!(matches!(
        newsletter
            .subscribe("reader@example.com")
            .await
            .unwrap_err(),
        NewsletterError::Configuration(_)
    ));
    assert_eq!(fake.sent_count(), 0);
}
