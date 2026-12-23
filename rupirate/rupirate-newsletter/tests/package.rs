use std::sync::Arc;

use rupirate_newsletter::{
    Brevo, ListId, Mailchimp, Mailcoach, MailerLite, Newsletter, NewsletterError, NewsletterFake,
    ProviderAnswer, SubscribeOptions, SubscriberStatus,
};

fn mailchimp(fake: Arc<NewsletterFake>) -> Newsletter {
    Newsletter::new(Arc::new(
        Mailchimp::new("test-api-key-us1")
            .unwrap()
            .with_transport(fake),
    ))
    .with_default_list("a1b2c3d4e5")
    .unwrap()
}

#[tokio::test]
async fn mailchimp_double_opt_in_subscribe_is_pending() {
    let fake = Arc::new(NewsletterFake::new());
    fake.queue_json(
        r#"{"id":"abc","email_address":"reader@example.com","status":"pending","merge_fields":{"FNAME":"Ada"}}"#,
    );
    let newsletter = mailchimp(fake.clone());
    let subscriber = newsletter
        .subscribers()
        .subscribe(
            "Reader@Example.com",
            &SubscribeOptions::new()
                .double_opt_in(true)
                .first_name("Ada"),
        )
        .await
        .unwrap();
    assert_eq!(subscriber.status, SubscriberStatus::Pending);
    assert!(!subscriber.status.is_subscribed());
    assert_eq!(subscriber.email.as_str(), "reader@example.com");

    let sent = fake.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method(), "PUT");
    assert!(sent[0]
        .url()
        .starts_with("https://us1.api.mailchimp.com/3.0/lists/a1b2c3d4e5/members/"));
    assert!(!sent[0].url().contains("test-api-key"));
    let body = sent[0].body().unwrap();
    // Double opt-in never carries an explicit status: that
    // would demote an already subscribed member.
    assert!(body.get("status").is_none());
    assert_eq!(body["status_if_new"], "pending");
    // No profile data on double opt-in: it would overwrite an
    // existing member's merge fields before confirmation.
    assert!(body.get("merge_fields").is_none());
}

#[tokio::test]
async fn mailchimp_unsubscribe_patches_status_and_is_idempotent() {
    let fake = Arc::new(NewsletterFake::new());
    fake.queue([Ok(ProviderAnswer::with_status(404, "{}"))]);
    let newsletter = mailchimp(fake.clone());
    newsletter.unsubscribe("reader@example.com").await.unwrap();
    let sent = fake.sent();
    assert_eq!(sent[0].method(), "PATCH");
    assert_eq!(sent[0].body().unwrap()["status"], "unsubscribed");
}

