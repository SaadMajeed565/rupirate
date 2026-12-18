#![cfg(feature = "honeypot")]

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::container::Inject;
use laravel::event;
use laravel::http::client::Attachment;
use laravel::http::{Request, Response};
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::validation::Validate;
use laravel::Application;
use rupirate_captcha::honeypot::{
    protect_against_spam, validate_honeypot, BlankPageResponder, Honeypot, HoneypotError,
    HoneypotRule, RedirectBackResponder, RejectSpamResponder, SpamDetectedEvent,
};
use rupirate_captcha::CaptchaServiceProvider;

/// Minimal test application: testing env, the honeypot provider, and a
/// contact form protected by the middleware in its three responder
/// shapes, plus the same form checked by the validation rule.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("HONEYPOT_SECRET", "test-secret-0123456789")
        .with_env("HONEYPOT_SECONDS", "0")
        .with_providers(|providers| {
            providers.add(CaptchaServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/contact", show_form);
                route.get("/form", show_mini_jinja_form);
                route.post("/contact", submit).middleware(validate_honeypot);
                route
                    .post("/contact-blank", submit)
                    .middleware(protect_against_spam(Arc::new(BlankPageResponder)));
                route
                    .post("/contact-redirect", submit)
                    .middleware(protect_against_spam(Arc::new(RedirectBackResponder)));
                route
                    .post("/contact-reject", submit)
                    .middleware(protect_against_spam(Arc::new(RejectSpamResponder)));
                route.post("/contact-validated", submit_validated);
            });
        })
        .create()
}

async fn show_form(honeypot: Inject<Honeypot>) -> Response {
    Response::new(honeypot.render()).with_header("content-type", "text/html")
}

#[derive(serde::Serialize)]
struct NoData;

async fn show_mini_jinja_form() -> laravel::view::View {
    laravel::view("honeypot-form", &NoData)
}

async fn submit() -> &'static str {
    "submitted"
}

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct ContactForm {
    #[validate(required)]
    message: String,
    #[validate(HoneypotRule)]
    honeypot_time: Option<serde_json::Value>,
}

async fn submit_validated(request: Request) -> laravel::Result<String> {
    let form = request.validate::<ContactForm>().await?;
    Ok(format!("received {}", form.message))
}

/// The honeypot field name rendered in `html` (randomized per render).
fn rendered_trap_name(html: &str) -> String {
    let start = html
        .find("name=\"extra_email_")
        .expect("rendered trap field")
        + 6;
    let end = html[start..].find('"').unwrap() + start;
    html[start..end].to_string()
}

