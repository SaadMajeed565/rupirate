# rupirate-mailbox

[![crates.io](https://img.shields.io/crates/v/rupirate-mailbox.svg)](https://crates.io/crates/rupirate-mailbox)
[![downloads](https://img.shields.io/crates/d/rupirate-mailbox.svg)](https://crates.io/crates/rupirate-mailbox)
[![license](https://img.shields.io/crates/l/rupirate-mailbox.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailbox/LICENSE)
[![docs.rs](https://docs.rs/rupirate-mailbox/badge.svg)](https://docs.rs/rupirate-mailbox)

The framework's mail is send-only. This package is the receiving half: Mailgun, Postmark, SendGrid, Amazon SES, and Resend as feature-gated drivers of one package. Each driver verifies the provider's webhook fail-closed, parses the delivery under shared size limits, and the `Mailbox` routes it by recipient, sender, or subject to your handlers, deduplicated against provider retries.

## Features

- Five provider drivers behind one routing API: Mailgun (HMAC signature), Postmark and SendGrid (basic-auth credentials, SendGrid optionally ECDSA-signed), SES through SNS (RSA signature with a host-validated certificate fetch), and Resend (Svix signature).
- Verification before parsing, empty secrets refused at construction, freshness windows against replay, and deduplication on the provider's delivery id.
- Routing by recipient pattern, sender pattern, or subject, with a fallback; first match wins.
- Bounded everything: payload, body, attachment size and count, headers. Attachment filenames are sanitized against path traversal, and saving refuses to overwrite.
- Honest trust model: a verified webhook proves the provider sent the delivery, not that the named sender sent the email. SPF, DKIM, and DMARC verdicts are carried where the provider reports them, and the HTML body is documented as untrusted markup.
- Replies compose with the framework's mail through `reply_recipient()` and `reply_subject()`.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["mailbox"] }
```

```bash
# Or with cargo:
cargo add rupirate --features mailbox
```

Or install the crate directly:

```toml
[dependencies]
rupirate-mailbox = "0.2.0"
```

All five provider drivers are compiled in by default. On a direct install, turn the ones you do not use off with the crate features `mailgun`, `postmark`, `sendgrid`, `ses`, and `resend` (for example `default-features = false, features = ["postmark"]`).

Examples use the facade paths (`rupirate::mailbox::...`). If you installed the crate directly, use `rupirate_mailbox::...` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-mailbox = "0.2.0"
```


Register the provider in your application:

```rust
use laravel::Application;
use rupirate::mailbox::MailboxServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(MailboxServiceProvider);
});
```

The provider registers the `Mailbox`, the configured driver, and the built-in endpoint route. It ships no migrations.

## Quick Start

This example is a support inbox at `support@example.com` that opens a ticket per email. Set the provider and its credentials in `.env`. It uses Postmark, whose inbound webhook authenticates with basic-auth credentials in the webhook URL:

```text
MAILBOX_PROVIDER=postmark
MAILBOX_USERNAME=hook
MAILBOX_PASSWORD=<redacted>
```

Register routes on the injected `Mailbox` where your application boots, and point the provider's inbound webhook at `POST /mailbox/inbound`:

```rust
use rupirate::mailbox::{InboundEmail, Mailbox};

// In your app this is the injected Mailbox; built here so the
// example stands alone.
let mailbox = Mailbox::new();
mailbox
    .to("support@example.com", |email: &InboundEmail| {
        let subject = email.subject.clone();
        async move {
            // Open a ticket from the subject and email.text_body.
            let _ = subject;
            Ok(())
        }
    })
    .fallback(|_email: &InboundEmail| async move { Ok(()) });
```

**Note:** In your own handler, `mailbox.receive_request(&driver, &mut request)` receives a JSON or form-encoded delivery straight from the framework request, reading the exact raw body and headers itself. Mailgun and SendGrid post `multipart/form-data`, which the framework reads into input fields and uploaded files rather than raw bytes, so neither the built-in endpoint nor `receive_request` can carry their fields. For those providers, extract the fields and files in your own handler and call `Mailbox::receive` with a `WebhookRequest::form`, as the [documentation](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailbox/DOCUMENTATION.md#your-own-endpoint) shows. Verification runs over the same fields either way.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `MAILBOX_PROVIDER` | _(empty)_ | `mailgun`, `postmark`, `sendgrid`, `ses`, or `resend`; empty disables the endpoint |
| `MAILBOX_SECRET` | _(empty)_ | Mailgun webhook signing key or Resend `whsec_` secret |
| `MAILBOX_USERNAME` | _(empty)_ | Basic-auth username from the webhook URL (Postmark, SendGrid) |
| `MAILBOX_PASSWORD` | _(empty)_ | Basic-auth password from the webhook URL (Postmark, SendGrid) |
| `MAILBOX_TOPIC_ARN` | _(empty)_ | SNS topic ARN deliveries must come from (SES) |
| `MAILBOX_AUTO_CONFIRM_SUBSCRIPTION` | `false` | Confirm SNS subscriptions automatically (SES) |
| `MAILBOX_PATH` | `/mailbox/inbound` | Built-in endpoint path |
| `MAILBOX_ROUTE_ENABLED` | `true` | Register the built-in endpoint route |
| `MAILBOX_MAX_PAYLOAD_BYTES` | `10485760` | Largest raw payload accepted |
| `MAILBOX_MAX_ATTACHMENT_BYTES` | `10485760` | Largest single attachment accepted |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailbox/DOCUMENTATION.md) for the full guide: routing, per-provider setup and verification, attachments, the trust model, deduplication, and errors.

## Limitations

- The built-in endpoint and `Mailbox::receive_request` accept JSON and form-encoded deliveries. Mailgun and SendGrid multipart deliveries go through your own handler into `Mailbox::receive` with a `WebhookRequest::form`.
- Resend's received-email webhook carries metadata, not bodies; fetch the full message from Resend's receiving API when you need it.
- SES deliveries from an S3-action receipt rule carry metadata only; use an SNS action for inline raw mail.
- The default deduplication store is in-memory and bounded; implement `DedupStore` over your database for more than one process.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailbox/LICENSE).
