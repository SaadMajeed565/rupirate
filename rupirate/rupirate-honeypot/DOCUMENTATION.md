# rupirate-honeypot

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Rendering the Fields](#rendering-the-fields)
  - [The HTML](#the-html)
  - [The Fields as Data](#the-fields-as-data)
- [Checking Submissions with the Middleware](#checking-submissions-with-the-middleware)
- [Spam Responders](#spam-responders)
  - [The Blank Page Responder](#the-blank-page-responder)
  - [The Reject Responder](#the-reject-responder)
  - [The Redirect Back Responder](#the-redirect-back-responder)
  - [Your Own Responder](#your-own-responder)
- [The Spam Detected Event](#the-spam-detected-event)
- [The Validation Rule](#the-validation-rule)
- [Templates](#templates)
- [Scopes](#scopes)
- [Inertia Forms](#inertia-forms)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You protect a form against spam bots with two invisible fields. The first is a honeypot field that a human never sees and never fills in, so any value in it means a bot filled every field. The second is a signed timestamp that records when the form was rendered, so a submission faster than a human could type, or older than the form should live, is also spam.

The core pieces are short. `Honeypot` renders the fields and checks submissions. The `validate_honeypot` middleware rejects spam before your handler runs. `SpamResponder` decides what a caught submission receives. `SpamDetectedEvent` tells your application that spam was caught. `HoneypotRule` runs the same check inside the validation pipeline.

The running example in this guide is a contact form. It lives at `/contact`, its scope is `contact`, and its handler is `contact::store`. Every example uses that form, so you can follow one form from render to rejection.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.2", features = ["honeypot"] }
```

```bash
# Or with cargo:
cargo add rupirate --features honeypot
```

Examples use the facade paths (`rupirate::honeypot::`). If you installed the crate directly, use `rupirate_honeypot::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-honeypot = "0.1.3"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-honeypot = { path = "../rupirate-honeypot" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::honeypot::HoneypotServiceProvider);
})
```

The provider registers one shared `Honeypot` for the whole application. It also registers the `honeypot_fields()` helper for MiniJinja templates. A bad field name or scope fails the boot with a clear message instead of silently accepting spam.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

Render the fields into your form:

```rust
use laravel::container::Inject;
use laravel::http::Response;
use rupirate::honeypot::Honeypot;

async fn show_form(honeypot: Inject<Honeypot>) -> Response {
    let html = format!(
        "<form method=\"post\" action=\"/contact\">{}<button>Send</button></form>",
        honeypot.render()
    );
    Response::new(html).with_header("content-type", "text/html")
}
```

Protect the route that accepts the form:

```rust
use rupirate::honeypot::validate_honeypot;

route.post("/contact", contact::store).middleware(validate_honeypot);
```

A human submission passes through to `contact::store`. A bot that fills the hidden field, submits in under a second, or carries a tampered or stale token receives a `422` with a generic message. Set `HONEYPOT_SECRET` in production so tokens survive a restart and work across servers.

## Rendering the Fields

`src/honeypot.rs` holds `Honeypot::render`, `Honeypot::fields`, and `Fields`.

### The HTML

```rust
let html = honeypot.render();
```

`render` returns the two fields as HTML. The honeypot field sits in a `hidden` container with `aria-hidden="true"`, so no inline style is needed and a strict Content-Security-Policy that bans inline styles still hides the field. The honeypot field name gets a fresh random suffix on every render unless you turn randomization off. The time token is signed for that render and bound to the field name and the scope.

`render` returns an empty string when the honeypot is disabled, so your form renders no fields at all. Every render generates a fresh token, so do not cache a page that contains honeypot fields in a shared response cache.

### The Fields as Data

```rust
let fields = honeypot.fields();
```

`fields` returns the same render as data instead of HTML. It carries `enabled`, `name_field`, `timing_field`, and `token`. Use it when you render the markup yourself, when you hand the fields to a template as data, or when you build an Inertia page prop.

```rust
let html = fields.html();
```

`Fields::html` renders the same HTML `render` produces for these fields. It returns an empty string when the honeypot is disabled.

## Checking Submissions with the Middleware

`src/middleware.rs` holds `validate_honeypot` and `protect_against_spam`.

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

## Spam Responders

`src/responder.rs` holds `SpamResponder` and the three built-in responders.

The plain `validate_honeypot` middleware answers spam with `422` and a generic message. The configurable middleware lets you choose another answer:

```rust
use std::sync::Arc;
use rupirate::honeypot::{protect_against_spam, BlankPageResponder};

route
    .post("/contact", contact::store)
    .middleware(protect_against_spam(Arc::new(BlankPageResponder)));
```

A responder receives the request, the next middleware, and the exact reason, so it can answer differently per reason or deliberately continue the pipeline with `next.run(request).await`. No built-in responder reveals which check caught the submission.

### The Blank Page Responder

```rust
use rupirate::honeypot::BlankPageResponder;
```

`BlankPageResponder` returns an empty `200` response. This is the upstream default: the spam submission is silently discarded without telling the bot why. Use it when you want no feedback at all.

### The Reject Responder

```rust
use rupirate::honeypot::RejectSpam;
```

`RejectSpam` returns `422` with the message `This form could not be accepted. Reload the page and try again.` This is what the plain `validate_honeypot` middleware does. Use it for API-style forms where the client should know the submission failed.

### The Redirect Back Responder

```rust
use rupirate::honeypot::RedirectBackResponder;
```

`RedirectBackResponder` redirects back with `303` to the page the submission came from: the `Referer`, the session previous URL, or the application URL. The browser shows the form again with fresh honeypot fields. Use it for Inertia forms, which need a page response or a redirect and otherwise show an invalid-response dialog. It panics outside an application context, like the framework's own `Redirect::back()`, so only use it inside a request.

### Your Own Responder

```rust
use std::future::Future;
use std::pin::Pin;
use laravel::http::{Next, Request, Response};
use rupirate::honeypot::{HoneypotError, RedirectBackResponder, RejectSpam, SpamResponder};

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
            RejectSpam.respond(request, next, reason).await
        })
    }
}
```

Implement `SpamResponder` for any type and pass it to `protect_against_spam` inside an `Arc`. The reason is a `HoneypotError`, so you can match on it: `Filled`, `MissingField`, `MissingToken`, `InvalidToken`, `TooFast`, or `Expired`.

## The Spam Detected Event

`src/event.rs` holds `SpamDetectedEvent`.

```rust
use laravel::event::Event;
use rupirate::honeypot::SpamDetectedEvent;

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

## The Validation Rule

`src/rule.rs` holds `HoneypotRule`.

```rust
use laravel::validation::{Field, RuleError, Validate, ValidationRule};
use rupirate::honeypot::HoneypotRule;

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

## Templates

`src/provider.rs` registers the MiniJinja helper.

```html
<form method="post" action="/contact">{{ honeypot_fields() }}</form>
```

The `honeypot_fields()` helper renders the same fields `render` produces, with a fresh token and randomized name on every render. It returns already-escaped safe HTML, so you need no `|safe` filter. The helper uses no inline styles or scripts.

The provider builds one `Honeypot` for the whole application and shares it between the injected service and the template helper. A token rendered in a view always validates in the middleware, even when no `HONEYPOT_SECRET` is set and the secret is random per process.

## Scopes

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

## Inertia Forms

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
use rupirate::honeypot::{protect_against_spam, RedirectBackResponder};

let protection = protect_against_spam(std::sync::Arc::new(RedirectBackResponder));
```

The redirect returns the client to an Inertia page without validation errors, so Inertia treats the submission as successful while the `POST` handler never runs. Render fresh honeypot fields on that page. Do not use the default empty `200` or the plain `422` for quiet Inertia success.

## Configuration

`src/config.rs` holds `HoneypotConfig`. Every value reads from the environment, and every value has the default below.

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

When `HONEYPOT_VALID_FROM_TIMESTAMP` is false, only the empty honeypot field is checked. A missing, malformed, or future token is ignored. The rendered fields keep the same shape.

When `HONEYPOT_FIELDS_REQUIRED` is false, a submission with both fields absent passes. A partially supplied pair still fails: a trap without a token, or a token without a trap, is spam. Keep it true on registration routes.

When `HONEYPOT_SECRET` is empty, the crate generates a random 32-byte secret from the operating system for the running process. Set a fixed secret in production so tokens survive a restart and work across servers. Rotating the secret invalidates every outstanding form.

Field names must start with an ASCII letter, contain only ASCII letters, digits, or underscores, and be at most 64 bytes. The two field names must differ. A bad name fails the boot with a clear message.

The minimum age defaults to `1` second, matching upstream. The maximum age defaults to `7200` seconds (two hours). Both boundaries are inclusive.

## Limitations

- Tokens are stateless and can be replayed within their lifetime, so use CSRF protection and throttling alongside the honeypot. There is no server-side record of used tokens.
- A token rendered on one server only validates on another when both share `HONEYPOT_SECRET`. Keep server clocks synchronized: a token rendered at a later clock than the validating server reads as from the future and is rejected.
- With `HONEYPOT_FIELDS_REQUIRED` false, a submission carrying a randomized trap field but no token is treated as having no honeypot fields. The trap name is only known from the token, so without a token the middleware cannot find it. Keep the fields required when this matters.
- The middleware validates with the configured scope. Per-form scopes need manual validation in the handler, as shown in [Scopes](#scopes).
- Upstream encrypts its timestamp with the application key; this port signs it with HMAC-SHA256 instead. The token carries the timestamp in plain text, and the signature proves it was issued by your server. No confidentiality is needed, and key rotation is a plain secret change.
- Upstream renders its fields through a Blade component and stores the randomized name in the session. This port binds the randomized name into the signed token instead, so it needs no session.

## License

MIT
