use laravel::http::client;
use laravel::Application;
use rupirate_mailcoach_sdk::{
    ApiErrorKind, CreateCampaign, CreateSubscriber, Error, ListOptions, Mailcoach,
    MailcoachServiceProvider, Paginated, RetryAfter, Subscriber,
};
use serde_json::{json, Value};
use std::time::Duration;

/// Minimal test application: testing env, Mailcoach credentials, and
/// the provider.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("MAILCOACH_URL", "https://my-app.mailcoach.app/api")
        .with_env("MAILCOACH_API_TOKEN", "test-token")
        .with_providers(|providers| {
            providers.add(MailcoachServiceProvider);
        })
        .create()
}

/// Legacy mailer-style configuration: bare domain only, no URL.
fn create_domain_only() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("MAILCOACH_DOMAIN", "my-app.mailcoach.app")
        .with_env("MAILCOACH_API_TOKEN", "test-token")
        .with_providers(|providers| {
            providers.add(MailcoachServiceProvider);
        })
        .create()
}

/// All three endpoint forms set: api_base_url wins over url over domain.
fn create_all_endpoint_forms() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("MAILCOACH_URL", "https://url.example/api")
        .with_env("MAILCOACH_DOMAIN", "domain.example")
        .with_env("MAILCOACH_API_BASE_URL", "https://base.example/mailcoach")
        .with_env("MAILCOACH_API_TOKEN", "test-token")
        .with_providers(|providers| {
            providers.add(MailcoachServiceProvider);
        })
        .create()
}

fn options() -> ListOptions {
    ListOptions::default()
}

/// The fake's recorded requests as (method, url, body) triples.
fn sent(http: &client::HttpFake) -> Vec<(String, String, Value)> {
    http.sent()
        .iter()
        .map(|request| {
            let body = request.body();
            let value = if body.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(body)
                    .unwrap_or(Value::String(String::from_utf8_lossy(body).into_owned()))
            };
            (
                request.method().to_string(),
                request.url().to_string(),
                value,
            )
        })
        .collect()
}

