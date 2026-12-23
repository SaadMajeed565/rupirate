//! Regression tests from the 2026-12-23 wild-attacker audit (group C).

use std::sync::Arc;

use rupirate_newsletter::{
    Brevo, Mailchimp, Mailcoach, MailerLite, Newsletter, NewsletterFake, SubscribeOptions,
};

#[test]
fn mailcoach_endpoint_rejects_translated_metadata_and_private_shapes() {
    for bad in [
        "https://[::ffff:127.0.0.1]",
        "https://[::ffff:169.254.169.254]",
        "https://metadata.google.internal.",
        "https://169.254.169.254.",
        "https://127.1",
        "https://0x7f.0.0.1",
        "https://10.0.0.5",
        "https://192.168.1.10",
        "https://mail.example.com:99999",
        "https://mail.example.com/%2e%2e/admin",
        "https://mail_example.com",
    ] {
        assert!(
            Mailcoach::new("token", bad).is_err(),
            "accepted endpoint {bad}"
        );
    }
    assert!(Mailcoach::new("token", "https://mail.example.com").is_ok());
    assert!(Mailcoach::new("token", "http://127.0.0.1:8000").is_ok());
}

#[tokio::test]
async fn mailchimp_double_opt_in_does_not_demote_existing_member() {
    // PUT with an explicit status=pending demotes an already
    // subscribed member when anyone submits their address to a
    // double-opt-in form. The upsert must only set status_if_new.
    let fake = Arc::new(NewsletterFake::new());
    fake.queue_json(r#"{"id":"abc","email_address":"reader@example.com","status":"subscribed"}"#);
    let newsletter = Newsletter::new(Arc::new(
        Mailchimp::new("abc-us1")
            .unwrap()
            .with_transport(fake.clone()),
    ))
    .with_default_list("list1")
    .unwrap();
    let subscriber = newsletter
        .subscribe_pending("reader@example.com")
        .await
        .unwrap();
    assert_eq!(
        subscriber.status,
        rupirate_newsletter::SubscriberStatus::Subscribed
    );
    let body = fake.sent()[0].body().unwrap().clone();
    assert_eq!(body["status_if_new"], "pending");
    assert!(
        body.get("status").is_none(),
        "double opt-in upsert carried an explicit status: {body}"
    );
}

#[tokio::test]
async fn hostile_names_never_reach_the_provider() {
    let fake = Arc::new(NewsletterFake::new());
    let newsletter = Newsletter::new(Arc::new(
        Mailchimp::new("abc-us1")
            .unwrap()
            .with_transport(fake.clone()),
    ))
    .with_default_list("list1")
    .unwrap();
    let options = SubscribeOptions::new().first_name("<svg onload=alert(1)>");
    assert!(newsletter
        .subscribers()
        .subscribe("reader@example.com", &options)
        .await
        .is_err());
    assert_eq!(fake.sent_count(), 0);
}

#[tokio::test]
async fn provider_response_without_email_is_not_the_subscriber() {
    let fake = Arc::new(NewsletterFake::new());
    fake.queue_json(r#"{"data":{"id":"42","status":"active","groups":[{"id":"group1"}]}}"#);
    let newsletter = Newsletter::new(Arc::new(
        MailerLite::new("key").unwrap().with_transport(fake.clone()),
    ))
    .with_default_list("group1")
    .unwrap();
    assert!(
        newsletter
            .subscribers()
            .get("reader@example.com")
            .await
            .is_err(),
        "response with no email was handed back as the requested subscriber"
    );
}

#[tokio::test]
async fn mailerlite_get_without_group_membership_is_not_on_the_list() {
    let fake = Arc::new(NewsletterFake::new());
    fake.queue_json(r#"{"data":{"id":"42","email":"reader@example.com","status":"active"}}"#);
    let newsletter = Newsletter::new(Arc::new(
        MailerLite::new("key").unwrap().with_transport(fake.clone()),
    ))
    .with_default_list("group1")
    .unwrap();
    let found = newsletter.subscribers().get("reader@example.com").await;
    assert!(
        matches!(found, Ok(None)) || found.is_err(),
        "missing groups field proved list membership: {found:?}"
    );
}

#[test]
fn mailcoach_endpoint_rejects_special_ipv6_ranges() {
    for bad in [
        "https://[::127.0.0.1]",       // IPv4-compatible loopback
        "https://[::169.254.169.254]", // IPv4-compatible metadata
        "https://[2001::1]",           // Teredo
        "https://[2001:2::1]",         // benchmarking
        "https://[2001:20::1]",        // ORCHID
        "https://[100::1]",            // discard-only
        "https://[5f00::1]",           // SRv6 SIDs
        "https://[3fff::1]",           // documentation
    ] {
        assert!(
            Mailcoach::new("token", bad).is_err(),
            "accepted endpoint {bad}"
        );
    }
}

#[tokio::test]
async fn double_opt_in_never_writes_profile_or_tags() {
    // Mailchimp: no merge fields, and no tags call, on DOI.
    let fake = Arc::new(NewsletterFake::new());
    fake.queue_json(r#"{"id":"abc","email_address":"reader@example.com","status":"subscribed"}"#);
    let newsletter = Newsletter::new(Arc::new(
        Mailchimp::new("abc-us1")
            .unwrap()
            .with_transport(fake.clone()),
    ))
    .with_default_list("list1")
    .unwrap();
    newsletter
        .subscribers()
        .subscribe(
            "reader@example.com",
            &SubscribeOptions::new()
                .double_opt_in(true)
                .first_name("Attacker")
                .tags(["poisoned"]),
        )
        .await
        .unwrap();
    let sent = fake.sent();
    assert_eq!(sent.len(), 1, "double opt-in made a tags call");
    let body = sent[0].body().unwrap();
    assert!(body.get("merge_fields").is_none(), "{body}");
    assert_eq!(body["status_if_new"], "pending");

    // Mailcoach: no name, tags, or extra attributes on DOI.
    let fake = Arc::new(NewsletterFake::new());
    fake.queue_json(
        r#"{"data":{"uuid":"sub-1","email":"reader@example.com","status":"subscribed"}}"#,
    );
    let newsletter = Newsletter::new(Arc::new(
        Mailcoach::new("mc-token", "https://mail.example.com")
            .unwrap()
            .with_transport(fake.clone()),
    ))
    .with_default_list("list-1")
    .unwrap();
    newsletter
        .subscribers()
        .subscribe(
            "reader@example.com",
            &SubscribeOptions::new()
                .double_opt_in(true)
                .first_name("Attacker")
                .tags(["poisoned"]),
        )
        .await
        .unwrap();
    let body = fake.sent()[0].body().unwrap().clone();
    for field in ["first_name", "last_name", "tags", "extra_attributes"] {
        assert!(body.get(field).is_none(), "{field} sent on DOI: {body}");
    }
    assert_eq!(body["skip_confirmation"], false);
}

#[tokio::test]
async fn mailerlite_double_opt_in_leaves_an_existing_subscriber_untouched() {
    // An existing active subscriber: the DOI submission must not
    // demote them to unconfirmed or rewrite their fields. Only
    // the lookup goes out.
    let fake = Arc::new(NewsletterFake::new());
    fake.queue_json(
        r#"{"data":{"id":"42","email":"reader@example.com","status":"active","fields":{"name":"Ada"},"groups":[{"id":"other"}]}}"#,
    );
    let newsletter = Newsletter::new(Arc::new(
        MailerLite::new("key").unwrap().with_transport(fake.clone()),
    ))
    .with_default_list("group1")
    .unwrap();
    let subscriber = newsletter
        .subscribers()
        .subscribe(
            "reader@example.com",
            &SubscribeOptions::new()
                .double_opt_in(true)
                .first_name("Attacker"),
        )
        .await
        .unwrap();
    assert_eq!(
        subscriber.status,
        rupirate_newsletter::SubscriberStatus::Subscribed
    );
    assert_eq!(subscriber.first_name.as_deref(), Some("Ada"));
    let sent = fake.sent();
    assert_eq!(sent.len(), 1, "existing subscriber was written to");
    assert_eq!(sent[0].method(), "GET");
}

#[tokio::test]
async fn brevo_double_opt_in_sends_no_attributes() {
    use rupirate_newsletter::ProviderAnswer;
    let fake = Arc::new(NewsletterFake::new());
    fake.queue([Ok(ProviderAnswer::with_status(201, ""))]);
    let newsletter = Newsletter::new(Arc::new(
        Brevo::new("brevo-key")
            .unwrap()
            .with_double_opt_in(3, "https://example.com/confirmed")
            .unwrap()
            .with_transport(fake.clone()),
    ))
    .with_default_list("7")
    .unwrap();
    let subscriber = newsletter
        .subscribers()
        .subscribe(
            "reader@example.com",
            &SubscribeOptions::new()
                .double_opt_in(true)
                .first_name("Attacker"),
        )
        .await
        .unwrap();
    assert!(subscriber.first_name.is_none());
    let body = fake.sent()[0].body().unwrap().clone();
    assert!(body.get("attributes").is_none(), "{body}");
}