/// The time token rendered in `html`.
fn rendered_token(html: &str) -> String {
    let marker = "name=\"honeypot_time\" value=\"";
    let start = html.find(marker).expect("rendered token") + marker.len();
    let end = html[start..].find('"').unwrap() + start;
    html[start..end].to_string()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[laravel::test(app = create)]
async fn form_renders_honeypot_fields(app: Application) {
    app.get("/contact")
        .await
        .assert_ok()
        .assert_see("extra_email")
        .assert_see("honeypot_time");
}

#[laravel::test(app = create)]
async fn human_submission_passes(app: Application) {
    let honeypot = app.resolve::<Honeypot>().await;
    // Render the token now (min_seconds is 0 in this test app, so a
    // fresh token is a valid human submission).
    let token = honeypot.time_token(now());
    let response = app
        .post("/contact")
        .form([("honeypot_time", token.as_str()), ("extra_email", "")])
        .await;
    response.assert_ok();
}

#[laravel::test(app = create)]
async fn bot_submission_is_rejected(app: Application) {
    let honeypot = app.resolve::<Honeypot>().await;
    let token = honeypot.time_token(now());
    // Filled honeypot field.
    let response = app
        .post("/contact")
        .form([
            ("honeypot_time", token.as_str()),
            ("extra_email", "bot@example.com"),
        ])
        .await;
    response.assert_status(422);

    // Missing time token.
    let response = app.post("/contact").form([("extra_email", "")]).await;
    response.assert_status(422);
}

#[laravel::test(app = create)]
async fn rendered_form_round_trips(app: Application) {
    // The form as the browser sees it: a randomized trap name and a
    // token bound to it. Submitting exactly those fields passes.
    let html = app.get("/contact").await.text();
    let trap_name = rendered_trap_name(&html);
    assert_ne!(trap_name, "extra_email", "the name is randomized");
    assert!(trap_name.starts_with("extra_email_"));
    let token = rendered_token(&html);
    app.post("/contact")
        .form([(trap_name.as_str(), ""), ("honeypot_time", token.as_str())])
        .await
        .assert_ok()
        .assert_see("submitted");
}

#[laravel::test(app = create)]
async fn blank_page_responder_answers_empty_200(app: Application) {
    let honeypot = app.resolve::<Honeypot>().await;
    let token = honeypot.time_token(now());
    let response = app
        .post("/contact-blank")
        .form([
            ("honeypot_time", token.as_str()),
            ("extra_email", "bot@example.com"),
        ])
        .await;
    response.assert_ok();
    assert_eq!(response.text(), "");
}

#[laravel::test(app = create)]
async fn redirect_back_responder_redirects(app: Application) {
    let honeypot = app.resolve::<Honeypot>().await;
    let token = honeypot.time_token(now());
    app.post("/contact-redirect")
        .form([
            ("honeypot_time", token.as_str()),
            ("extra_email", "bot@example.com"),
        ])
        .await
        .assert_status(303)
        .assert_redirect_to("/");
}

#[laravel::test(app = create)]
async fn reject_responder_answers_422(app: Application) {
    let honeypot = app.resolve::<Honeypot>().await;
    let token = honeypot.time_token(now());
    app.post("/contact-reject")
        .form([
            ("honeypot_time", token.as_str()),
            ("extra_email", "bot@example.com"),
        ])
        .await
        .assert_status(422);
}

#[laravel::test(app = create)]
async fn spam_dispatches_event_and_humans_do_not(app: Application) {
    let events = event::fake();
    let honeypot = app.resolve::<Honeypot>().await;
    let token = honeypot.time_token(now());
    app.post("/contact")
        .form([
            ("honeypot_time", token.as_str()),
            ("extra_email", "bot@example.com"),
        ])
        .await
        .assert_status(422);
    events
        .assert_dispatched::<SpamDetectedEvent>()
        .assert_dispatched_where::<SpamDetectedEvent>(|event| {
            event.method == "POST"
                && event.path == "/contact"
                && event.reason == HoneypotError::Filled
        });

    let events = event::fake();
    let token = honeypot.time_token(now());
    app.post("/contact")
        .form([("honeypot_time", token.as_str()), ("extra_email", "")])
        .await
        .assert_ok();
    events.assert_not_dispatched::<SpamDetectedEvent>();
}

#[laravel::test(app = create)]
async fn mini_jinja_helper_renders_fields(app: Application) {
    app.get("/form")
        .await
        .assert_ok()
        .assert_see("extra_email_")
        .assert_see("honeypot_time");
}

#[laravel::test(app = create)]
async fn validation_rule_checks_the_submission(app: Application) {
    let html = app.get("/contact").await.text();
    let trap_name = rendered_trap_name(&html);
    let token = rendered_token(&html);
    app.post("/contact-validated")
        .form([
            ("message", "Hello"),
            (trap_name.as_str(), ""),
            ("honeypot_time", token.as_str()),
        ])
        .await
        .assert_ok()
        .assert_see("received Hello");

    // A filled trap fails validation with 422.
    let html = app.get("/contact").await.text();
    let trap_name = rendered_trap_name(&html);
    let token = rendered_token(&html);
    app.post("/contact-validated")
        .form([
            ("message", "Hello"),
            (trap_name.as_str(), "bot"),
            ("honeypot_time", token.as_str()),
        ])
        .await
        .assert_status(422);

    // A missing token fails validation too (the rule is implicit).
    app.post("/contact-validated")
        .form([("message", "Hello")])
        .await
        .assert_status(422);
}

#[laravel::test(app = create)]
async fn json_body_with_nested_fields_passes(app: Application) {
    let honeypot = app.resolve::<Honeypot>().await;
    let token = honeypot.time_token(now());
    // A submission with nested fields elsewhere in the body must not
    // fail the parse and look like a missing token.
    app.post("/contact")
        .json(serde_json::json!({
            "honeypot_time": token,
            "extra_email": "",
            "tags": ["a", "b"],
            "address": {"city": "Springfield"},
        }))
        .await
        .assert_ok();
}

#[laravel::test(app = create)]
async fn multipart_form_with_file_passes(app: Application) {
    let honeypot = app.resolve::<Honeypot>().await;
    let token = honeypot.time_token(now());
    app.post("/contact")
        .form([("honeypot_time", token.as_str()), ("extra_email", "")])
        .attach(
            "attachment",
            Attachment::from_data(b"hello".to_vec(), "hello.txt"),
        )
        .await
        .assert_ok();
}
