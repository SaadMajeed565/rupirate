# rupirate-captcha

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Provider Drivers](#provider-drivers)
- [Policy Checks](#policy-checks)
- [The Validation Rule](#the-validation-rule)
- [The Middleware](#the-middleware)
- [Verifying in a Handler](#verifying-in-a-handler)
- [Token Replay and Expiry](#token-replay-and-expiry)
- [Testing](#testing)
- [The Honeypot Strategy](#the-honeypot-strategy)
- [Configuration](#configuration)
- [Migrating from rupirate-honeypot](#migrating-from-rupirate-honeypot)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Laravel Rust has no captcha or honeypot support at all. This package is that layer — one purpose, prove a form submission is human, with two strategies that compose on the same form. The provider drivers follow the shape of the Laravel PHP captcha packages (`anhskohbo/no-captcha`, `biscolab/laravel-recaptcha`, and the Turnstile and hCaptcha packages) rebuilt natively; the honeypot strategy is a port of `spatie/laravel-honeypot`. It is not affiliated with Google, Cloudflare, hCaptcha, Spatie, or Laravel.

One package, one verification API, a driver per provider, plus the self-hosted honeypot behind the opt-in `honeypot` feature. The package is one type per concept:

- `Captcha` is the configured service you verify through.
- `Recaptcha`, `Turnstile`, and `Hcaptcha` are the provider drivers, each behind its own Cargo feature.
- `VerificationPolicy` is the hostname, action, and score checks applied to a provider's yes.
- `CaptchaRule` is the validation rule and `verify_captcha` is the middleware.
- `CaptchaFake` is the recording transport for tests.
- `honeypot::Honeypot` is the self-hosted strategy: trap field, signed timestamp, responders, and event (feature `honeypot`).

Verification fails closed. A network error, a timeout, a malformed provider response, and a policy mismatch all refuse the submission. Endpoints are fixed constants, redirects are never followed, responses are size-capped, and the secret key never appears in errors, logs, or `Debug` output.

The running example is a signup form guarded by Turnstile.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["captcha"] }
```

```bash
# Or with cargo:
cargo add rupirate --features captcha
```

Examples use the facade paths (`rupirate::captcha::`). If you installed the crate directly, use `rupirate_captcha::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-captcha = "0.2.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-captcha = { path = "../rupirate-captcha" }
```

All three drivers are on by default. The honeypot strategy is opt-in (`features = ["honeypot"]`), so provider-only installs do not grow; a honeypot-only application turns the drivers off. An application that uses only Turnstile can turn the rest off on the direct crate:

```toml
[dependencies]
rupirate-captcha = { version = "0.2.0", default-features = false, features = ["turnstile"] }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::captcha::CaptchaServiceProvider);
})
```

Set the environment:

```bash
CAPTCHA_PROVIDER=turnstile
CAPTCHA_SECRET=your-provider-secret
CAPTCHA_EXPECTED_HOSTNAME=example.com
```

A half-configured captcha (a provider with no secret, an unknown provider, a bad minimum score) fails the boot with a clear message. With no provider configured the application boots and captcha fails closed where it is used.

## Getting Started

Render the provider's widget on your form with your site key, as the provider's own documentation describes. The widget fills a response field in the submission; the field name differs per provider:

| Provider | Response field |
|---|---|
| reCAPTCHA | `g-recaptcha-response` |
| Turnstile | `cf-turnstile-response` |
| hCaptcha | `h-captcha-response` |

Guard the route with the middleware:

```rust
route
    .post("/signup", signup::store)
    .middleware(rupirate::captcha::verify_captcha);
```

The token is verified, with the visitor's IP forwarded to the provider, before the handler runs. A missing token, a rejected token, an unreachable provider, and a policy mismatch all answer `422` with one generic message. Safe methods are never checked.

## Provider Drivers

`src/providers/` holds one driver class per provider. Each owns exactly what differs: the fixed endpoint, the form fields, the response field name, and the response shape. Everything else (fail closed, policy checks, secret handling) is shared, so no driver can accidentally be the lenient one.

### reCAPTCHA

`Recaptcha` covers v2 checkbox and v3 score keys through the same siteverify endpoint. v3 answers carry `score` and `action`; v2 answers carry neither. A policy that requires a score or an action therefore fails v2 tokens closed instead of waving them through, so set those policy fields only for v3 keys.

### Turnstile

`Turnstile` verifies through Cloudflare's siteverify endpoint and supports idempotency keys: set one on the request and a retried verification returns the original answer instead of a duplicate-token rejection.

```rust
let request = VerificationRequest::new(token)
    .idempotency_key("550e8400-e29b-41d4-a716-446655440000");
```

Generate one UUID per verification attempt and reuse it only for that retry. Providers without idempotency support ignore the key.

### hCaptcha

`Hcaptcha` verifies through hCaptcha's siteverify endpoint. Set `CAPTCHA_SITE_KEY` (or `with_site_key` on the driver) to bind answers to your site key, which stops a token solved under a different site key of the same account from passing here. Enterprise answers may carry a `score`; a policy minimum applies to it.

### Custom Providers

`CaptchaProvider` is public. A custom provider implements `name`, `response_field`, and `verify`, and joins the same `Captcha` service, rule, and middleware. It must fail closed: return an error rather than inventing an answer.

## Policy Checks

A provider success alone is not enough: a token solved on another site, for another action, or with a bot-like score must not pass. `VerificationPolicy` in `src/verification.rs` is checked against every successful answer:

```rust
use rupirate::captcha::VerificationPolicy;

let policy = VerificationPolicy::new()
    .hostname("example.com")
    .action("signup")
    .min_score_permille(500);
```

The hostname comparison is exact and case-insensitive, with a trailing dot ignored; subdomains and suffix lookalikes do not pass. The action comparison is exact. The score minimum is in permille, so `500` means 0.5. A required value the provider did not return is a mismatch, never a pass.

Set the standing policy through the environment (`CAPTCHA_EXPECTED_HOSTNAME`, `CAPTCHA_EXPECTED_ACTION`, `CAPTCHA_MIN_SCORE`), or per route through `CaptchaRule::with_policy` and `Captcha::verify_with_policy`.

> [!WARNING]
> Set `CAPTCHA_EXPECTED_HOSTNAME` in production. Without it, a token solved on any site that shares the key pair passes the hostname check by not having one.

## The Validation Rule

`src/rule.rs` puts the failure in the form's validation errors. Attach it to the provider's response field:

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

The rule fails closed with one generic message that reveals nothing about which check caught the submission. `CaptchaRule::with_policy` applies a per-route policy, such as a stricter action on signup than elsewhere.

## The Middleware

`src/middleware.rs` verifies before the handler, for routes where the failure is not a form error:

```rust
route
    .post("/signup", signup::store)
    .middleware(rupirate::captcha::verify_captcha);
```

The token is read from the configured provider's response field in the request body, and the visitor's IP is forwarded. When no provider is configured, every checked submission is refused: fail closed, never silently open.

## Verifying in a Handler

Resolve the `Captcha` service and verify directly when you need the outcome, for example to log the score:

```rust
use rupirate::captcha::{Captcha, VerificationRequest};

let verification = captcha
    .verify(VerificationRequest::new(token).remote_ip(ip))
    .await?;
```

Holding a `Verification` is proof the check passed: it carries the provider name, and the hostname, action, score, and challenge timestamp the provider reported. Failures are `CaptchaError`: `Rejected` with the provider's sanitized error codes, `Unavailable` for network and timeout failures, `MalformedResponse`, `PolicyMismatch`, `InvalidToken`, and `Configuration`. No variant carries the secret or the token, so errors are safe to log.

Pass the framework request's `ip()` as the remote IP, never a forwarded-for header you have not verified.

## Token Replay and Expiry

Tokens are single-use and short-lived at every provider. A replayed or expired token is rejected with the provider's duplicate or timeout error code, and this package surfaces it as `Rejected` with that code. There is no automatic retry: a verification that times out may already have spent the token, so retrying it would fail as a duplicate. The one safe retry path is Turnstile's idempotency key.

A form that fails other validation needs a fresh token on resubmission. The widget issues one when it re-renders; do not store and resubmit the spent token.

## Testing

Verification goes through the framework HTTP client, so `client::fake()` intercepts it in application tests:

```rust
let fake = laravel::http::client::fake();
fake.with(
    "*challenges.cloudflare.com*",
    laravel::http::client::response().json(serde_json::json!({
        "success": true,
        "hostname": "example.com",
    })),
);
```

For unit tests around a driver, `CaptchaFake` is a recording transport: queue the answers calls should get, then assert on what was sent. With nothing queued, every call answers a provider success.

```rust
use std::sync::Arc;
use rupirate::captcha::{Captcha, CaptchaFake, Turnstile, VerificationRequest};

let fake = Arc::new(CaptchaFake::new());
fake.queue_json(r#"{"success":false,"error-codes":["timeout-or-duplicate"]}"#);
let captcha = Captcha::new(Arc::new(
    Turnstile::new("test-secret")?.with_transport(fake.clone()),
));
assert!(captcha.verify(VerificationRequest::new("token")).await.is_err());
assert_eq!(fake.sent_count(), 1);
```

Queue a `CaptchaError::Unavailable` to simulate an outage and prove the submission is refused.

## The Honeypot Strategy

The honeypot is the self-hosted strategy (feature `honeypot`, opt-in so provider-only installs do not grow; honeypot-only installs use `default-features = false, features = ["honeypot"]`). You protect a form against spam bots with two invisible fields. The first is a honeypot field that a human never sees and never fills in, so any value in it means a bot filled every field. The second is a signed timestamp that records when the form was rendered, so a submission faster than a human could type, or older than the form should live, is also spam. It is a port of `spatie/laravel-honeypot` for Laravel PHP, rebuilt natively in Rust.

The core pieces are short. `Honeypot` renders the fields and checks submissions. The `validate_honeypot` middleware rejects spam before your handler runs. `SpamResponder` decides what a caught submission receives. `SpamDetectedEvent` tells your application that spam was caught. `HoneypotRule` runs the same check inside the validation pipeline. The honeypot composes with a provider driver on the same form: attach both middlewares, or both rules. Neither strategy replaces the other — the provider asks an external service to vouch for the browser, the honeypot asks the submission itself.

`CaptchaServiceProvider` registers one shared `Honeypot` for the whole application when the feature is on, plus the `honeypot_fields()` helper for MiniJinja templates. A bad field name or scope fails the boot with a clear message instead of silently accepting spam. The running example below is a contact form at `/contact` whose handler is `contact::store`:

```rust
use laravel::container::Inject;
use laravel::http::Response;
use rupirate_captcha::honeypot::{validate_honeypot, Honeypot};

async fn show_form(honeypot: Inject<Honeypot>) -> Response {
    let html = format!(
        "<form method=\"post\" action=\"/contact\">{}<button>Send</button></form>",
        honeypot.render()
    );
    Response::new(html).with_header("content-type", "text/html")
}

route.post("/contact", contact::store).middleware(validate_honeypot);
```

A human submission passes through to `contact::store`. A bot that fills the hidden field, submits in under a second, or carries a tampered or stale token receives a `422` with a generic message. Set `HONEYPOT_SECRET` in production so tokens survive a restart and work across servers.

### Rendering the Fields

`src/honeypot.rs` holds `Honeypot::render`, `Honeypot::fields`, and `HoneypotFields`.

#### The HTML

```rust
let html = honeypot.render();
```

`render` returns the two fields as HTML. The honeypot field sits in a `hidden` container with `aria-hidden="true"`, so no inline style is needed and a strict Content-Security-Policy that bans inline styles still hides the field. The honeypot field name gets a fresh random suffix on every render unless you turn randomization off. The time token is signed for that render and bound to the field name and the scope.

`render` returns an empty string when the honeypot is disabled, so your form renders no fields at all. Every render generates a fresh token, so do not cache a page that contains honeypot fields in a shared response cache.

#### The Fields as Data

```rust
let fields = honeypot.fields();
```

`fields` returns the same render as data instead of HTML. It carries `enabled`, `name_field`, `timing_field`, and `token`. Use it when you render the markup yourself, when you hand the fields to a template as data, or when you build an Inertia page prop.

```rust
let html = fields.html();
```

`HoneypotFields::html` renders the same HTML `render` produces for these fields. It returns an empty string when the honeypot is disabled.

### Checking Submissions with the Middleware

`src/honeypot/middleware.rs` holds `validate_honeypot` and `protect_against_spam`.

```rust
route.post("/contact", contact::store).middleware(validate_honeypot);
```

The middleware checks every submission that is not a `GET`, `HEAD`, or `OPTIONS` request. It rejects a submission when the honeypot field holds any value, when the time token is missing, malformed, forged, or from the future, when the form was submitted faster than `HONEYPOT_SECONDS`, or when the form is older than `HONEYPOT_MAX_SECONDS`. A missing honeypot field is also spam when the fields are required, or when a token was supplied without it.

The middleware reads the whole body as values, not as a flat string map. A JSON body with nested fields elsewhere in it still validates, and an uploaded file can never stand in for the trap field or the token. Query parameters cannot replace body fields.

The check treats only null and exactly empty text as an empty honeypot field. A field filled with only spaces counts as filled. A trap field submitted as a number, boolean, array, or object also counts as filled, and a token submitted as anything but a string counts as invalid.

```rust
let fields: std::collections::HashMap<String, String> = request.parse().unwrap_or_default();
honeypot.validate(&fields)?; // Err(HoneypotError) on spam
```

You can also validate by hand in a handler. `validate` takes a string map, `validate_values` takes JSON values, and `validate_input` takes the request input tree. All three run the same check and return the same `HoneypotError`. Hand validation does not dispatch the spam event; only the middleware does.

### Spam Responders

`src/honeypot/responder.rs` holds `SpamResponder` and the three built-in responders.

The plain `validate_honeypot` middleware answers spam with `422` and a generic message. The configurable middleware lets you choose another answer:

```rust
use std::sync::Arc;
use rupirate_captcha::honeypot::{protect_against_spam, BlankPageResponder};

route
    .post("/contact", contact::store)
    .middleware(protect_against_spam(Arc::new(BlankPageResponder)));
```

A responder receives the request, the next middleware, and the exact reason, so it can answer differently per reason or deliberately continue the pipeline with `next.run(request).await`. No built-in responder reveals which check caught the submission.

#### The Blank Page Responder

```rust
use rupirate_captcha::honeypot::BlankPageResponder;
```

`BlankPageResponder` returns an empty `200` response. This is the upstream default: the spam submission is silently discarded without telling the bot why. Use it when you want no feedback at all.

#### The Reject Responder

```rust
use rupirate_captcha::honeypot::RejectSpamResponder;
```

`RejectSpamResponder` returns `422` with the message `This form could not be accepted. Reload the page and try again.` This is what the plain `validate_honeypot` middleware does. Use it for API-style forms where the client should know the submission failed.

#### The Redirect Back Responder

```rust
use rupirate_captcha::honeypot::RedirectBackResponder;
```

`RedirectBackResponder` redirects back with `303` to the page the submission came from: the `Referer`, the session previous URL, or the application URL. The browser shows the form again with fresh honeypot fields. Use it for Inertia forms, which need a page response or a redirect and otherwise show an invalid-response dialog. It panics outside an application context, like the framework's own `Redirect::back()`, so only use it inside a request.

#### Your Own Responder

```rust
use std::future::Future;
use std::pin::Pin;
use laravel::http::{Next, Request, Response};
use rupirate_captcha::honeypot::{HoneypotError, RedirectBackResponder, RejectSpamResponder, SpamResponder};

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

Implement `SpamResponder` for any type and pass it to `protect_against_spam` inside an `Arc`. The reason is a `HoneypotError`, so you can match on it: `Filled`, `MissingField`, `MissingToken`, `InvalidToken`, `TooFast`, or `Expired`.

### The Spam Detected Event

`src/honeypot/event.rs` holds `SpamDetectedEvent`.

```rust
use laravel::event::Event;
use rupirate_captcha::honeypot::SpamDetectedEvent;

async fn log_spam(event: Event<SpamDetectedEvent>) {
    log::warn!("spam rejected: {} {} ({})", event.method, event.path, event.reason);
}

Application::configure().with_events(|events, _| {
    events.listen(log_spam);
})
```

The middleware dispatches `SpamDetectedEvent` before the responder runs, so your application can log or count rejected submissions. The event carries the request method, the request path, and the typed reason. It never carries the body, the time token, or the secret.

> [!WARNING]
> A listener error stops the request with that error instead of the spam response. Keep listeners small and infallible, or the spam response never reaches the bot.

Direct `validate` calls and the validation rule do not dispatch this event.

### The Honeypot Validation Rule

`src/honeypot/rule.rs` holds `HoneypotRule`.

```rust
use laravel::validation::{Field, RuleError, Validate, ValidationRule};
use rupirate_captcha::honeypot::HoneypotRule;

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct ContactForm {
    #[validate(required)]
    message: String,
    #[validate(HoneypotRule)]
    honeypot_time: Option<serde_json::Value>,
}
```

Attach `HoneypotRule` to the timing field of a form input to check the whole submission through the normal validation pipeline. The rule is implicit, so it runs even when the timing field is absent or blank. It reads the complete input tree, so a trap field submitted as a number, boolean, array, object, or file counts as filled, and null and exactly empty text count as empty.

```rust
async fn store(request: laravel::http::Request) -> laravel::Result<String> {
    let form = request.validate::<ContactForm>().await?;
    Ok(format!("received {}", form.message))
}
```

Rule failures use the framework's normal validation response, including redirects for session forms and `422` JSON responses for API clients. The rule rejects with a generic message that reveals nothing about which check caught the submission.

Use the middleware for untrusted browser forms. A rule sees values after framework normalization, so it cannot recover a duplicate field the parser already discarded or distinguish whitespace an earlier middleware converted to null. The middleware reads the raw body fields before that normalization.

### Templates

`src/provider.rs` registers the MiniJinja helper when the `honeypot` feature is on.

```html
<form method="post" action="/contact">{{ honeypot_fields() }}</form>
```

The `honeypot_fields()` helper renders the same fields `render` produces, with a fresh token and randomized name on every render. It returns already-escaped safe HTML, so you need no `|safe` filter. The helper uses no inline styles or scripts.

`CaptchaServiceProvider` builds one `Honeypot` for the whole application and shares it between the injected service and the template helper. A token rendered in a view always validates in the middleware, even when no `HONEYPOT_SECRET` is set and the secret is random per process.

### Scopes

`src/honeypot.rs` holds `Honeypot::with_scope`.

```rust
let register = honeypot.with_scope("register");
let html = register.render();
```

A scope binds a token to one form, so a token rendered for the contact form does not validate on the register form. The scope is bound into the signature: the HMAC covers the scope, the timestamp, and the field name together. The scope itself is not in the token text, so the validator must know the expected scope, which is why the middleware uses the configured one.

```rust
let honeypot = honeypot.with_scope("contact");
honeypot.validate(&fields)?;
```

`with_scope` returns a copy bound to another scope. It shares the secret and every other setting with the original. Use one scope per form, such as `register` or `contact`.

> [!NOTE]
> The middleware validates with the configured scope. To scope one form differently, render with `with_scope` and validate the submission yourself in the handler, as above. The shared middleware cannot know which scope a form used.

### Inertia Forms

`src/honeypot.rs` holds `Honeypot::fields` for this.

```rust
use laravel::inertia::{self, props};

let page = inertia::render("Contact", props! {
    honeypot => honeypot.fields(),
});
```

Pass `honeypot.fields()` as a page prop. It serializes to `enabled`, `name_field`, `timing_field`, and `token`. Initialize the client form key named by `honeypot.name_field` to `""` and the key named by `honeypot.timing_field` to `honeypot.token`. Submit those values with the normal JSON form data to a `POST` route using the same protection settings. Do not regenerate the token during submission.

Select `RedirectBackResponder` on the `POST` route:

```rust
use rupirate_captcha::honeypot::{protect_against_spam, RedirectBackResponder};

let protection = protect_against_spam(std::sync::Arc::new(RedirectBackResponder));
```

The redirect returns the client to an Inertia page without validation errors, so Inertia treats the submission as successful while the `POST` handler never runs. Render fresh honeypot fields on that page. Do not use the default empty `200` or the plain `422` for quiet Inertia success.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `CAPTCHA_PROVIDER` | _(empty)_ | `recaptcha`, `turnstile`, or `hcaptcha`; empty disables captcha and fails closed where used |
| `CAPTCHA_SECRET` | _(empty)_ | Provider secret key, required when a provider is set |
| `CAPTCHA_SITE_KEY` | _(empty)_ | Public site key; binds hCaptcha answers to the site key |
| `CAPTCHA_EXPECTED_HOSTNAME` | _(empty)_ | Hostname challenges must be solved on; empty skips the check |
| `CAPTCHA_EXPECTED_ACTION` | _(empty)_ | Action name challenges must carry; empty skips the check |
| `CAPTCHA_MIN_SCORE` | _(empty)_ | Minimum score between `0` and `1`, such as `0.5`; empty skips the check |
| `CAPTCHA_TIMEOUT_SECONDS` | `5` | Seconds to wait for the provider before refusing |

The timeout is clamped to 1 to 60 seconds. The secret is handed to the driver at boot and kept in a wrapper whose `Debug` output is a redaction.

### Honeypot Configuration

`src/honeypot/config.rs` holds `HoneypotConfig` (feature `honeypot`). Every value reads from the environment, and every value has the default below.

| Env | Default | Meaning |
|---|---|---|
| `HONEYPOT_ENABLED` | `true` | Whether the check runs at all |
| `HONEYPOT_FIELDS_REQUIRED` | `true` | Whether both fields must be present on every protected submission |
| `HONEYPOT_NAME` | `extra_email` | Honeypot field name |
| `HONEYPOT_VALID_FROM` | `honeypot_time` | Signed timestamp field name |
| `HONEYPOT_RANDOMIZE` | `true` | Add a random suffix to the honeypot field name on every render |
| `HONEYPOT_VALID_FROM_TIMESTAMP` | `true` | Whether the submission-timing check runs |
| `HONEYPOT_SECONDS` | `1` | Minimum seconds between render and submit |
| `HONEYPOT_MAX_SECONDS` | `7200` | Maximum form age in seconds |
| `HONEYPOT_SCOPE` | `honeypot` | Scope the token is bound to |
| `HONEYPOT_SECRET` | _(random per process)_ | HMAC secret for the time token |

When `HONEYPOT_RANDOMIZE` is true, the rendered honeypot field name is the configured name plus a six-character random suffix, such as `extra_email_a3f9b2`. The token carries the name it was rendered with, so validation finds it back without any server-side state.

When `HONEYPOT_VALID_FROM_TIMESTAMP` is false, only the empty honeypot field is checked. A missing, malformed, or future token is ignored. The rendered fields keep the same shape, and the checker finds the randomized trap name by its shape, since no token names it.

When `HONEYPOT_FIELDS_REQUIRED` is false, a submission with both fields absent passes. A partially supplied pair still fails: a trap without a token, or a token without a trap, is spam. Keep it true on registration routes.

When `HONEYPOT_SECRET` is empty, the package generates a random 32-byte secret from the operating system for the running process. Set a fixed secret in production so tokens survive a restart and work across servers. A set secret must be at least 16 bytes: the signed token is an offline oracle anyone with a rendered form can brute-force against, so a short secret fails at boot. `HONEYPOT_SECONDS` must not exceed `HONEYPOT_MAX_SECONDS` either. Rotating the secret invalidates every outstanding form.

Field names must start with an ASCII letter, contain only ASCII letters, digits, or underscores, and be at most 64 bytes. The two field names must differ. A bad name fails the boot with a clear message.

The minimum age defaults to `1` second, matching upstream. The maximum age defaults to `7200` seconds (two hours). Both boundaries are inclusive.

## Migrating from rupirate-honeypot

The honeypot used to be the separate `rupirate-honeypot` crate (last release 0.3.0); it is now this package's `honeypot` feature. Replace the dependency with `rupirate-captcha` with `features = ["honeypot"]` (add `default-features = false` if you use no provider driver), change paths from `rupirate_honeypot::X` to `rupirate_captcha::honeypot::X`, register `CaptchaServiceProvider` instead of `HoneypotServiceProvider`, and rename `Fields` to `HoneypotFields` and `RejectSpam` to `RejectSpamResponder` — the duplicate aliases are removed, one name per concept. Environment variables, field names, defaults, responders, the spam event, the rule, the MiniJinja helper, and the signed-token format are unchanged, so forms rendered before the upgrade still validate after it with the same `HONEYPOT_SECRET`.

## Limitations

- This package verifies tokens on the server. Rendering the browser widget (the provider's JavaScript and site key) stays in your views, as it does upstream.
- Tokens are single-use and short-lived at every provider. A form that fails other validation needs a fresh token on resubmission.
- There is no automatic retry. A verification that times out may already have spent the token; Turnstile's idempotency key is the one safe retry path.
- Provider endpoints are fixed constants. There is no setting to point verification at another address, which also means a provider that moves its endpoint needs a package update.
- Honeypot tokens are stateless and can be replayed within their lifetime, so use CSRF protection and throttling alongside the honeypot. A token rendered on one server only validates on another when both share `HONEYPOT_SECRET`; keep server clocks synchronized, since a token from a later clock reads as from the future. With `HONEYPOT_FIELDS_REQUIRED` false, a submission with both fields absent passes by design. The honeypot middleware validates with the configured scope; per-form scopes need manual validation in the handler.
- Upstream honeypot encrypts its timestamp with the application key and stores the randomized name in the session; this port signs the timestamp with HMAC-SHA256 and binds the randomized name into the token instead, so it needs no session and no confidentiality.
- Scores are compared in permille. A provider score with more than three decimal places is rounded to the nearest permille before comparison.

## License

MIT
