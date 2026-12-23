# rupirate-mailbox

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Routing](#routing)
- [The Inbound Email](#the-inbound-email)
  - [Attachments](#attachments)
  - [Replying](#replying)
- [Trust: Who Sent This?](#trust-who-sent-this)
- [Your Own Endpoint](#your-own-endpoint)
- [Providers](#providers)
  - [Mailgun](#mailgun)
  - [Postmark](#postmark)
  - [SendGrid](#sendgrid)
  - [Amazon SES](#amazon-ses)
  - [Resend](#resend)
- [Deduplication and Retries](#deduplication-and-retries)
- [Errors](#errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Mailbox](#mailbox)
  - [Drivers, message, and errors](#drivers-message-and-errors)
- [Limitations](#limitations)
- [License](#license)

## Introduction

The framework's mail sends. It does not receive. This package is the receiving half: your mail provider posts each inbound email to a webhook, the package verifies that the delivery really came from the provider, parses it into an `InboundEmail` under shared size limits, and routes it to a handler you registered.

Five providers ship as feature-gated drivers of one package. You pick the provider in configuration; your handlers do not change when you switch.

The pieces are:

- `Mailbox` is routing and deduplication. You register handlers on it.
- `InboundEmail` and `Attachment` are the message.
- `Mailgun`, `Postmark`, `SendGrid`, `Ses`, and `Resend` are the provider drivers: verification and parsing per provider.
- `DedupStore` is where seen deliveries live, so provider retries do not run your handler twice.

This guide follows one running example: a support inbox at `support@example.com` that opens a ticket per email.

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

## Getting Started

Set the provider and its credentials in `.env`. This example uses Postmark, whose inbound webhook authenticates with basic-auth credentials in the webhook URL:

```text
MAILBOX_PROVIDER=postmark
MAILBOX_USERNAME=hook
MAILBOX_PASSWORD=<redacted>
```

In Postmark, set the inbound webhook URL to `https://hook:<password>@your-app.example/mailbox/inbound`, with the same username and password. The provider registers `POST /mailbox/inbound` (or your `MAILBOX_PATH`), throttled and body-limited, with no session or CSRF token involved.

A half-configured mailbox (a provider with no secret, an unknown provider name) fails the boot with a clear message. With no provider configured, the endpoint fails closed with a 500.

Register routes on the injected `Mailbox` where your application boots its providers:

```rust
use rupirate::mailbox::{InboundEmail, Mailbox};

// In your app this is the injected Mailbox; built here so the
// example stands alone.
let mailbox = Mailbox::new();
mailbox.to("support@example.com", |email: &InboundEmail| {
    let subject = email.subject.clone();
    let body = email.text_body.clone().unwrap_or_default();
    async move {
        // Open a ticket from the subject and body.
        let _ = (subject, body);
        Ok(())
    }
});
```

Handlers receive the email by reference and return a future. Clone what the handler keeps, as above, or implement the `MailHandler` trait on a struct for handlers with state.

## Routing

`src/mailbox.rs` holds the mailbox. Routes match in registration order; the first match wins.

Route by recipient: an exact address, a whole domain with `*@domain`, or a bare domain:

```rust
mailbox
    .to("support@example.com", support_handler)
    .to("*@billing.example.com", billing_handler);
```

Route by sender or subject when the recipient is shared:

```rust
mailbox
    .from("alerts@monitoring.example.com", alert_handler)
    .subject_contains("[invoice]", invoice_handler);
```

Catch the rest with a fallback, registered last:

```rust
mailbox.fallback(|_email: &InboundEmail| async move { Ok(()) });
```

Mail no route matches, with no fallback, is accepted and dropped, and the log notes it. The provider gets a success answer either way, so it does not retry mail you chose not to handle.

**Warning:** The sender address and the subject are claims anyone can forge. Route on them for convenience; authorize on `email.authentication`, never on the address alone. See [Trust: Who Sent This?](#trust-who-sent-this).

## The Inbound Email

`src/email.rs` defines the message. A handler receives:

| Field | Meaning |
|---|---|
| `id` | The provider's delivery or message identifier, when it sent one |
| `provider` | `mailgun`, `postmark`, `sendgrid`, `ses`, or `resend` |
| `from` | The claimed sender, as a `MailAddress` with optional display name |
| `to`, `cc` | Recipients |
| `reply_to` | The `Reply-To` address, when set |
| `subject` | Sanitized and capped |
| `text_body`, `html_body` | Bodies, when the provider sends them |
| `headers` | Sanitized, capped, names lowercased |
| `attachments` | Sanitized filenames, claimed content types, bytes |
| `authentication` | SPF, DKIM, and DMARC verdicts, when reported |
| `spam_score` | The provider's spam score, when reported |

**Warning:** `html_body` is untrusted markup from a stranger. Rendering it in a browser without a sanitizer is stored XSS. Prefer `text_body` for display, sanitize with a real HTML sanitizer and serve from a separate origin if you must render it, or use `email.escaped_html_body()` to show the markup as inert text.

### Attachments

Filenames are sanitized before you see them: no directory parts, no leading dots, no control characters, bounded length. `../../receipt.pdf` arrives as `receipt.pdf`.

Save an attachment into an existing directory:

```rust
let path = attachment.save_to(std::path::Path::new("storage/inbound"))?;
```

Saving refuses to overwrite an existing file, so a second delivery cannot replace the first one's evidence, and the name can never escape the directory.

The content type is what the sender claimed and proves nothing about the bytes. `attachment.has_risky_extension()` flags executable and active-content extensions as a quarantine hint; sniffing the content is still yours to do, and attachments should never be served inline from your own origin on the claimed type's say-so.

### Replying

Replies go through the framework's mail. This package receives; the framework sends:

```rust
use laravel::mail::{self, Message};

mail::to(email.reply_recipient().address.as_str())
    .send(Message::new().subject(email.reply_subject()).text("Thanks, we are on it."))
    .await?;
```

`reply_recipient()` is the `Reply-To` address when set, otherwise the sender. `reply_subject()` adds one `Re:` prefix, never a stack of them.

## Trust: Who Sent This?

Two different questions hide in every inbound email.

Did the provider really deliver this? The driver answers that before parsing: a signature or credential check, fail-closed, with an empty secret refused at construction. A forged delivery is refused with a 401 and your handler never runs.

Did the named sender really send it? The webhook cannot answer that. Anyone can put any address in a `From` header. What speaks to it is the provider's authentication checks on the sending domain, carried in `email.authentication`:

```rust
if email.authentication.all_passed() {
    // DMARC passed and no reported SPF/DKIM verdict failed.
}
```

`all_passed()` requires a DMARC pass — the only verdict that aligns the visible `From` domain — with no reported SPF/DKIM failure. SPF or DKIM passing alone never counts: an attacker's own domain passes SPF while spoofing your `From`. Postmark and Resend do not report verdicts in their payloads; Mailgun reports SPF only and SendGrid SPF and DKIM, so `all_passed()` is false for them by construction; SES reports all three. Authorize on the individual verdicts only when you know which alignment you are accepting.

## Your Own Endpoint

The request-based helper lives in `src/mailbox.rs` on `Mailbox`, with the extraction in `src/request.rs`. When you run your own endpoint instead of the built-in route, hand the framework request over and the mailbox reads the exact raw body and the headers itself:

```rust
use laravel::container::Inject;
use laravel::http::{Request, Response};
use rupirate::mailbox::{Mailbox, Postmark};

pub async fn inbound(
    mailbox: Inject<Mailbox>,
    mut request: Request,
) -> laravel::Result<Response> {
    let driver = Postmark::new("hook", "s3cret").unwrap();
    mailbox.receive_request(&driver, &mut request).await.map_err(|error| {
        laravel::abort_with(error.http_status(), error.public_message())
    })?;
    Ok(Response::new("Received"))
}
```

`receive_request` verifies, parses, deduplicates, and routes exactly as `Mailbox::receive` does. The exact raw bytes and every header are carried over, so a signature over the raw body (Resend's Svix scheme) verifies over the bytes the provider sent, never over a re-serialized body, and a custom driver sees its own signature header. A form-encoded body is also parsed into fields, with the raw body kept. In a handler the framework has already read the body; in middleware the helper reads it first, under the route's body limit. A missing or invalid signature header is refused by the driver before parsing, as with the built-in endpoint. Because the framework reads the body before a handler runs, a body over the route limit or malformed for its content type is refused by the framework before verification; the bytes that reach verification are still the exact bytes sent. `WebhookRequest::from_request(&mut request)` builds the delivery without receiving it.

Mailgun and SendGrid post `multipart/form-data`, and that shape cannot come through `receive_request`: the framework reads a multipart body into input fields and uploaded files and does not keep the raw bytes, and there is no generic way to read every field and file back out of a framework request. A multipart delivery to `receive_request` is refused. For those providers, extract the fields and files in your own handler (a validated struct with `UploadedFile` fields), build a `WebhookRequest::form`, and call `Mailbox::receive`; verification runs over the same fields. SendGrid's signed webhooks sign the raw multipart body, which a handler's framework request no longer holds, so pass that body with `WebhookRequest::with_body` only when your handler genuinely has the raw bytes from somewhere else.

The byte and form forms stay public for deliveries you already hold, from a queue or a test: `WebhookRequest::raw(headers, body)` and `WebhookRequest::form(headers, fields, files)` into `Mailbox::receive`. When you must get the bytes out of a framework request yourself, `request.content()` returns the exact raw body once the framework has read it (in a handler it has; in middleware, call `request.load_input().await` first), and it returns nothing for a multipart body. The consuming escape hatch is `into_http()`, which unwraps the framework request into an `http::Request` whose body replays the exact bytes for a non-multipart delivery and is empty for a multipart one:

```rust
let http_request = request.into_http();
let headers = http_request
    .headers()
    .iter()
    .filter_map(|(name, value)| {
        value.to_str().ok().map(|value| (name.as_str().to_owned(), value.to_owned()))
    })
    .collect();
let body = laravel::axum::body::to_bytes(http_request.into_body(), 25 * 1024 * 1024)
    .await
    .map_err(|_| laravel::abort_with(400, "the webhook body could not be read"))?;
mailbox
    .receive(&driver, WebhookRequest::raw(headers, body.to_vec()))
    .await
    .map_err(|error| laravel::abort_with(error.http_status(), error.public_message()))?;
```

You do not need that path for a normal endpoint: `receive_request` does the same extraction without consuming the request.

## Providers

The drivers live in `src/drivers/`, one file per provider. Verification always runs before parsing, and the shared limits bound every payload, body, and attachment.

### Mailgun

Create a route in Mailgun that forwards to your webhook, and set the webhook signing key (not the API key) as `MAILBOX_SECRET`. Verification is Mailgun's documented scheme: an HMAC-SHA256 signature over the timestamp and token, plus a 15-minute freshness window. The token is the deduplication key.

Mailgun posts `multipart/form-data`. The framework reads multipart bodies into input fields and uploaded files rather than raw bytes, so the built-in endpoint cannot see the fields and refuses multipart deliveries with a 415. Receive them in your own handler instead: extract the fields and files (a validated struct with `UploadedFile` fields), build a `WebhookRequest::form`, and call `Mailbox::receive` with the `Mailgun` driver (see [Your Own Endpoint](#your-own-endpoint) for why `receive_request` cannot carry a multipart delivery). Verification runs over the same fields either way. Set `MAILBOX_ROUTE_ENABLED=false` if you do not want the built-in route.

### Postmark

Set the inbound stream's webhook URL to include basic-auth credentials, and the same credentials in `MAILBOX_USERNAME` and `MAILBOX_PASSWORD`. A delivery without the exact credentials is refused before parsing. Postmark posts JSON, so the built-in endpoint handles it directly. Attachments arrive base64-encoded and are decoded under the size limits.

### SendGrid

Set the Inbound Parse destination URL to include basic-auth credentials, and the same credentials in `MAILBOX_USERNAME` and `MAILBOX_PASSWORD`. Like Mailgun, SendGrid posts multipart, so deliveries go through your own handler into `Mailbox::receive` with a `WebhookRequest::form`.

When you enable SendGrid's signed webhooks, also configure the verification key on the driver with `SendGrid::with_signed_webhooks`. The ECDSA signature over the timestamp and raw body is then verified as well, which needs the raw body: pass it with `WebhookRequest::with_body` when your handler has it. A delivery with a missing or bad signature is refused.

### Amazon SES

Create a receipt rule with an SNS action publishing to a topic, and subscribe your endpoint (`POST /mailbox/inbound`) to the topic. Verification is SNS's RSA signature over the canonical message fields. The signing certificate is fetched only from a host-validated `https://sns.<region>.amazonaws.com/...pem` URL, with no redirects, a size cap, and caching, so a delivery cannot point the fetch at an internal address.

Set `MAILBOX_TOPIC_ARN` to your topic; it is required. Without a pin, any AWS account's SNS topic could deliver correctly signed mail to your endpoint, because the signature proves SNS sent it, not that you asked for it — so an unpinned driver refuses every delivery. The signed timestamp must also be within an hour, so a captured delivery cannot be replayed later.

Subscription confirmations are answered successfully without confirming, unless you set `MAILBOX_AUTO_CONFIRM_SUBSCRIPTION=true`, which visits the host-validated subscribe URL. Confirm in the AWS console or turn it on deliberately.

An SNS-action rule sends the raw message inline, and the package parses the MIME itself: text and HTML bodies, attachments, encoded-word subjects. An S3-action rule sends metadata only; the email is then built from that metadata with no bodies. Use an SNS action for inline mail.

### Resend

Set `MAILBOX_SECRET` to the webhook signing secret (`whsec_...`). Verification is the Svix scheme Resend uses: an HMAC-SHA256 signature over the delivery id, timestamp, and raw body, with a 5-minute freshness window. Events other than `email.received` are verified, then ignored with a success answer.

Resend's received-email webhook carries metadata (sender, recipients, subject, attachment names), not bodies or attachment contents. The parsed email therefore has no text or HTML body and no attachments. The Resend email id rides in the `x-resend-email-id` header; fetch the full message from Resend's receiving API when you need it.

## Deduplication and Retries

Providers retry deliveries that do not answer success, and sometimes redeliver after one that did. The mailbox deduplicates on the provider's delivery identifier (Mailgun's token, Postmark's message id, SendGrid's `Message-ID`, the SNS message id, Resend's delivery id): a duplicate answers success without running your handler again.

A handler error answers 500 and releases the deduplication claim, so the provider's retry is processed again. Make handlers idempotent anyway: a crash between handling and answering still redelivers.

The default store is in-memory and bounded to the 10,000 most recent deliveries, evicted oldest-first. A retry arriving after eviction or a restart runs the handler again. For more than one process, implement `DedupStore` over your database (a unique column and an insert, so the claim is atomic) and pass it with `Mailbox::with_dedup`.

A delivery with no provider identifier is never deduplicated. Guessing a key from the contents would eventually swallow a legitimate repeat email.

## Errors

`src/error.rs` defines `MailboxError`. No variant carries a secret or any part of the email, so errors are safe to log. The built-in endpoint answers with a generic message; details stay in the log, so a forger learns nothing about which check refused them.

| Error | HTTP | Meaning |
|---|---|---|
| `Configuration` | 500 | No provider, empty secret, or unknown provider |
| `VerificationFailed` | 401 | Bad or missing signature or credentials, stale timestamp, untrusted certificate |
| `MalformedPayload` | 400 | The payload is not the documented shape |
| `TooLarge` | 413 | Payload, body, or attachment over its cap |
| `Ignored` | 200 | A valid event that is not inbound email; no handler ran |
| `Handler` | 500 | Your handler failed; the provider will retry |

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `MAILBOX_PROVIDER` | _(empty)_ | `mailgun`, `postmark`, `sendgrid`, `ses`, or `resend`; empty disables the endpoint |
| `MAILBOX_SECRET` | _(empty)_ | Mailgun webhook signing key or Resend `whsec_` secret |
| `MAILBOX_USERNAME` | _(empty)_ | Basic-auth username from the webhook URL (Postmark, SendGrid) |
| `MAILBOX_PASSWORD` | _(empty)_ | Basic-auth password from the webhook URL (Postmark, SendGrid) |
| `MAILBOX_TOPIC_ARN` | _(required for SES)_ | SNS topic ARN deliveries must come from (SES) |
| `MAILBOX_AUTO_CONFIRM_SUBSCRIPTION` | `false` | Confirm SNS subscriptions automatically (SES) |
| `MAILBOX_PATH` | `/mailbox/inbound` | Built-in endpoint path |
| `MAILBOX_ROUTE_ENABLED` | `true` | Register the built-in endpoint route |
| `MAILBOX_MAX_PAYLOAD_BYTES` | `10485760` | Largest raw payload accepted |
| `MAILBOX_MAX_ATTACHMENT_BYTES` | `10485760` | Largest single attachment accepted |

Size limits are clamped to sane ranges, with a hard payload ceiling of 25 MiB whatever the configuration says. To build the mailbox yourself instead of through the provider, construct a driver and a `Mailbox`, register routes, and call `mailbox.receive_request(&driver, &mut request)` from your own handler (multipart providers go through `mailbox.receive` with a `WebhookRequest::form`; see [Your Own Endpoint](#your-own-endpoint)).

## API Reference

### Mailbox

| Method | What it does |
|---|---|
| `Mailbox::new()` | An empty mailbox with the default in-memory deduplication store. |
| `with_dedup(store)` / `with_limits(limits)` / `limits()` | Swap the deduplication store or the size limits. |
| `to(pattern, handler)` / `from(pattern, handler)` / `subject_contains(needle, handler)` / `fallback(handler)` | Register a route. First match wins. |
| `receive(&driver, request)` | Verify, parse, deduplicate, and route a `WebhookRequest` you hold. |
| `receive_request(&driver, &mut request)` | The same, reading the exact raw body and headers from a framework request. |
| `dispatch(email)` | Route an already-parsed `InboundEmail`. |

### Drivers, message, and errors

| Type | What it is |
|---|---|
| `Mailgun::new(signing_key)` | Mailgun driver. `with_tolerance_seconds(..)` sets the freshness window. |
| `Postmark::new(username, password)` | Postmark driver, basic-auth credentials. |
| `SendGrid::new(username, password)` | SendGrid driver. `with_signed_webhooks(public_key)` adds ECDSA verification. |
| `Ses::new()` | SES driver. `with_topic_arn(..)`, `with_auto_confirm_subscription(..)`, and `with_cert_fetcher(..)` configure it. |
| `Resend::new(signing_secret)` | Resend driver, Svix signature. |
| `MailboxDriver` | The driver trait: verification and parsing per provider. |
| `InboundEmail` / `Attachment` / `MailAddress` | The message, its attachments, and an address. |
| `AuthenticationResults` / `AuthVerdict` | SPF, DKIM, and DMARC verdicts, with `all_passed()`. |
| `WebhookRequest::raw(headers, body)` / `form(headers, fields, files)` / `from_request(&mut request)` | A delivery you hold, in byte, form, or framework-request shape. |
| `Limits` / `DedupStore` / `InMemoryDedup` | Size caps and the seen-delivery store. |
| `MailboxConfig` / `MailboxError` / `Receipt` / `HandlerResult` | The `MAILBOX_*` section, the error type with `http_status()` and `public_message()`, and the routing result. |

## Limitations

- The built-in endpoint accepts JSON and form-encoded deliveries. Mailgun and SendGrid multipart deliveries go through your own handler into `Mailbox::receive`.
- Resend's webhook carries metadata, not bodies; fetch the full message from its receiving API.
- SES S3-action rules carry metadata only; use an SNS action for inline raw mail.
- The default deduplication store is in-memory and bounded; implement `DedupStore` for more than one process.
- The MIME parser is deliberately small: headers, multipart bodies to a bounded depth, base64 and quoted-printable, encoded-word subjects. Exotic messages may lose parts it cannot shape.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailbox/LICENSE).
