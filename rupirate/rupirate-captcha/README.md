# rupirate-captcha

Form bot protection for Laravel Rust: reCAPTCHA, Cloudflare Turnstile, and hCaptcha as drivers of one package, plus a self-hosted honeypot strategy, with validation rules and middleware.

Laravel Rust has no captcha or honeypot support at all. This package is that layer — one purpose, prove a form submission is human, with two strategies that compose on the same form. The provider drivers follow the shape of the Laravel PHP captcha packages (`anhskohbo/no-captcha`, `biscolab/laravel-recaptcha`, and the Turnstile and hCaptcha packages) rebuilt natively; the honeypot is a port of `spatie/laravel-honeypot`. It is not affiliated with Google, Cloudflare, hCaptcha, Spatie, or Laravel.

## Features

- Three provider drivers in one crate: `Recaptcha` (v2 and v3), `Turnstile`, and `Hcaptcha`, each behind its own Cargo feature, all on by default.
- One verification API over all of them: a `Captcha` service, a `CaptchaRule` validation rule, and a `verify_captcha` middleware.
- Fail-closed verification: network errors, timeouts, malformed provider answers, and policy mismatches all refuse the submission.
- Policy checks on the provider's yes: expected hostname, expected action, and a minimum score, with a missing value counting as a mismatch.
- Secret-safe by construction: fixed provider endpoints, no redirect following, response size caps, and the secret never appears in errors, logs, or `Debug` output.
- A `CaptchaFake` recording transport for tests, and verification through the framework HTTP client so `client::fake()` intercepts it too.
- A self-hosted honeypot strategy behind the opt-in `honeypot` feature: a hidden trap field with a per-render randomized name plus an HMAC-signed timestamp that rejects too-fast, stale, future, and forged submissions — with spam responders, a `SpamDetectedEvent`, its own validation rule, and a MiniJinja `honeypot_fields()` helper. Provider-only installs do not grow: the honeypot's dependencies stay behind its feature.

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

Register the provider and set the environment:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::captcha::CaptchaServiceProvider);
})
```

```bash
CAPTCHA_PROVIDER=turnstile
CAPTCHA_SECRET=your-provider-secret
CAPTCHA_EXPECTED_HOSTNAME=example.com
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

Guard a signup route with the middleware. The widget on the form fills `cf-turnstile-response` (or the field your provider uses), and the token is verified before the handler runs:

```rust
route
    .post("/signup", signup::store)
    .middleware(rupirate::captcha::verify_captcha);
```

Or verify in a handler through the service, with a per-route policy:

```rust
use rupirate::captcha::{Captcha, VerificationPolicy, VerificationRequest};

let policy = VerificationPolicy::new()
    .hostname("example.com")
    .action("signup")
    .min_score_permille(500);
let verification = captcha
    .verify_with_policy(VerificationRequest::new(token), &policy)
    .await?;
```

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


## The Honeypot Strategy

Enable the opt-in feature (honeypot-only installs can also turn the provider drivers off):

```toml
[dependencies]
rupirate-captcha = { version = "0.2.0", features = ["honeypot"] }
# Honeypot only, no provider drivers:
# rupirate-captcha = { version = "0.2.0", default-features = false, features = ["honeypot"] }
```

The same `CaptchaServiceProvider` registers the honeypot. Render the fields into your form and protect the route that accepts it:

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

Or render `{{ honeypot_fields() }}` in a MiniJinja template. A bot that fills the hidden field, submits in under a second, or carries a tampered or stale token receives a `422` with a generic message. Set `HONEYPOT_SECRET` in production so tokens survive a restart and work across servers. The honeypot and a provider driver compose on the same form: attach both middlewares, or both rules.

| Env | Default | Meaning |
|---|---|---|
| `HONEYPOT_ENABLED` | `true` | Whether the check runs |
| `HONEYPOT_FIELDS_REQUIRED` | `true` | Whether both fields must be present on every protected submission |
| `HONEYPOT_NAME` | `extra_email` | Honeypot field name (a random suffix is added per render unless `HONEYPOT_RANDOMIZE` is false) |
| `HONEYPOT_VALID_FROM` | `honeypot_time` | Signed timestamp field name |
| `HONEYPOT_RANDOMIZE` | `true` | Randomize the honeypot field name on every render |
| `HONEYPOT_VALID_FROM_TIMESTAMP` | `true` | Whether the timing check runs |
| `HONEYPOT_SECONDS` | `1` | Minimum seconds between render and submit |
| `HONEYPOT_MAX_SECONDS` | `7200` | Maximum form age in seconds |
| `HONEYPOT_SCOPE` | `honeypot` | Scope the token is bound to |
| `HONEYPOT_SECRET` | _(random per process)_ | HMAC secret, at least 16 bytes when set; set a long random value in production |

## Migrating from rupirate-honeypot

The honeypot used to be the separate `rupirate-honeypot` crate; it is now this package's `honeypot` feature. To migrate: replace the dependency with `rupirate-captcha` with `features = ["honeypot"]` (add `default-features = false` if you use no provider driver), change paths from `rupirate_honeypot::X` to `rupirate_captcha::honeypot::X`, register `CaptchaServiceProvider` instead of `HoneypotServiceProvider`, and rename `Fields` to `HoneypotFields` and `RejectSpam` to `RejectSpamResponder` (the old aliases are gone; one name per concept). Environment variables, field names, defaults, and the signed-token format are unchanged, so forms rendered before the upgrade still validate after it with the same `HONEYPOT_SECRET`.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-captcha/DOCUMENTATION.md) for the full guide: the provider drivers, policy checks, the rules and middleware, the honeypot strategy, testing, and token replay rules.

## Limitations

- This package verifies tokens on the server. Rendering the browser widget (the provider's JavaScript and site key) stays in your views, as it does upstream.
- Tokens are single-use and short-lived at every provider. A form that fails other validation needs a fresh token on resubmission.
- Honeypot tokens are stateless and can be replayed within their lifetime, so use CSRF protection and throttling alongside the honeypot. A token rendered on one server only validates on another when both share `HONEYPOT_SECRET`, and the honeypot middleware validates with the configured scope (per-form scopes need manual validation in the handler).
- There is no automatic retry. A verification that times out may already have spent the token, so retrying it would fail as a duplicate; Turnstile's idempotency key is the one safe retry path.

## License

MIT