#[tokio::test]
async fn mailchimp_get_missing_is_none_and_tags_round_trip() {
    let fake = Arc::new(NewsletterFake::new());
    fake.queue([Ok(ProviderAnswer::with_status(404, "{}"))]);
    fake.queue_json("{}");
    let newsletter = mailchimp(fake.clone());
    assert!(newsletter
        .subscribers()
        .get("nobody@example.com")
        .await
        .unwrap()
        .is_none());
    newsletter
        .subscribers()
        .add_tags("reader@example.com", &["beta", "beta"])
        .await
        .unwrap();
    let sent = fake.sent();
    assert!(sent[1].url().ends_with("/tags"));
    assert_eq!(sent[1].body().unwrap()["tags"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn mailerlite_subscribe_and_unsupported_tags() {
    let fake = Arc::new(NewsletterFake::new());
    // Double opt-in looks first: only a new address is created
    // unconfirmed, an existing one is left untouched.
    fake.queue([Ok(ProviderAnswer::with_status(404, "{}"))]);
    fake.queue_json(
        r#"{"data":{"id":"42","email":"reader@example.com","status":"unconfirmed","fields":{"name":"Ada"},"groups":[{"id":"group1"}]}}"#,
    );
    let newsletter = Newsletter::new(Arc::new(
        MailerLite::new("ml-key")
            .unwrap()
            .with_transport(fake.clone()),
    ))
    .with_default_list("group1")
    .unwrap();
    let subscriber = newsletter
        .subscribe_pending("reader@example.com")
        .await
        .unwrap();
    assert_eq!(subscriber.status, SubscriberStatus::Pending);
    let sent = fake.sent();
    assert_eq!(sent[0].method(), "GET");
    assert_eq!(
        sent[1].url(),
        "https://connect.mailerlite.com/api/subscribers"
    );
    assert_eq!(sent[1].body().unwrap()["status"], "unconfirmed");
    assert_eq!(sent[1].header("authorization"), Some("Bearer ml-key"));

    let error = newsletter
        .subscribers()
        .add_tags("reader@example.com", &["beta"])
        .await
        .unwrap_err();
    assert!(matches!(error, NewsletterError::Unsupported { .. }));
    assert_eq!(
        fake.sent_count(),
        2,
        "unsupported tags never reach the network"
    );
}

#[tokio::test]
async fn brevo_double_opt_in_needs_configuration() {
    let fake = Arc::new(NewsletterFake::new());
    let newsletter = Newsletter::new(Arc::new(
        Brevo::new("brevo-key")
            .unwrap()
            .with_transport(fake.clone()),
    ))
    .with_default_list("7")
    .unwrap();
    let error = newsletter
        .subscribe_pending("reader@example.com")
        .await
        .unwrap_err();
    assert!(matches!(error, NewsletterError::Configuration(_)));
    assert_eq!(fake.sent_count(), 0);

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
        .subscribe_pending("reader@example.com")
        .await
        .unwrap();
    assert_eq!(subscriber.status, SubscriberStatus::Pending);
    let sent = fake.sent();
    assert!(sent[0].url().ends_with("/contacts/doubleOptinConfirmation"));
    assert_eq!(sent[0].header("api-key"), Some("brevo-key"));
    assert_eq!(sent[0].body().unwrap()["includeListIds"][0], 7);
}

#[tokio::test]
async fn brevo_get_checks_list_membership() {
    let fake = Arc::new(NewsletterFake::new());
    fake.queue_json(
        r#"{"id":9,"email":"reader@example.com","listIds":[2,3],"emailBlacklisted":false,"attributes":{"FIRSTNAME":"Ada"}}"#,
    );
    let newsletter = Newsletter::new(Arc::new(
        Brevo::new("brevo-key").unwrap().with_transport(fake),
    ))
    .with_default_list("7")
    .unwrap();
    assert!(newsletter
        .subscribers()
        .get("reader@example.com")
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn mailcoach_subscribe_unsubscribe_and_lists() {
    let fake = Arc::new(NewsletterFake::new());
    fake.queue_json(
        r#"{"data":{"uuid":"sub-1","email":"reader@example.com","status":"unconfirmed","tags":["beta"]}}"#,
    );
    fake.queue_json(
        r#"{"data":[{"uuid":"sub-1","email":"reader@example.com","status":"unconfirmed"}]}"#,
    );
    fake.queue_json("{}");
    fake.queue_json(r#"{"data":[{"uuid":"list-1","name":"Weekly","subscribers_count":12}]}"#);
    let newsletter = Newsletter::new(Arc::new(
        Mailcoach::new("mc-token", "https://mail.example.com")
            .unwrap()
            .with_transport(fake.clone()),
    ))
    .with_default_list("list-1")
    .unwrap();
    let subscriber = newsletter
        .subscribers()
        .subscribe(
            "reader@example.com",
            &SubscribeOptions::new().double_opt_in(true).tags(["beta"]),
        )
        .await
        .unwrap();
    assert_eq!(subscriber.status, SubscriberStatus::Pending);
    assert_eq!(subscriber.tags, vec!["beta".to_string()]);
    newsletter.unsubscribe("reader@example.com").await.unwrap();
    let lists = newsletter.lists().all().await.unwrap();
    assert_eq!(lists[0].name, "Weekly");
    assert_eq!(lists[0].member_count, Some(12));

    let sent = fake.sent();
    assert_eq!(
        sent[0].url(),
        "https://mail.example.com/api/email-lists/list-1/subscribers"
    );
    assert_eq!(sent[0].body().unwrap()["skip_confirmation"], false);
    assert!(sent[2].url().ends_with("/subscribers/sub-1/unsubscribe"));
}

#[tokio::test]
async fn provider_errors_do_not_echo_bodies() {
    let fake = Arc::new(NewsletterFake::new());
    fake.queue([Ok(ProviderAnswer::with_status(
        400,
        r#"{"title":"Invalid Resource","detail":"reader@example.com is already a list member, key test-api-key"}"#,
    ))]);
    let newsletter = mailchimp(fake);
    let error = newsletter
        .subscribe("reader@example.com")
        .await
        .unwrap_err();
    let text = format!("{error} {error:?}");
    assert!(!text.contains("reader@example.com"));
    assert!(!text.contains("test-api-key"));
    assert!(matches!(
        error,
        NewsletterError::Provider { status: 400, .. }
    ));
}

#[tokio::test]
async fn rate_limit_carries_retry_after() {
    let fake = Arc::new(NewsletterFake::new());
    fake.queue([Ok(ProviderAnswer {
        status: 429,
        body: b"{}".to_vec(),
        retry_after_seconds: Some(30),
    })]);
    let newsletter = mailchimp(fake);
    let error = newsletter
        .subscribe("reader@example.com")
        .await
        .unwrap_err();
    assert!(error.is_retryable());
    assert!(matches!(
        error,
        NewsletterError::RateLimited {
            retry_after_seconds: Some(30),
            ..
        }
    ));
}

#[test]
fn list_id_validation() {
    assert!(ListId::new("a1b2-c3_d4").is_ok());
    assert!(ListId::new("../etc").is_err());
    assert!(ListId::new("a/b").is_err());
    assert!(ListId::new("").is_err());
}
