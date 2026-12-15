# rupirate-honeypot

Spam protection for forms, for Laravel Rust.

A hidden honeypot field plus a signed timestamp catch bots that fill every field or submit impossibly fast. It is a port of `spatie/laravel-honeypot` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- Hidden honeypot field with a per-render randomized name, so bots cannot learn one fixed field name.
- Signed time token (HMAC-SHA256, constant-time verification) that rejects too-fast, stale, future, and forged submissions.
- Per-form scopes bind a token to one form, so a token cannot be replayed on another form.
- Spam responders: blank page, `422` rejection, or redirect back, plus your own responder and a `SpamDetectedEvent`.
- A validation rule for the normal validation pipeline, and a MiniJinja `honeypot_fields()` helper.
- Works on forms, JSON, and multipart submissions; query parameters cannot replace body fields.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["honeypot"] }
```

```bash
# Or with cargo:
cargo add rupirate --features honeypot
```

Examples use the facade paths (`rupirate::honeypot::`). If you installed the crate directly, use `rupirate_honeypot::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-honeypot = "0.2.1"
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

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use laravel::container::Inject;
use laravel::http::Response;
use rupirate::honeypot::{validate_honeypot, Honeypot};

async fn show_form(honeypot: Inject<Honeypot>) -> Response {
    let html = format!(
        "<form method=\"post\" action=\"/contact\">{}<button>Send</button></form>",
        honeypot.render()
    );
    Response::new(html).with_header("content-type", "text/html")
}

// Protect the route that accepts the form:
route.post("/contact", contact::store).middleware(validate_honeypot);
```

## Configuration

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
| `HONEYPOT_SECRET` | _(random per process)_ | HMAC secret; set it in production so tokens survive restarts and work across servers |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-honeypot/DOCUMENTATION.md) for the full guide: responders, events, the validation rule, templates, and Inertia forms.

## Limitations

- Tokens are stateless and can be replayed within their lifetime, so use CSRF protection and throttling alongside the honeypot.
- A token rendered on one server only validates on another when both share `HONEYPOT_SECRET`.
- With `HONEYPOT_FIELDS_REQUIRED` false, a submission carrying a randomized trap field but no token is treated as having no honeypot fields.
- The middleware validates with the configured scope. To scope one form differently, render with `with_scope` and validate the submission yourself in the handler.

## License

MIT
