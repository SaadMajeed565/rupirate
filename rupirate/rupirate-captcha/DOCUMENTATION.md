# rupirate-captcha

- [Introduction](#introduction)
- [Installation](#installation)
  - [Features](#features)
- [Getting Started](#getting-started)
- [Provider Drivers](#provider-drivers)
  - [reCAPTCHA](#recaptcha)
  - [Turnstile](#turnstile)
  - [hCaptcha](#hcaptcha)
  - [Custom providers](#custom-providers)
- [Policy Checks](#policy-checks)
- [The Validation Rule](#the-validation-rule)
- [The Middleware](#the-middleware)
- [Verifying in a Handler](#verifying-in-a-handler)
- [Token Replay and Expiry](#token-replay-and-expiry)
- [Testing](#testing)
- [The Honeypot Strategy](#the-honeypot-strategy)
  - [Rendering the fields](#rendering-the-fields)
  - [Checking submissions with the middleware](#checking-submissions-with-the-middleware)
  - [Spam responders](#spam-responders)
  - [The spam detected event](#the-spam-detected-event)
  - [The honeypot validation rule](#the-honeypot-validation-rule)
  - [Templates](#templates)
  - [Scopes](#scopes)
  - [Inertia forms](#inertia-forms)
- [Configuration](#configuration)
  - [Honeypot configuration](#honeypot-configuration)
- [Migrating from rupirate-honeypot](#migrating-from-rupirate-honeypot)
- [API Reference](#api-reference)
  - [Captcha and the drivers](#captcha-and-the-drivers)
  - [Verification types](#verification-types)
  - [Honeypot types](#honeypot-types)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-captcha` is form bot protection for Laravel Rust, with one purpose: prove a form submission is human. Two strategies compose on the same form, and neither replaces the other. A provider driver asks an external service to vouch for the browser. The honeypot asks the submission itself.

One concept per type:

- `Captcha` is the configured service you verify through, in `src/captcha.rs`.
- `Recaptcha`, `Turnstile`, and `Hcaptcha` are the provider drivers, in `src/providers/`, each behind its own Cargo feature.
- `VerificationPolicy` is the hostname, action, and score checks applied to a provider's yes, in `src/verification.rs`.
- `CaptchaRule` is the validation rule and `verify_captcha` is the middleware, in `src/rule.rs` and `src/middleware.rs`.
- `CaptchaFake` is the recording transport for tests, in `src/transport.rs`.
- `honeypot::Honeypot` is the self-hosted strategy: trap field, signed timestamp, responders, and event, behind the opt-in `honeypot` feature.

Verification fails closed. A network error, a timeout, a malformed provider response, and a policy mismatch all refuse the submission. Endpoints are fixed constants, redirects are never followed, responses are size-capped, and the secret key never appears in errors, logs, or `Debug` output.

```mermaid
flowchart LR
    F[Form with widget] --> S[Submission with token]
    S --> V[verify_captcha middleware]
    V --> P[Provider siteverify]
    P -->|yes, policy matches| H[Your handler]
    P -->|no, timeout, mismatch| R[422 generic message]
```

This guide uses two examples throughout: a signup form guarded by Turnstile, and a contact form guarded by the honeypot. Swap in your own provider and routes. The flow stays the same.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["captcha"] }
```

```bash
# Or with cargo:
cargo add rupirate --features captcha
```

Or install the crate directly:

```toml
[dependencies]
rupirate-captcha = "0.3.0"
```

Examples in this guide use the facade paths (`rupirate::captcha::...`). If you installed the crate directly, use `rupirate_captcha::...` instead. Everything else is identical. Through the facade, the honeypot is the `captcha_honeypot` forwarding feature (`captcha` plus the crate's `honeypot` feature); honeypot examples below use the direct crate paths, and the same types are reachable as `rupirate::captcha::honeypot::...` when the forwarding feature is on.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::captcha::CaptchaServiceProvider;

fn register_provider() {
    Application::configure().with_providers(|providers| {
        providers.add(CaptchaServiceProvider);
    });
}
```

Then set the environment:

```bash
CAPTCHA_PROVIDER=turnstile
CAPTCHA_SECRET=your-provider-secret
CAPTCHA_EXPECTED_HOSTNAME=example.com
```

The provider builds the `Captcha` service and registers it for the validation rule, the middleware, and your own handlers. A half-configured captcha (a provider with no secret, an unknown provider, a bad minimum score) fails the boot with a clear message. With no provider configured, the application boots and captcha fails closed where it is used. There are no migrations.

### Features

All three provider drivers are on by default, each behind its own feature: `recaptcha`, `turnstile`, and `hcaptcha`. The honeypot strategy is opt-in behind the `honeypot` feature, so provider-only installs do not grow: its dependencies stay behind the feature. The facade `captcha` feature enables the three drivers, and the facade `captcha_honeypot` forwarding feature enables the drivers plus the honeypot:

```toml
[dependencies]
# Providers plus honeypot, through the facade:
rupirate = { version = "0.6.0", features = ["captcha_honeypot"] }
```

A honeypot-only install (no provider drivers), or a single-driver install, names the direct crate:

```toml
[dependencies]
# Honeypot only, no provider drivers:
rupirate-captcha = { version = "0.3.0", default-features = false, features = ["honeypot"] }
# Turnstile only:
# rupirate-captcha = { version = "0.3.0", default-features = false, features = ["turnstile"] }
```

Configuring a provider whose feature is not enabled fails the boot with a clear message.

## Getting Started

You render the provider's widget on your form with your site key, as the provider's own documentation describes. Rendering the widget stays in your views. The widget fills a response field in the submission, and the field name differs per provider:

| Provider | Response field |
|---|---|
| reCAPTCHA | `g-recaptcha-response` |
| Turnstile | `cf-turnstile-response` |
| hCaptcha | `h-captcha-response` |

You guard the signup route with the middleware:

```rust
use laravel::http::{Request, Response};
use laravel::routing::Router;
use rupirate::captcha::verify_captcha;

async fn store_signup(_request: Request) -> Response {
    Response::new("welcome")
}

fn routes(route: &mut Router) {
    route.post("/signup", store_signup).middleware(verify_captcha);
}
```

The token is verified, with the visitor's IP forwarded to the provider, before the handler runs. A missing token, a rejected token, an unreachable provider, and a policy mismatch all answer `422` with one generic message. Safe methods are never checked. The rest of this guide takes each piece in turn.

## Provider Drivers

`src/providers/` holds one driver class per provider. Each owns exactly what differs: the fixed endpoint, the form fields, the response field name, and the response shape. Everything else (fail closed, policy checks, secret handling) is shared, so no driver can accidentally be the lenient one.

### reCAPTCHA

`Recaptcha` covers v2 checkbox and v3 score keys through the same siteverify endpoint. v3 answers carry `score` and `action`. v2 answers carry neither. A policy that requires a score or an action therefore fails v2 tokens closed instead of waving them through, so set those policy fields only for v3 keys.

### Turnstile

`Turnstile` verifies through Cloudflare's siteverify endpoint and supports idempotency keys. Set one on the request and a retried verification returns the original answer instead of a duplicate-token rejection:

```rust
use rupirate::captcha::VerificationRequest;

fn retryable_request(token: String) -> VerificationRequest {
    VerificationRequest::new(token)
        .idempotency_key("550e8400-e29b-41d4-a716-446655440000")
}
```

Generate one UUID per verification attempt and reuse it only for that retry. Providers without idempotency support ignore the key.

### hCaptcha

`Hcaptcha` verifies through hCaptcha's siteverify endpoint. Set `CAPTCHA_SITE_KEY`, or `with_site_key` on the driver, to bind answers to your site key. That stops a token solved under a different site key of the same account from passing here. Enterprise answers may carry a `score`, and a policy minimum applies to it.

### Custom providers

`CaptchaProvider` is public. A custom provider implements `name`, `response_field`, and `verify`, and joins the same `Captcha` service, rule, and middleware through `Captcha::new`. It must fail closed: return an error rather than inventing an answer.

## Policy Checks

A provider success alone is not enough. A token solved on another site, for another action, or with a bot-like score must not pass. `VerificationPolicy` in `src/verification.rs` is checked against every successful answer:

```rust
use rupirate::captcha::VerificationPolicy;

fn signup_policy() -> VerificationPolicy {
    VerificationPolicy::new()
        .hostname("example.com")
        .action("signup")
        .min_score_permille(500)
}
```

The hostname comparison is exact and case-insensitive, with a trailing dot ignored. Subdomains and suffix lookalikes do not pass. The action comparison is exact. The score minimum is in permille, so `500` means 0.5. A required value the provider did not return is a mismatch, never a pass.

You set the standing policy through the environment (`CAPTCHA_EXPECTED_HOSTNAME`, `CAPTCHA_EXPECTED_ACTION`, `CAPTCHA_MIN_SCORE`), or per route through `CaptchaRule::with_policy` and `Captcha::verify_with_policy`.

**Warning:** set `CAPTCHA_EXPECTED_HOSTNAME` in production. Without it, a token solved on any site that shares the key pair passes the hostname check by not having one.

## The Validation Rule

`CaptchaRule` in `src/rule.rs` puts the failure in the form's validation errors. You attach it to the provider's response field:

```rust
use laravel::validation::Validate;
use rupirate::captcha::CaptchaRule;

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct Signup {
    #[validate(required)]
    email: String,
    #[serde(rename = "cf-turnstile-response")]
    #[validate(required, CaptchaRule::new())]
    captcha: String,
}
```

The rule fails closed with one generic message that reveals nothing about which check caught the submission. `CaptchaRule::with_policy` applies a per-route policy, such as a stricter action on signup than elsewhere:

```rust
use rupirate::captcha::{CaptchaRule, VerificationPolicy};

fn signup_rule() -> CaptchaRule {
    CaptchaRule::with_policy(VerificationPolicy::new().action("signup"))
}
```

## The Middleware

`verify_captcha` in `src/middleware.rs` verifies before the handler, for routes where the failure is not a form error:

```rust
use laravel::http::{Request, Response};
use laravel::routing::Router;
use rupirate::captcha::verify_captcha;

async fn store_signup(_request: Request) -> Response {
    Response::new("welcome")
}

fn routes(route: &mut Router) {
    route.post("/signup", store_signup).middleware(verify_captcha);
}
```

The token is read from the configured provider's response field in the request body, and the visitor's IP is forwarded. When no provider is configured, every checked submission is refused: fail closed, never silently open.

## Verifying in a Handler

You resolve the `Captcha` service and verify directly when you need the outcome, for example to log the score:

```rust
use laravel::container::Inject;
use rupirate::captcha::{Captcha, VerificationRequest};

async fn verify_signup(
    captcha: Inject<Captcha>,
    token: String,
    ip: String,
) -> Result<(), rupirate::captcha::CaptchaError> {
    let verification = captcha
        .verify(VerificationRequest::new(token).remote_ip(ip))
        .await?;
    println!(
        "verified by {}, hostname {:?}, score {:?}",
        verification.provider, verification.hostname, verification.score_permille
    );
    Ok(())
}
```

Holding a `Verification` is proof the check passed. It carries the provider name, and the hostname, action, score, and challenge timestamp the provider reported. Failures are `CaptchaError`:

| Error | Meaning |
|---|---|
| `Rejected { error_codes }` | The provider answered and said no. The codes are the provider's own, capped and sanitized. |
| `Unavailable` | The provider could not be reached, timed out, or answered with a non-success status. |
| `MalformedResponse` | The provider answered with a body that is not the documented shape, or larger than the response cap. |
| `PolicyMismatch` | The provider said yes, but the hostname, action, or score does not match the policy. |
| `InvalidToken` | The token is empty, overlong, or carries whitespace or control characters. It never reaches the provider. |
| `Configuration` | No provider, no secret, an unknown provider name, or a provider whose feature is not enabled. |

No variant carries the secret or the token, so errors are safe to log. Pass the framework request's `ip()` as the remote IP, never a forwarded-for header you have not verified.

## Token Replay and Expiry

Tokens are single-use and short-lived at every provider. A replayed or expired token is rejected with the provider's duplicate or timeout error code, and this package surfaces it as `Rejected` with that code. There is no automatic retry: a verification that times out may already have spent the token, so retrying it would fail as a duplicate. The one safe retry path is Turnstile's idempotency key.

A form that fails other validation needs a fresh token on resubmission. The widget issues one when it re-renders. Do not store and resubmit the spent token.

## Testing

Verification goes through the framework HTTP client, so `client::fake()` intercepts it in application tests:

```rust
// doccheck: skip - the HTTP fake needs a running application context.
use laravel::http::client;

fn fake_turnstile() {
    let _fake = client::fake().with(
        "*challenges.cloudflare.com*",
        client::response().json(serde_json::json!({
            "success": true,
            "hostname": "example.com"
        })),
    );
}
```

For unit tests around a driver, `CaptchaFake` is a recording transport. You queue the answers calls should get, then assert on what was sent. With nothing queued, every call answers a provider success:

```rust
use std::sync::Arc;

use rupirate::captcha::{Captcha, CaptchaFake, Turnstile, VerificationRequest};

async fn rejected_token() -> Result<(), rupirate::captcha::CaptchaError> {
    let fake = Arc::new(CaptchaFake::new());
    fake.queue_json(r#"{"success":false,"error-codes":["timeout-or-duplicate"]}"#);
    let captcha = Captcha::new(Arc::new(
        Turnstile::new("test-secret")?.with_transport(fake.clone()),
    ));

    assert!(captcha.verify(VerificationRequest::new("token")).await.is_err());
    assert_eq!(fake.sent_count(), 1);
    Ok(())
}
```

Queue a `CaptchaError::Unavailable` to simulate an outage and prove the submission is refused. `fake.sent()` returns the recorded calls, so you can assert on the fields sent to the provider.

## The Honeypot Strategy

The honeypot is the self-hosted strategy, behind the opt-in `honeypot` feature of the crate (the facade `captcha_honeypot` forwarding feature turns it on). You protect a form against spam bots with two invisible fields. The first is a honeypot field that a human never sees and never fills in, so any value in it means a bot filled every field. The second is a signed timestamp that records when the form was rendered, so a submission faster than a human could type, or older than the form should live, is also spam.

The core pieces are short. `Honeypot` renders the fields and checks submissions. The `validate_honeypot` middleware rejects spam before your handler runs. `SpamResponder` decides what a caught submission receives. `SpamDetectedEvent` tells your application that spam was caught. `HoneypotRule` runs the same check inside the validation pipeline. The honeypot composes with a provider driver on the same form: attach both middlewares, or both rules.

`CaptchaServiceProvider` registers one shared `Honeypot` for the whole application when the feature is on, plus the `honeypot_fields()` helper for MiniJinja templates. A bad field name or scope fails the boot with a clear message instead of silently accepting spam. Here is the contact form end to end:

```rust
use laravel::container::Inject;
use laravel::http::{Request, Response};
use laravel::routing::Router;
use rupirate_captcha::honeypot::{validate_honeypot, Honeypot};

async fn show_form(honeypot: Inject<Honeypot>) -> Response {
    let html = format!(
        "<form method=\"post\" action=\"/contact\">{}<button>Send</button></form>",
        honeypot.render()
    );
    Response::new(html).with_header("content-type", "text/html")
}

async fn store_contact(_request: Request) -> Response {
    Response::new("thanks")
}

fn routes(route: &mut Router) {
    route.get("/contact", show_form);
    route.post("/contact", store_contact).middleware(validate_honeypot);
}
```

A human submission passes through to the handler. A bot that fills the hidden field, submits in under a second, or carries a tampered or stale token receives a `422` with a generic message. Set `HONEYPOT_SECRET` in production so tokens survive a restart and work across servers.

### Rendering the fields

`Honeypot::render`, `Honeypot::fields`, and `HoneypotFields` are in `src/honeypot.rs`. `render` returns the two fields as HTML:

```rust
use laravel::container::Inject;
use rupirate_captcha::honeypot::Honeypot;

fn form_fields(honeypot: Inject<Honeypot>) -> String {
    honeypot.render()
}
```

The honeypot field sits in a `hidden` container with `aria-hidden="true"`, so no inline style is needed and a strict Content-Security-Policy that bans inline styles still hides the field. The honeypot field name gets a fresh random suffix on every render unless you turn randomization off. The time token is signed for that render and bound to the field name and the scope.

`render` returns an empty string when the honeypot is disabled, so your form renders no fields at all. Every render generates a fresh token, so do not cache a page that contains honeypot fields in a shared response cache.

`fields` returns the same render as data instead of HTML. It carries `enabled`, `name_field`, `timing_field`, and `token`. Use it when you render the markup yourself, hand the fields to a template as data, or build an Inertia page prop:

```rust
use laravel::container::Inject;
use rupirate_captcha::honeypot::Honeypot;

fn fields_as_data(honeypot: Inject<Honeypot>) -> String {
    let fields = honeypot.fields();
    // fields.enabled, fields.name_field, fields.timing_field, fields.token
    fields.html()
}
```

`HoneypotFields::html` renders the same HTML `render` produces for these fields. It returns an empty string when the honeypot is disabled.

### Checking submissions with the middleware

`validate_honeypot` and `protect_against_spam` are in `src/honeypot/middleware.rs`. The middleware checks every submission that is not a `GET`, `HEAD`, or `OPTIONS` request. It rejects a submission when the honeypot field holds any value, when the time token is missing, malformed, forged, or from the future, when the form was submitted faster than `HONEYPOT_SECONDS`, or when the form is older than `HONEYPOT_MAX_SECONDS`. A missing honeypot field is also spam when the fields are required, or when a token was supplied without it.

The middleware reads the whole body as values, not as a flat string map. A JSON body with nested fields elsewhere in it still validates, and an uploaded file can never stand in for the trap field or the token. Query parameters cannot replace body fields.

The check treats only null and exactly empty text as an empty honeypot field. A field filled with only spaces counts as filled. A trap field submitted as a number, boolean, array, or object also counts as filled, and a token submitted as anything but a string counts as invalid.

You can also validate by hand in a handler. `validate` takes a string map, `validate_values` takes JSON values, and `validate_input` takes the request input tree. All three run the same check and return the same `HoneypotError`. Hand validation does not dispatch the spam event. Only the middleware does:

```rust
use std::collections::HashMap;

use laravel::container::Inject;
use rupirate_captcha::honeypot::{Honeypot, HoneypotError};

fn check_by_hand(
    honeypot: Inject<Honeypot>,
    fields: HashMap<String, String>,
) -> Result<(), HoneypotError> {
    honeypot.validate(&fields)
}
```

### Spam responders

`SpamResponder` and the three built-in responders are in `src/honeypot/responder.rs`. The plain `validate_honeypot` middleware answers spam with `422` and a generic message. The configurable middleware, `protect_against_spam`, lets you choose another answer:

```rust
use std::sync::Arc;

use laravel::http::{Request, Response};
use laravel::routing::Router;
use rupirate_captcha::honeypot::{protect_against_spam, BlankPageResponder};

async fn store_contact(_request: Request) -> Response {
    Response::new("thanks")
}

fn routes(route: &mut Router) {
    route
        .post("/contact", store_contact)
        .middleware(protect_against_spam(Arc::new(BlankPageResponder)));
}
```

A responder receives the request, the next middleware, and the exact reason, so it can answer differently per reason or deliberately continue the pipeline with `next.run(request).await`. No built-in responder reveals which check caught the submission.

| Responder | Answer |
|---|---|
| `BlankPageResponder` | An empty `200` response. The spam submission is silently discarded without telling the bot why. |
| `RejectSpamResponder` | `422` with `This form could not be accepted. Reload the page and try again.` This is what the plain middleware does. Use it for API-style forms. |
| `RedirectBackResponder` | A `303` redirect back to the page the submission came from: the `Referer`, the session previous URL, or the application URL. Use it for Inertia forms. |

`RedirectBackResponder` panics outside an application context, like the framework's own `Redirect::back()`, so only use it inside a request.

You write your own responder by implementing `SpamResponder` and passing it to `protect_against_spam` inside an `Arc`. The reason is a `HoneypotError`, so you can match on it: `Filled`, `MissingField`, `MissingToken`, `InvalidToken`, `TooFast`, or `Expired`:

```rust
use std::future::Future;
use std::pin::Pin;

use laravel::http::{Next, Request, Response};
use rupirate_captcha::honeypot::{
    HoneypotError, RedirectBackResponder, RejectSpamResponder, SpamResponder,
};

struct CustomResponder;

impl SpamResponder for CustomResponder {
    fn respond(
        &self,
        request: Request,
        next: Next,
        reason: HoneypotError,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Response>> + Send + '_>> {
        Box::pin(async move {
            if matches!(reason, HoneypotError::Expired { .. }) {
                return RedirectBackResponder.respond(request, next, reason).await;
            }
            RejectSpamResponder.respond(request, next, reason).await
        })
    }
}
```

### The spam detected event

`SpamDetectedEvent` is in `src/honeypot/event.rs`. The middleware dispatches it before the responder runs, so your application can log or count rejected submissions. The event carries the request method, the request path, and the typed reason. It never carries the body, the time token, or the secret:

```rust
use laravel::event::Event;
use rupirate_captcha::honeypot::SpamDetectedEvent;

async fn log_spam(event: Event<SpamDetectedEvent>) {
    eprintln!("spam rejected: {} {} ({})", event.method, event.path, event.reason);
}
```

**Warning:** a listener error stops the request with that error instead of the spam response. Keep listeners small and infallible, or the spam response never reaches the bot.

Direct `validate` calls and the validation rule do not dispatch this event.

### The honeypot validation rule

`HoneypotRule` is in `src/honeypot/rule.rs`. You attach it to the timing field of a form input to check the whole submission through the normal validation pipeline:

```rust
use laravel::validation::Validate;
use rupirate_captcha::honeypot::HoneypotRule;

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct ContactForm {
    #[validate(required)]
    message: String,
    #[validate(HoneypotRule)]
    honeypot_time: Option<serde_json::Value>,
}

async fn store(request: laravel::http::Request) -> laravel::Result<String> {
    let form = request.validate::<ContactForm>().await?;
    Ok(format!("received {}", form.message))
}
```

The rule is implicit, so it runs even when the timing field is absent or blank. It reads the complete input tree, so a trap field submitted as a number, boolean, array, object, or file counts as filled, and null and exactly empty text count as empty.

Rule failures use the framework's normal validation response, including redirects for session forms and `422` JSON responses for API clients. The rule rejects with a generic message that reveals nothing about which check caught the submission.

Use the middleware for untrusted browser forms. A rule sees values after framework normalization, so it cannot recover a duplicate field the parser already discarded or distinguish whitespace an earlier middleware converted to null. The middleware reads the raw body fields before that normalization.

### Templates

The provider registers the MiniJinja helper when the `honeypot` feature is on:

```html
<form method="post" action="/contact">{{ honeypot_fields() }}</form>
```

The `honeypot_fields()` helper renders the same fields `render` produces, with a fresh token and randomized name on every render. It returns already-escaped safe HTML, so you need no `|safe` filter. The helper uses no inline styles or scripts.

`CaptchaServiceProvider` builds one `Honeypot` for the whole application and shares it between the injected service and the template helper. A token rendered in a view always validates in the middleware, even when no `HONEYPOT_SECRET` is set and the secret is random per process.

### Scopes

`Honeypot::with_scope` binds a token to one form, so a token rendered for the contact form does not validate on the register form. The scope is bound into the signature: the HMAC covers the scope, the timestamp, and the field name together. The scope itself is not in the token text, so the validator must know the expected scope, which is why the middleware uses the configured one:

```rust
use std::collections::HashMap;

use laravel::container::Inject;
use rupirate_captcha::honeypot::{Honeypot, HoneypotError};

fn scoped_form(
    honeypot: Inject<Honeypot>,
    fields: HashMap<String, String>,
) -> Result<String, HoneypotError> {
    let register = honeypot.with_scope("register");
    let html = register.render();
    register.validate(&fields)?;
    Ok(html)
}
```

`with_scope` returns a copy bound to another scope. It shares the secret and every other setting with the original. Use one scope per form, such as `register` or `contact`.

**Note:** the middleware validates with the configured scope. To scope one form differently, render with `with_scope` and validate the submission yourself in the handler, as above. The shared middleware cannot know which scope a form used.

### Inertia forms

You pass `honeypot.fields()` as a page prop. It serializes to `enabled`, `name_field`, `timing_field`, and `token`:

```rust
// doccheck: skip - needs an Inertia page in the host application.
use laravel::container::Inject;
use laravel::inertia::{self, props};
use rupirate_captcha::honeypot::Honeypot;

fn contact_page(honeypot: Inject<Honeypot>) -> laravel::inertia::Response {
    inertia::render("Contact", props! {
        honeypot => honeypot.fields(),
    })
}
```

Initialize the client form key named by `honeypot.name_field` to `""` and the key named by `honeypot.timing_field` to `honeypot.token`. Submit those values with the normal JSON form data to a `POST` route using the same protection settings. Do not regenerate the token during submission.

Select `RedirectBackResponder` on the `POST` route:

```rust
use std::sync::Arc;

use laravel::http::{Request, Response};
use laravel::routing::Router;
use rupirate_captcha::honeypot::{protect_against_spam, RedirectBackResponder};

async fn store_contact(_request: Request) -> Response {
    Response::new("thanks")
}

fn routes(route: &mut Router) {
    route
        .post("/contact", store_contact)
        .middleware(protect_against_spam(Arc::new(RedirectBackResponder)));
}
```

The redirect returns the client to an Inertia page without validation errors, so Inertia treats the submission as successful while the `POST` handler never runs. Render fresh honeypot fields on that page. Do not use the default empty `200` or the plain `422` for quiet Inertia success.

## Configuration

The config struct is `CaptchaConfig` in `src/config.rs`. Every setting is an env var, read when the provider's config hook runs. You override the section in `src/config/` like any other config section.

| Env var | Default | Effect |
|---|---|---|
| `CAPTCHA_PROVIDER` | empty | `recaptcha`, `turnstile`, or `hcaptcha`. Empty disables captcha and fails closed where used. |
| `CAPTCHA_SECRET` | empty | Provider secret key. Required when a provider is set. |
| `CAPTCHA_SITE_KEY` | empty | Public site key. Binds hCaptcha answers to the site key, and is available to views that render the widget. |
| `CAPTCHA_EXPECTED_HOSTNAME` | empty | Hostname challenges must be solved on, such as `example.com`. Empty skips the check. |
| `CAPTCHA_EXPECTED_ACTION` | empty | Action name challenges must carry (reCAPTCHA v3 and Turnstile). Empty skips the check. |
| `CAPTCHA_MIN_SCORE` | empty | Minimum score as strict decimal text between `0` and `1`, such as `0.5`. Empty skips the check. A response with no score fails when this is set. |
| `CAPTCHA_TIMEOUT_SECONDS` | `5` | Seconds to wait for the provider before refusing. Clamped to 1 to 60. |

The secret is handed to the driver at boot and kept in a wrapper whose `Debug` output is a redaction.

### Honeypot configuration

`HoneypotConfig` is in `src/honeypot/config.rs`, behind the `honeypot` feature. Every value reads from the environment, and every value has a default:

| Env var | Default | Effect |
|---|---|---|
| `HONEYPOT_ENABLED` | `true` | Whether the check runs at all. |
| `HONEYPOT_FIELDS_REQUIRED` | `true` | Whether both fields must be present on every protected submission. |
| `HONEYPOT_NAME` | `extra_email` | Honeypot field name. |
| `HONEYPOT_VALID_FROM` | `honeypot_time` | Signed timestamp field name. |
| `HONEYPOT_RANDOMIZE` | `true` | Add a random suffix to the honeypot field name on every render. |
| `HONEYPOT_VALID_FROM_TIMESTAMP` | `true` | Whether the submission-timing check runs. |
| `HONEYPOT_SECONDS` | `1` | Minimum seconds between rendering the form and submitting it. |
| `HONEYPOT_MAX_SECONDS` | `7200` | Maximum form age in seconds. |
| `HONEYPOT_SCOPE` | `honeypot` | Scope the token is bound to. |
| `HONEYPOT_SECRET` | random per process | HMAC secret for the time token. |

When `HONEYPOT_RANDOMIZE` is true, the rendered honeypot field name is the configured name plus a six-character random suffix, such as `extra_email_a3f9b2`. The token carries the name it was rendered with, so validation finds it back without any server-side state.

When `HONEYPOT_VALID_FROM_TIMESTAMP` is false, only the empty honeypot field is checked. A missing, malformed, or future token is ignored. The rendered fields keep the same shape, and the checker finds the randomized trap name by its shape, since no token names it.

When `HONEYPOT_FIELDS_REQUIRED` is false, a submission with both fields absent passes. A partially supplied pair still fails: a trap without a token, or a token without a trap, is spam. Keep it true on registration routes.

When `HONEYPOT_SECRET` is empty, the package generates a random 32-byte secret from the operating system for the running process. Set a fixed secret in production so tokens survive a restart and work across servers. A set secret must be at least 16 bytes: the signed token is an offline oracle anyone with a rendered form can brute-force against, so a short secret fails at boot. `HONEYPOT_SECONDS` must not exceed `HONEYPOT_MAX_SECONDS` either. Rotating the secret invalidates every outstanding form.

Field names must start with an ASCII letter, contain only ASCII letters, digits, or underscores, and be at most 64 bytes. The two field names must differ. A bad name fails the boot with a clear message.

The minimum age defaults to 1 second and the maximum age to 7200 seconds (two hours). Both boundaries are inclusive.

## Migrating from rupirate-honeypot

The honeypot used to be the separate `rupirate-honeypot` crate (last release 0.3.0). It is now this package's `honeypot` feature. Replace the dependency with `rupirate-captcha` with `features = ["honeypot"]` (add `default-features = false` if you use no provider driver), change paths from `rupirate_honeypot::X` to `rupirate_captcha::honeypot::X`, register `CaptchaServiceProvider` instead of `HoneypotServiceProvider`, and rename `Fields` to `HoneypotFields` and `RejectSpam` to `RejectSpamResponder`. The duplicate aliases are removed: one name per concept.

Environment variables, field names, defaults, responders, the spam event, the rule, the MiniJinja helper, and the signed-token format are unchanged, so forms rendered before the upgrade still validate after it with the same `HONEYPOT_SECRET`.

## API Reference

### Captcha and the drivers

| Method | What it does |
|---|---|
| `Captcha::from_config(&CaptchaConfig)` | Build the service from config. `Ok(None)` when no provider is configured. |
| `Captcha::new(provider)` | Build the service around a driver or custom provider. |
| `captcha.with_policy(policy)` | Set the standing policy. |
| `captcha.verify(request)` | Verify a token under the standing policy. Returns a `Verification`. |
| `captcha.verify_with_policy(request, &policy)` | Verify a token under a per-route policy. |
| `captcha.provider_name()` / `captcha.response_field()` | The configured provider and its response field name. |
| `Recaptcha::new(secret)` / `Turnstile::new(secret)` / `Hcaptcha::new(secret)` | Build a driver. Each takes `with_transport` and `with_timeout`; `Hcaptcha` also takes `with_site_key`. |
| `CaptchaRule::new()` / `CaptchaRule::with_policy(policy)` | The validation rule, with the standing or a per-route policy. |
| `verify_captcha` | The middleware. Verifies before the handler. |
| `CaptchaFake::new()` | A recording transport. `queue`, `queue_json`, `sent`, and `sent_count` drive and inspect it. |

### Verification types

| Type | What it holds |
|---|---|
| `VerificationRequest` | `new(token)`, plus `remote_ip(ip)` and `idempotency_key(key)`. |
| `VerificationPolicy` | `new()`, plus `hostname(name)`, `action(name)`, and `min_score_permille(permille)`. |
| `Verification` | `provider`, `hostname`, `action`, `score_permille`, `challenge_ts`. |
| `CaptchaError` | `Rejected`, `Unavailable`, `MalformedResponse`, `PolicyMismatch`, `InvalidToken`, `Configuration`. |
| `CaptchaProvider` | The driver trait: `name`, `response_field`, `verify`. |
| `SecretKey` | The secret wrapper. Its `Debug` output is a redaction. |

### Honeypot types

| Method or type | What it does |
|---|---|
| `honeypot.render()` | The two fields as HTML. Empty when disabled. |
| `honeypot.fields()` | The same render as `HoneypotFields` data. |
| `honeypot.validate(&fields)` | Check a string map by hand. |
| `honeypot.validate_values(...)` / `honeypot.validate_input(...)` | Check JSON values, or the request input tree. |
| `honeypot.with_scope(scope)` | A copy bound to another form scope. |
| `validate_honeypot` | The middleware. Answers spam with `422`. |
| `protect_against_spam(responder)` | The middleware with your chosen responder. |
| `BlankPageResponder` / `RejectSpamResponder` / `RedirectBackResponder` | The built-in responders. |
| `SpamResponder` | The responder trait. |
| `SpamDetectedEvent` | Dispatched by the middleware before the responder runs. |
| `HoneypotRule` | The validation rule, attached to the timing field. |
| `HoneypotError` | `Filled`, `MissingField`, `MissingToken`, `InvalidToken`, `TooFast`, `Expired`. |
| `HoneypotConfig` | The env-backed configuration section. |

## Limitations

- This package verifies tokens on the server. Rendering the browser widget, with the provider's JavaScript and your site key, stays in your views.
- Tokens are single-use and short-lived at every provider. A form that fails other validation needs a fresh token on resubmission.
- There is no automatic retry. A verification that times out may already have spent the token. Turnstile's idempotency key is the one safe retry path.
- Provider endpoints are fixed constants. There is no setting to point verification at another address, which also means a provider that moves its endpoint needs a package update.
- The facade `captcha` feature enables the provider drivers only; add the honeypot with the facade `captcha_honeypot` forwarding feature, or the direct crate's `honeypot` feature for a honeypot-only install.
- Honeypot tokens are stateless and can be replayed within their lifetime, so use CSRF protection and throttling alongside the honeypot. A token rendered on one server only validates on another when both share `HONEYPOT_SECRET`. Keep server clocks synchronized, since a token from a later clock reads as from the future. With `HONEYPOT_FIELDS_REQUIRED` false, a submission with both fields absent passes by design. The honeypot middleware validates with the configured scope. Per-form scopes need manual validation in the handler.
- The honeypot timestamp is signed with HMAC-SHA256 and the randomized field name is bound into the token, so it needs no session. The token is signed, not encrypted: its contents are readable.
- Scores are compared in permille. A provider score with more than three decimal places is rounded to the nearest permille before comparison.
- Live provider verification is tested against the framework HTTP fake and a recording transport, not against the live provider endpoints.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-captcha/LICENSE).
