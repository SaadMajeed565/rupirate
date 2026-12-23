# rupirate-captcha

[![crates.io](https://img.shields.io/crates/v/rupirate-captcha.svg)](https://crates.io/crates/rupirate-captcha)
[![downloads](https://img.shields.io/crates/d/rupirate-captcha.svg)](https://crates.io/crates/rupirate-captcha)
[![license](https://img.shields.io/crates/l/rupirate-captcha.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-captcha/LICENSE)
[![docs.rs](https://docs.rs/rupirate-captcha/badge.svg)](https://docs.rs/rupirate-captcha)

Form bot protection for Laravel Rust, with one purpose: prove a form submission is human. Two strategies compose on the same form. External providers (reCAPTCHA, Cloudflare Turnstile, and hCaptcha) verify a browser token through one API, and a self-hosted honeypot catches bots with a hidden trap field and a signed timestamp, with no external service involved.

## Features

- Three provider drivers in one crate: `Recaptcha` (v2 and v3), `Turnstile`, and `Hcaptcha`, each behind its own Cargo feature, all on by default.
- One verification API over all of them: a `Captcha` service, a `CaptchaRule` validation rule, and a `verify_captcha` middleware.
- Fail-closed verification: network errors, timeouts, malformed provider answers, and policy mismatches all refuse the submission.
- Policy checks on the provider's yes: expected hostname, expected action, and a minimum score, with a missing value counting as a mismatch.
- Secret-safe by construction: fixed provider endpoints, no redirect following, response size caps, and the secret never appears in errors, logs, or `Debug` output.
- A `CaptchaFake` recording transport for tests, and verification through the framework HTTP client so `client::fake()` intercepts it too.
- A self-hosted honeypot strategy behind the opt-in `honeypot` feature: a hidden trap field with a per-render randomized name plus an HMAC-signed timestamp that rejects too-fast, stale, future, and forged submissions, with spam responders, a `SpamDetectedEvent`, its own validation rule, and a MiniJinja `honeypot_fields()` helper.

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

Examples use the facade paths (`rupirate::captcha::...`). If you installed the crate directly, use `rupirate_captcha::...` instead.

**Note:** the facade `captcha` feature enables the three provider drivers. For providers plus the honeypot, enable the facade forwarding feature instead:

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["captcha_honeypot"] }
```

A honeypot-only install (no provider drivers), or a single-driver install, names the direct crate:

```toml
[dependencies]
# Honeypot only, no provider drivers:
rupirate-captcha = { version = "0.3.0", default-features = false, features = ["honeypot"] }
# One driver only:
# rupirate-captcha = { version = "0.3.0", default-features = false, features = ["turnstile"] }
```

Register the provider in your application:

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

A half-configured captcha (a provider with no secret, an unknown provider, a bad minimum score) fails the boot with a clear message. With no provider configured, the application boots and captcha fails closed where it is used.

## Quick Start

This example guards a signup form with Turnstile. You render the provider's widget on the form with your site key, and the widget fills the `cf-turnstile-response` field in the submission. The middleware verifies the token before the handler runs:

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

A missing token, a rejected token, an unreachable provider, and a policy mismatch all answer `422` with one generic message. Safe methods are never checked.

You can also verify in a handler through the service, with a per-route policy:

```rust
use laravel::container::Inject;
use rupirate::captcha::{Captcha, VerificationPolicy, VerificationRequest};

async fn verify_signup(
    captcha: Inject<Captcha>,
    token: String,
) -> Result<(), rupirate::captcha::CaptchaError> {
    let policy = VerificationPolicy::new()
        .hostname("example.com")
        .action("signup")
        .min_score_permille(500);
    let verification = captcha
        .verify_with_policy(VerificationRequest::new(token), &policy)
        .await?;
    println!("verified by {}", verification.provider);
    Ok(())
}
```

## Configuration

| Env var | Default | Description |
|---|---|---|
| `CAPTCHA_PROVIDER` | empty | `recaptcha`, `turnstile`, or `hcaptcha`. Empty disables captcha and fails closed where used. |
| `CAPTCHA_SECRET` | empty | Provider secret key. Required when a provider is set. |
| `CAPTCHA_SITE_KEY` | empty | Public site key. Binds hCaptcha answers to the site key. |
| `CAPTCHA_EXPECTED_HOSTNAME` | empty | Hostname challenges must be solved on. Empty skips the check. |
| `CAPTCHA_EXPECTED_ACTION` | empty | Action name challenges must carry. Empty skips the check. |
| `CAPTCHA_MIN_SCORE` | empty | Minimum score between `0` and `1`, such as `0.5`. Empty skips the check. |
| `CAPTCHA_TIMEOUT_SECONDS` | `5` | Seconds to wait for the provider before refusing. Clamped to 1 to 60. |

With the `honeypot` feature, the same provider registers the honeypot from its own environment:

| Env var | Default | Description |
|---|---|---|
| `HONEYPOT_ENABLED` | `true` | Whether the check runs. |
| `HONEYPOT_FIELDS_REQUIRED` | `true` | Whether both fields must be present on every protected submission. |
| `HONEYPOT_NAME` | `extra_email` | Honeypot field name. A random suffix is added per render unless randomization is off. |
| `HONEYPOT_VALID_FROM` | `honeypot_time` | Signed timestamp field name. |
| `HONEYPOT_RANDOMIZE` | `true` | Randomize the honeypot field name on every render. |
| `HONEYPOT_VALID_FROM_TIMESTAMP` | `true` | Whether the timing check runs. |
| `HONEYPOT_SECONDS` | `1` | Minimum seconds between render and submit. |
| `HONEYPOT_MAX_SECONDS` | `7200` | Maximum form age in seconds. |
| `HONEYPOT_SCOPE` | `honeypot` | Scope the token is bound to. |
| `HONEYPOT_SECRET` | random per process | HMAC secret, at least 16 bytes when set. Set a long random value in production. |

## The Honeypot Strategy

With the `honeypot` feature on, you render the fields into your form and protect the route that accepts it. This example is a contact form:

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

Or render `{{ honeypot_fields() }}` in a MiniJinja template. A bot that fills the hidden field, submits in under a second, or carries a tampered or stale token receives a `422` with a generic message. Set `HONEYPOT_SECRET` in production so tokens survive a restart and work across servers. The honeypot and a provider driver compose on the same form: attach both middlewares, or both rules.

## Migrating from rupirate-honeypot

The honeypot used to be the separate `rupirate-honeypot` crate. It is now this package's `honeypot` feature. Replace the dependency with `rupirate-captcha` with `features = ["honeypot"]` (add `default-features = false` if you use no provider driver), change paths from `rupirate_honeypot::X` to `rupirate_captcha::honeypot::X`, register `CaptchaServiceProvider` instead of `HoneypotServiceProvider`, and rename `Fields` to `HoneypotFields` and `RejectSpam` to `RejectSpamResponder`. Environment variables, field names, defaults, and the signed-token format are unchanged, so forms rendered before the upgrade still validate after it with the same `HONEYPOT_SECRET`.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-captcha/DOCUMENTATION.md) for the full guide: the provider drivers, policy checks, the rules and middleware, the honeypot strategy, testing, and the API reference.

## Limitations

- This package verifies tokens on the server. Rendering the browser widget, with the provider's JavaScript and your site key, stays in your views.
- Tokens are single-use and short-lived at every provider. A form that fails other validation needs a fresh token on resubmission.
- Honeypot tokens are stateless and can be replayed within their lifetime, so use CSRF protection and throttling alongside the honeypot.
- There is no automatic retry. A verification that times out may already have spent the token, so retrying it would fail as a duplicate. Turnstile's idempotency key is the one safe retry path.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-captcha/LICENSE).