#[laravel::test(app = create)]
async fn email_lists_are_paginated(app: Application) {
    let _http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(json!({
            "data": [
                { "uuid": "list-1", "name": "Newsletter", "active_subscribers_count": 42, "default_reply_to_mail": "reply@example.com" },
                { "uuid": "list-2", "name": "Product updates" }
            ],
            "links": {
                "next": "https://my-app.mailcoach.app/api/email-lists?page=2",
                "prev": null
            },
            "meta": { "current_page": 1, "last_page": 2, "per_page": 15, "total": 16 }
        })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let lists = mailcoach.lists_api().all(&options()).await.unwrap();
    assert_eq!(lists.data.len(), 2);
    assert_eq!(lists.data[0].name, "Newsletter");
    assert_eq!(lists.data[0].active_subscribers_count, 42);
    assert_eq!(
        lists.data[0].default_reply_to_mail.as_deref(),
        Some("reply@example.com")
    );
    assert_eq!(lists.meta.total, 16);
    assert_eq!(lists.total(), 16);
    assert_eq!(lists.current_page(), 1);
    assert_eq!(
        lists.next_url(),
        Some("https://my-app.mailcoach.app/api/email-lists?page=2")
    );
    assert!(lists.prev_url().is_none());
}

#[laravel::test(app = create)]
async fn create_and_fetch_subscriber(app: Application) {
    let _http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(json!({
            "data": {
                "uuid": "sub-1",
                "email_list_uuid": "list-1",
                "email": "john@example.com",
                "first_name": "John",
                "status": "subscribed",
                "tags": ["newsletter"],
                "subscribed_at": "2026-12-01T10:00:00Z",
                "unsubscribed_at": null,
                "future_field": "kept"
            }
        })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let subscriber = mailcoach
        .subscribers_api()
        .create(
            "list-1",
            CreateSubscriber::new("john@example.com").first_name("John"),
        )
        .await
        .unwrap();
    assert_eq!(subscriber.email, "john@example.com");
    assert_eq!(subscriber.status.as_deref(), Some("subscribed"));
    assert_eq!(subscriber.tags, vec!["newsletter"]);
    assert_eq!(subscriber.email_list_uuid.as_deref(), Some("list-1"));
    assert!(subscriber.is_subscribed());
    assert!(!subscriber.is_unconfirmed());
    // Unknown fields survive in `extra`.
    assert_eq!(subscriber.extra.get("future_field"), Some(&json!("kept")));

    let fetched = mailcoach.subscribers_api().get("sub-1").await.unwrap();
    assert_eq!(fetched.uuid, "sub-1");
}

#[laravel::test(app = create)]
async fn create_subscriber_body_keeps_false_options(app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(json!({ "data": { "uuid": "sub-1", "email": "j@example.com" } })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    mailcoach
        .subscribers_api()
        .create(
            "list-1",
            CreateSubscriber::new("j@example.com")
                .tag("news")
                .extra_attribute("plan", json!("pro"))
                .skip_confirmation(false)
                .strict(true),
        )
        .await
        .unwrap();

    let requests = sent(&http);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].0, "POST");
    assert_eq!(
        requests[0].1,
        "https://my-app.mailcoach.app/api/email-lists/list-1/subscribers"
    );
    // A `false` option is sent unchanged, not omitted.
    assert_eq!(requests[0].2["skip_confirmation"], json!(false));
    assert_eq!(requests[0].2["strict"], json!(true));
    assert_eq!(requests[0].2["tags"], json!(["news"]));
    assert_eq!(requests[0].2["extra_attributes"]["plan"], json!("pro"));
}

#[laravel::test(app = create)]
async fn campaign_lifecycle(app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(json!({
            "data": {
                "uuid": "camp-1",
                "name": "November newsletter",
                "subject": "News from us",
                "status": "draft",
                "webview_html": "<p>hi</p>",
                "open_rate": 0.5
            }
        })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let campaign = mailcoach
        .campaigns_api()
        .create(CreateCampaign {
            subject: Some("News from us".into()),
            ..CreateCampaign::new("November newsletter", "list-1")
        })
        .await
        .unwrap();
    assert_eq!(campaign.name, "November newsletter");
    assert_eq!(campaign.status.as_deref(), Some("draft"));
    assert_eq!(campaign.webview_html.as_deref(), Some("<p>hi</p>"));
    assert_eq!(campaign.open_rate, 0.5);

    // Test-send to several addresses joins them with a comma.
    mailcoach
        .campaigns_api()
        .send_test("camp-1", &["john@example.com", "jane@example.com"])
        .await
        .unwrap();
    mailcoach.campaigns_api().send("camp-1").await.unwrap();
    mailcoach.campaigns_api().delete("camp-1").await.unwrap();

    let requests = sent(&http);
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[1].0, "POST");
    assert_eq!(
        requests[1].1,
        "https://my-app.mailcoach.app/api/campaigns/camp-1/send-test"
    );
    assert_eq!(
        requests[1].2["email"],
        json!("john@example.com,jane@example.com")
    );
    assert_eq!(
        requests[2].1,
        "https://my-app.mailcoach.app/api/campaigns/camp-1/send"
    );
    assert_eq!(requests[3].0, "DELETE");
    assert_eq!(
        requests[3].1,
        "https://my-app.mailcoach.app/api/campaigns/camp-1"
    );
}

#[laravel::test(app = create)]
async fn action_endpoints_accept_empty_bodies(app: Application) {
    // The real API may answer confirm/unsubscribe/tags with an empty 200.
    let _http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().status(200).body(""),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    mailcoach.subscribers_api().confirm("sub-1").await.unwrap();
    mailcoach
        .subscribers_api()
        .unsubscribe("sub-1")
        .await
        .unwrap();
    mailcoach
        .subscribers_api()
        .resubscribe("sub-1")
        .await
        .unwrap();
    mailcoach
        .subscribers_api()
        .resend_confirmation("sub-1")
        .await
        .unwrap();
    mailcoach
        .subscribers_api()
        .add_tags("sub-1", &["a"])
        .await
        .unwrap();
    mailcoach
        .subscribers_api()
        .remove_tags("sub-1", &["a"])
        .await
        .unwrap();
    mailcoach
        .lists_api()
        .unsubscribe_email("list-1", "john@example.com")
        .await
        .unwrap();
    mailcoach
        .automations_api()
        .trigger("auto-1", &["sub-1"])
        .await
        .unwrap();
}

#[laravel::test(app = create)]
async fn tags_use_the_documented_endpoints(app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(json!({ "data": { "uuid": "sub-1", "email": "j@example.com" } })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    mailcoach
        .subscribers_api()
        .add_tags("sub-1", &["foo", "bar"])
        .await
        .unwrap();
    mailcoach
        .subscribers_api()
        .remove_tags("sub-1", &["foo"])
        .await
        .unwrap();

    let requests = sent(&http);
    assert_eq!(requests.len(), 2);
    // Not add-tags / remove-tags: the API uses POST/DELETE .../tags.
    assert_eq!(requests[0].0, "POST");
    assert_eq!(
        requests[0].1,
        "https://my-app.mailcoach.app/api/subscribers/sub-1/tags"
    );
    assert_eq!(requests[0].2["tags"], json!(["foo", "bar"]));
    assert_eq!(requests[1].0, "DELETE");
    assert_eq!(
        requests[1].1,
        "https://my-app.mailcoach.app/api/subscribers/sub-1/tags"
    );
    assert_eq!(requests[1].2["tags"], json!(["foo"]));
}

#[laravel::test(app = create)]
async fn find_by_email_encodes_plus_and_returns_none_when_empty(app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(json!({ "data": [], "links": {}, "meta": { "total": 0 } })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let found = mailcoach
        .subscribers_api()
        .find_by_email("list-1", "john+news@example.com")
        .await
        .unwrap();
    assert!(found.is_none());

    let requests = sent(&http);
    assert_eq!(requests.len(), 1);
    // `+` stays `%2B`, `@` becomes `%40`: encoded once.
    assert_eq!(
        requests[0].1,
        "https://my-app.mailcoach.app/api/email-lists/list-1/subscribers?filter%5Bemail%5D=john%2Bnews%40example.com"
    );
}

#[laravel::test(app = create)]
async fn templates_crud(app: Application) {
    let template_body = json!({
        "data": { "uuid": "tpl-1", "name": "Receipt", "html": "<p>hi</p>" }
    });
    let list_body = json!({
        "data": [{ "uuid": "tpl-1", "name": "Receipt", "html": "<p>hi</p>" }],
        "links": {},
        "meta": { "total": 1 }
    });
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::sequence()
            .push(client::response().json(template_body.clone()))
            .push(client::response().json(template_body.clone()))
            .push(client::response().json(template_body.clone()))
            .push(client::response().json(list_body))
            .push(client::response().json(template_body)),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let template = mailcoach
        .templates_api()
        .create(json!({ "name": "Receipt", "html": "<p>hi</p>" }))
        .await
        .unwrap();
    assert_eq!(template.name, "Receipt");
    assert_eq!(template.html.as_deref(), Some("<p>hi</p>"));
    let fetched = mailcoach.templates_api().get("tpl-1").await.unwrap();
    assert_eq!(fetched.uuid, "tpl-1");
    mailcoach
        .templates_api()
        .update("tpl-1", json!({ "name": "Receipt v2" }))
        .await
        .unwrap();
    let listed = mailcoach.templates_api().all(&options()).await.unwrap();
    assert_eq!(listed.data.len(), 1);
    mailcoach.templates_api().delete("tpl-1").await.unwrap();

    let requests = sent(&http);
    assert_eq!(requests[0].0, "POST");
    assert_eq!(requests[0].1, "https://my-app.mailcoach.app/api/templates");
    assert_eq!(requests[1].0, "GET");
    assert_eq!(requests[2].0, "PUT");
    assert_eq!(requests[3].0, "GET");
    assert_eq!(requests[4].0, "DELETE");
}

#[laravel::test(app = create)]
async fn automation_mails_crud(app: Application) {
    let mail_body = json!({
        "data": {
            "uuid": "am-1",
            "name": "Welcome",
            "subject": "Welcome!",
            "open_count": 3,
            "open_rate": 0.25
        }
    });
    let list_body = json!({
        "data": [{
            "uuid": "am-1",
            "name": "Welcome",
            "subject": "Welcome!",
            "open_count": 3,
            "open_rate": 0.25
        }],
        "links": {},
        "meta": { "total": 1 }
    });
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::sequence()
            .push(client::response().json(mail_body.clone()))
            .push(client::response().json(mail_body.clone()))
            .push(client::response().json(mail_body.clone()))
            .push(client::response().json(list_body))
            .push(client::response().json(mail_body)),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let mail = mailcoach
        .automation_mails_api()
        .create(json!({ "name": "Welcome" }))
        .await
        .unwrap();
    assert_eq!(mail.name.as_deref(), Some("Welcome"));
    assert_eq!(mail.open_count, 3);
    assert_eq!(mail.open_rate, 0.25);
    mailcoach
        .automation_mails_api()
        .update("am-1", json!({ "subject": "Welcome!" }))
        .await
        .unwrap();
    mailcoach.automation_mails_api().get("am-1").await.unwrap();
    let listed = mailcoach
        .automation_mails_api()
        .all(&options())
        .await
        .unwrap();
    assert_eq!(listed.data.len(), 1);
    mailcoach
        .automation_mails_api()
        .delete("am-1")
        .await
        .unwrap();

    let requests = sent(&http);
    assert_eq!(
        requests[0].1,
        "https://my-app.mailcoach.app/api/automation-mails"
    );
    assert_eq!(requests[1].0, "PUT");
    assert_eq!(requests[2].0, "GET");
    assert_eq!(requests[4].0, "DELETE");
}

#[laravel::test(app = create)]
async fn transactional_mails(app: Application) {
    let mail_body = json!({
        "data": {
            "uuid": "tm-1",
            "subject": "Receipt",
            "from": "sender@example.com",
            "to": "reader@example.com",
            "body": "hello",
            "html": "<p>hello</p>"
        }
    });
    let mail_list = json!({
        "data": [{
            "uuid": "tm-1",
            "subject": "Receipt",
            "from": "sender@example.com",
            "to": "reader@example.com",
            "body": "hello",
            "html": "<p>hello</p>"
        }],
        "links": {},
        "meta": { "total": 1 }
    });
    let template_list = json!({
        "data": [{
            "uuid": "tmt-1",
            "name": "Receipt",
            "to": "reader@example.com",
            "subject": "Receipt",
            "html": "<p>hello</p>",
            "store_mail": true
        }],
        "links": {},
        "meta": { "total": 1 }
    });
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::sequence()
            .push(client::response().json(json!({ "uuid": "mock-mail-uuid" })))
            .push(client::response().json(mail_body))
            .push(client::response().json(mail_list))
            .push(client::response().json(template_list)),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    mailcoach
        .transactional_api()
        .send(json!({
            "mail_name": "receipt",
            "from": "sender@example.com",
            "to": "reader@example.com",
            "replacements": { "name": "Reader" },
            "store": false
        }))
        .await
        .unwrap();
    let mail = mailcoach.transactional_api().get("tm-1").await.unwrap();
    assert_eq!(mail.subject, "Receipt");
    let listed = mailcoach.transactional_api().all(&options()).await.unwrap();
    assert_eq!(listed.data.len(), 1);
    let templates = mailcoach
        .transactional_api()
        .templates(&options())
        .await
        .unwrap();
    assert_eq!(templates.data.len(), 1);

    let requests = sent(&http);
    assert_eq!(
        requests[0].1,
        "https://my-app.mailcoach.app/api/transactional-mails/send"
    );
    assert_eq!(requests[0].2["mail_name"], json!("receipt"));
    assert_eq!(requests[0].2["store"], json!(false));
    assert_eq!(
        requests[1].1,
        "https://my-app.mailcoach.app/api/transactional-mails/tm-1"
    );
}

#[laravel::test(app = create)]
async fn campaign_statistics(app: Application) {
    let _http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(json!({
            "data": [{ "uuid": "c-1", "url": "https://example.com", "click_count": 5, "unique_click_count": 4 }],
            "links": {},
            "meta": { "total": 1 }
        })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let opens = mailcoach
        .campaigns_api()
        .opens("camp-1", &options())
        .await
        .unwrap();
    assert_eq!(opens.data.len(), 1);
    let clicks = mailcoach
        .campaigns_api()
        .clicks("camp-1", &options())
        .await
        .unwrap();
    assert_eq!(clicks.data[0].click_count, 5);
    assert_eq!(clicks.data[0].unique_click_count, 4);
    let unsubs = mailcoach
        .campaigns_api()
        .unsubscribes("camp-1", &options())
        .await
        .unwrap();
    assert_eq!(unsubs.data.len(), 1);
    let bounces = mailcoach
        .campaigns_api()
        .bounces("camp-1", &options())
        .await
        .unwrap();
    assert_eq!(bounces.data.len(), 1);
}

#[laravel::test(app = create)]
async fn list_tags_crud(app: Application) {
    let tag_body = json!({
        "data": { "uuid": "tag-1", "name": "vip", "email_list_uuid": "list-1" }
    });
    let tag_list = json!({
        "data": [{ "uuid": "tag-1", "name": "vip", "email_list_uuid": "list-1" }],
        "links": {},
        "meta": { "total": 1 }
    });
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::sequence()
            .push(client::response().json(tag_body.clone()))
            .push(client::response().json(tag_body.clone()))
            .push(client::response().json(tag_body.clone()))
            .push(client::response().json(tag_list))
            .push(client::response().json(tag_body)),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let tag = mailcoach
        .lists_api()
        .add_tag("list-1", json!({ "name": "vip" }))
        .await
        .unwrap();
    assert_eq!(tag.name, "vip");
    mailcoach
        .lists_api()
        .update_tag("list-1", "tag-1", json!({ "name": "vip2" }))
        .await
        .unwrap();
    mailcoach.lists_api().tag("list-1", "tag-1").await.unwrap();
    mailcoach
        .lists_api()
        .tags("list-1", &options())
        .await
        .unwrap();
    mailcoach
        .lists_api()
        .delete_tag("list-1", "tag-1")
        .await
        .unwrap();

    let requests = sent(&http);
    assert_eq!(requests[0].0, "POST");
    assert_eq!(
        requests[0].1,
        "https://my-app.mailcoach.app/api/email-lists/list-1/tags"
    );
    assert_eq!(requests[1].0, "PUT");
    assert_eq!(requests[2].0, "GET");
    assert_eq!(requests[3].0, "GET");
    assert_eq!(requests[4].0, "DELETE");
}

#[laravel::test(app = create)]
async fn next_and_previous_pages_follow_links(app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(json!({
            "data": [{ "uuid": "list-1", "name": "Newsletter" }],
            "links": {
                "next": "https://my-app.mailcoach.app/api/email-lists?page=2",
                "prev": "https://my-app.mailcoach.app/api/email-lists?page=1"
            },
            "meta": { "current_page": 1, "last_page": 2, "per_page": 15, "total": 16 }
        })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let page = mailcoach.lists_api().all(&options()).await.unwrap();
    let next = mailcoach.next_page(&page).await.unwrap();
    assert!(next.is_some());
    let prev = mailcoach.previous_page(&page).await.unwrap();
    assert!(prev.is_some());

    let requests = sent(&http);
    assert_eq!(requests.len(), 3);
    assert!(requests[1].1.contains("page=2"));
    assert!(requests[1].1.contains("email-lists"));
    assert!(requests[2].1.contains("page=1"));
}

#[laravel::test(app = create)]
async fn next_page_with_relative_link_resolves_against_api_base(app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(json!({
            "data": [{ "uuid": "list-1", "name": "Newsletter" }],
            "links": { "next": "email-lists?page=2" },
            "meta": { "current_page": 1, "last_page": 2, "per_page": 15, "total": 16 }
        })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let page = mailcoach.lists_api().all(&options()).await.unwrap();
    let next = mailcoach.next_page(&page).await.unwrap();
    assert!(next.is_some());

    let requests = sent(&http);
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[1].1,
        "https://my-app.mailcoach.app/api/email-lists?page=2"
    );
}

#[laravel::test(app = create)]
async fn next_page_rejects_off_origin_link_without_sending_credentials(app: Application) {
    let http = client::fake().prevent_stray_requests().with(
        "my-app.mailcoach.app/*",
        client::response().json(json!({
            "data": [{ "uuid": "list-1", "name": "Newsletter" }],
            "links": { "next": "https://evil.example/api/email-lists?page=2" },
            "meta": { "current_page": 1, "last_page": 2, "per_page": 15, "total": 16 }
        })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let page = mailcoach.lists_api().all(&options()).await.unwrap();
    let error = mailcoach.next_page(&page).await.unwrap_err();
    assert!(matches!(error, Error::InvalidApiUrl(_)));
    assert!(!error.to_string().contains("test-token"));

    // Only the first (legitimate) request went out; nothing to evil.example.
    assert_eq!(sent(&http).len(), 1);
    http.assert_not_sent(|request| request.url().contains("evil.example"));
}

#[laravel::test(app = create)]
async fn api_errors_are_typed(app: Application) {
    let _http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response()
            .status(404)
            .json(json!({ "message": "Not found" })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let error = mailcoach.lists_api().get("missing").await.unwrap_err();
    match &error {
        Error::Api(api) => {
            assert_eq!(api.status, 404);
            assert_eq!(api.kind, ApiErrorKind::NotFound);
            assert_eq!(api.message, "Not found");
        }
        other => panic!("expected Api error, got {other:?}"),
    }
    // Display shows status and message, never the raw body.
    assert!(error.to_string().contains("404"));
}

#[laravel::test(app = create)]
async fn validation_errors_keep_field_errors(app: Application) {
    let _http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().status(422).json(json!({
            "message": "The given data was invalid.",
            "errors": { "email": ["The email field is required."] }
        })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let error = mailcoach
        .subscribers_api()
        .create("list-1", json!({}))
        .await
        .unwrap_err();
    match &error {
        Error::Api(api) => {
            assert_eq!(api.kind, ApiErrorKind::InvalidData);
            assert_eq!(
                api.errors.get("email").map(Vec::as_slice),
                Some(["The email field is required.".to_string()].as_slice())
            );
        }
        other => panic!("expected Api error, got {other:?}"),
    }
}

#[laravel::test(app = create)]
async fn rate_limit_keeps_retry_after(app: Application) {
    let _http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response()
            .status(429)
            .header("Retry-After", "120")
            .json(json!({ "message": "Too many requests" })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let error = mailcoach.lists_api().all(&options()).await.unwrap_err();
    match &error {
        Error::Api(api) => {
            assert_eq!(api.kind, ApiErrorKind::RateLimited);
            assert_eq!(api.retry_after, Some(RetryAfter::Seconds(120)));
            assert_eq!(api.retry_after.as_ref().unwrap().seconds(), Some(120));
        }
        other => panic!("expected Api error, got {other:?}"),
    }
}

#[laravel::test(app = create)]
async fn unauthorized_and_server_errors_are_typed(app: Application) {
    let _http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::sequence()
            .push(
                client::response()
                    .status(401)
                    .json(json!({ "message": "Unauthenticated." })),
            )
            .push(
                client::response()
                    .status(500)
                    .json(json!({ "message": "Server error" })),
            ),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let error = mailcoach.lists_api().all(&options()).await.unwrap_err();
    assert!(matches!(
        error,
        Error::Api(ref api) if api.kind == ApiErrorKind::Unauthorized
    ));
    let error = mailcoach.lists_api().all(&options()).await.unwrap_err();
    match &error {
        Error::Api(api) => {
            assert_eq!(api.status, 500);
            assert_eq!(api.kind, ApiErrorKind::Server);
            assert_eq!(api.message, "Server error");
        }
        other => panic!("expected Api error, got {other:?}"),
    }
}

#[laravel::test(app = create)]
async fn malformed_json_is_a_decode_error(app: Application) {
    let _http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().status(200).body("this is not json"),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let error = mailcoach.lists_api().all(&options()).await.unwrap_err();
    assert!(matches!(error, Error::Decode(_)));
}

#[laravel::test(app = create)]
async fn custom_endpoints_guard_absolute_urls(app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::sequence()
            .push(client::response().json(json!({ "ok": true })))
            .push(client::response().status(200).body("plain text")),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let value = mailcoach
        .get("templates?filter[name]=receipt")
        .await
        .unwrap();
    assert_eq!(value["ok"], json!(true));

    // Absolute URL inside the API is fine; outside is rejected unsent.
    let error = mailcoach
        .get("https://evil.example/api/templates")
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidApiUrl(_)));
    http.assert_not_sent(|request| request.url().contains("evil.example"));

    // Non-JSON bodies come back as strings.
    let value = mailcoach.get("templates").await.unwrap();
    assert_eq!(value, json!("plain text"));
}

#[laravel::test(app = create)]
async fn requests_send_bearer_token_and_accept_json(app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(json!({ "data": [], "links": {}, "meta": {} })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    mailcoach.lists_api().all(&options()).await.unwrap();

    let request = &http.sent()[0];
    assert_eq!(request.header("authorization"), Some("Bearer test-token"));
    assert_eq!(request.header("accept"), Some("application/json"));
}

#[laravel::test(app = create)]
async fn redirect_responses_are_errors_not_followed(app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response()
            .status(301)
            .header("Location", "https://evil.example/api/email-lists")
            .body(""),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    let error = mailcoach.lists_api().all(&options()).await.unwrap_err();
    match &error {
        Error::Api(api) => {
            assert_eq!(api.status, 301);
            assert_eq!(api.kind, ApiErrorKind::Unknown);
        }
        other => panic!("expected Api error, got {other:?}"),
    }
    // One request only: the redirect was not followed.
    assert_eq!(sent(&http).len(), 1);
    http.assert_not_sent(|request| request.url().contains("evil.example"));
}

#[laravel::test(app = create)]
async fn custom_endpoints_reject_same_origin_outside_api_path(app: Application) {
    let http = client::fake().with(
        "my-app.mailcoach.app/*",
        client::response().json(json!({ "ok": true })),
    );

    let mailcoach = app.resolve::<Mailcoach>().await;
    // Root-relative inside the API works.
    let value = mailcoach.get("/api/templates").await.unwrap();
    assert_eq!(value["ok"], json!(true));
    // Same origin but outside /api is rejected before sending.
    let error = mailcoach
        .get("https://my-app.mailcoach.app/admin/settings")
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidApiUrl(_)));
    // Lowercase methods work.
    let value = mailcoach.request("get", "templates", None).await.unwrap();
    assert_eq!(value["ok"], json!(true));

    assert_eq!(sent(&http).len(), 2);
}

#[test]
fn pagination_next_url_is_none_without_link() {
    let page: Paginated<Subscriber> = Paginated::default();
    assert!(page.next_url().is_none());
    assert!(page.prev_url().is_none());
    assert!(page.data.is_empty());
    assert_eq!(page.total(), 0);
}

#[test]
fn list_options_build_query() {
    let query = ListOptions::default()
        .page(2)
        .per_page(25)
        .sort("-sent")
        .filter("status", "sent")
        .filter("email", "john+doe@example.com")
        .to_query();
    assert_eq!(
        query,
        "page=2&per_page=25&sort=-sent&filter%5Bstatus%5D=sent&filter%5Bemail%5D=john%2Bdoe%40example.com"
    );
    assert_eq!(ListOptions::default().to_query(), "");
}

#[test]
fn retry_after_parses_seconds_and_dates() {
    assert_eq!(RetryAfter::parse("120"), RetryAfter::Seconds(120));
    let date = RetryAfter::parse("Wed, 01 Jan 2031 00:00:00 GMT");
    assert_eq!(
        date,
        RetryAfter::Date("Wed, 01 Jan 2031 00:00:00 GMT".into())
    );
    assert!(date.seconds().is_some_and(|seconds| seconds > 0));
    // A past date waits zero seconds.
    let past = RetryAfter::parse("Wed, 01 Jan 2020 00:00:00 GMT");
    assert_eq!(past.seconds(), Some(0));
}

#[test]
fn endpoint_normalization_appends_api() {
    let client = Mailcoach::new("token", "https://my-app.mailcoach.app");
    assert_eq!(client.endpoint(), "https://my-app.mailcoach.app/api/");
    let client = Mailcoach::new("token", "https://my-app.mailcoach.app/api/");
    assert_eq!(client.endpoint(), "https://my-app.mailcoach.app/api/");
    let client = Mailcoach::new("token", "http://127.0.0.1:18081/api");
    assert_eq!(client.endpoint(), "http://127.0.0.1:18081/api/");
}

#[test]
fn try_new_rejects_bad_config() {
    assert!(matches!(
        Mailcoach::try_new("", "https://example.com/api", Duration::from_secs(30)),
        Err(Error::Config(_))
    ));
    assert!(matches!(
        Mailcoach::try_new(
            "bad token",
            "https://example.com/api",
            Duration::from_secs(30)
        ),
        Err(Error::Config(_))
    ));
    assert!(matches!(
        Mailcoach::try_new("token", "not a url", Duration::from_secs(30)),
        Err(Error::Config(_))
    ));
    assert!(matches!(
        Mailcoach::try_new("token", "ftp://example.com/api", Duration::from_secs(30)),
        Err(Error::Config(_))
    ));
    assert!(matches!(
        Mailcoach::try_new(
            "token",
            "https://user:pass@example.com/api",
            Duration::from_secs(30)
        ),
        Err(Error::Config(_))
    ));
    assert!(matches!(
        Mailcoach::try_new("token", "https://example.com/api", Duration::ZERO),
        Err(Error::Config(_))
    ));
    assert!(
        Mailcoach::with_timeout("token", "https://example.com", Duration::from_secs(5)).is_ok()
    );
}

#[test]
fn debug_output_redacts_the_token() {
    let client = Mailcoach::new("super-secret-token", "https://example.com/api");
    let debug = format!("{client:?}");
    assert!(!debug.contains("super-secret-token"));
    assert!(debug.contains("https://example.com/api/"));
}

#[test]
fn subscriber_status_helpers() {
    let subscribed = Subscriber {
        subscribed_at: Some("2026-01-01T00:00:00Z".into()),
        ..Subscriber::default()
    };
    assert!(subscribed.is_subscribed());
    assert!(!subscribed.is_unconfirmed());

    let unconfirmed = Subscriber::default();
    assert!(!unconfirmed.is_subscribed());
    assert!(unconfirmed.is_unconfirmed());

    let unsubscribed = Subscriber {
        subscribed_at: Some("2026-01-01T00:00:00Z".into()),
        unsubscribed_at: Some("2026-02-01T00:00:00Z".into()),
        ..Subscriber::default()
    };
    assert!(!unsubscribed.is_subscribed());
    assert!(!unsubscribed.is_unconfirmed());
}

#[tokio::test]
async fn identifier_validation_rejects_escaping_uuids() {
    let client = Mailcoach::new("token", "https://my-app.mailcoach.app/api");
    for bad in ["", "a/b", "a\\b", "a?b", "a#b", "a b", "../admin"] {
        let error = client.lists_api().get(bad).await.unwrap_err();
        assert!(
            matches!(error, Error::InvalidIdentifier(_)),
            "{bad:?} gave {error:?}"
        );
    }
}

#[tokio::test]
async fn missing_token_fails_before_any_request() {
    let client = Mailcoach::new("", "https://my-app.mailcoach.app/api");
    let error = client
        .lists_api()
        .all(&ListOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Config(_)));
}

#[laravel::test(app = create_domain_only)]
async fn legacy_domain_config_builds_the_client(app: Application) {
    let mailcoach = app.resolve::<Mailcoach>().await;
    assert_eq!(mailcoach.endpoint(), "https://my-app.mailcoach.app/api/");
}

#[laravel::test(app = create_all_endpoint_forms)]
async fn endpoint_precedence_is_api_base_url_over_url_over_domain(app: Application) {
    let mailcoach = app.resolve::<Mailcoach>().await;
    assert_eq!(mailcoach.endpoint(), "https://base.example/mailcoach/api/");
}
