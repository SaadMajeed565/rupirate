# rupirate-mailcoach-mailer

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Sending mail](#sending-mail)
  - [Choosing the mailer](#choosing-the-mailer)
  - [Recipients and sender](#recipients-and-sender)
- [Saved templates and replacements](#saved-templates-and-replacements)
  - [Replacements](#replacements)
  - [Fake and store](#fake-and-store)
  - [Choosing the Mailcoach mailer](#choosing-the-mailcoach-mailer)
- [Attachments](#attachments)
  - [Inline images](#inline-images)
  - [The 25 MiB limit](#the-25-mib-limit)
- [The send-test command](#the-send-test-command)
- [Queuing](#queuing)
- [Failures and retries](#failures-and-retries)
  - [API failures](#api-failures)
  - [Messages that cannot be delivered](#messages-that-cannot-be-delivered)
  - [Timeouts](#timeouts)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)
- [Behaviors to verify](#behaviors-to-verify)

## Introduction

You use this crate to send your application's mail through Mailcoach's transactional mail API, on Mailcoach Cloud or self-hosted Mailcoach. It is a `mailcoach` mail transport for Laravel Rust, in the shape of Spatie's Mailcoach Mailer.

The moving parts are small: the transport (`src/transport.rs`), per-email options (`MailcoachOptions` in `src/transport.rs`), configuration (`src/config.rs`), the provider (`src/provider.rs`), and the test command (`src/commands.rs`). The transport posts rendered email to `POST /api/transactional-mails/send` with your API token as a Bearer token.

Your running example through this guide is an online store called Acme. You send an order confirmation to Jane (`jane@example.com`) for order #42, using a saved Mailcoach template called `order-shipped` and attaching her invoice as `invoice.pdf`. Every example below uses those names.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["mailcoach_mailer"] }
```

```bash
# Or with cargo:
cargo add rupirate --features mailcoach_mailer
```

Examples use the facade paths (`rupirate::mailcoach_mailer::`). If you installed the crate directly, use `rupirate_mailcoach_mailer::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-mailcoach-mailer = "0.2.1"
```

Or use a local checkout:

```toml
[dependencies]
rupirate-mailcoach-mailer = { path = "../rupirate-mailcoach-mailer" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::mailcoach_mailer::MailcoachMailerServiceProvider);
})
```

The provider registers a `mailcoach` mailer backed by `MailcoachTransport`. It reads `MAILCOACH_DOMAIN`, `MAILCOACH_API_TOKEN`, and `MAILCOACH_API_BASE_URL` from the environment. A missing domain or token fails the first send, not boot, because the transport is built lazily when the mailer is first used.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

Send your first mail with an ordinary mailable:

```rust
use laravel::mail::{self, Mailable, Message};

struct OrderShipped { order_id: u64 }

impl Mailable for OrderShipped {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject("Your order shipped")
            .text(format!("Hi, your order #{} shipped!", self.order_id)))
    }
}

mail::mailer("mailcoach")
    .to("jane@example.com")
    .send(OrderShipped { order_id: 42 })
    .await?;
```

The send returns a `SentMessage`. When Mailcoach answers with a send UUID, `sent.id()` returns it; when it answers with an empty body, `sent.id()` returns `None`. A successful send means Mailcoach accepted the mail. It does not prove inbox delivery, so check the Mailcoach email log and delivery events when a mail goes missing.

## Sending mail

The transport sends any mailable the framework can render. You use the ordinary mail API, and the transport reads the rendered email: sender, recipients, subject, HTML and text bodies, attachments, and `MailcoachOptions`.

```rust
use laravel::mail::{self, Mailable, Message};

mail::mailer("mailcoach")
    .to("jane@example.com")
    .cc("accounts@example.com")
    .send(OrderShipped { order_id: 42 })
    .await?;
```

Cc and Bcc stay in their own fields and are never copied into To. Reply-to addresses go into the `reply_to` field. Display names are preserved, and a name with a comma or quote is quoted, so `Doe, Jane` reaches Mailcoach as `"Doe, Jane" <jane@example.com>`.

### Choosing the mailer

You select the named mailer per send with `mail::mailer("mailcoach")`. To make it the default for every send, set `MAIL_MAILER=mailcoach` and then plain `mail::to(..).send(..)` uses it.

```rust
mail::to("jane@example.com")
    .send(OrderShipped { order_id: 42 })
    .await?;
```

The default mailer comes from the framework mail configuration (`MAIL_MAILER`), not from this crate. The provider only adds the `mailcoach` mailer; it never changes your default.

### Recipients and sender

You set recipients with `to`, `cc`, and `bcc` on the pending mail, and the sender with `Message::from`. When the message sets no sender, the framework sender applies (`MAIL_FROM_ADDRESS` and `MAIL_FROM_NAME`).

```rust
use laravel::mail::Message;

let message = Message::new()
    .from(("orders@example.com", "Acme Orders"))
    .subject("Your order shipped")
    .text("Hi Jane, your order #42 shipped!");
```

The framework validates addresses and renders views before the transport sees the email. A view that fails to render or an invalid address fails the send before any request is posted.

## Saved templates and replacements

`MailcoachOptions` (`src/transport.rs`) names a saved transactional mail in Mailcoach. You attach it to a message with `Message::with`, and Mailcoach renders that template instead of the message's own HTML and text.

```rust
use laravel::mail::{Mailable, Message};
use rupirate::mailcoach_mailer::MailcoachOptions;

impl Mailable for OrderShipped {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new().with(MailcoachOptions::new("order-shipped")))
    }
}
```

Create the saved mail first in the Mailcoach interface under Transactional, Emails, New transactional mail. Saved transactional mails are different from campaign layout templates and from the sent-mail log. When the message sets no subject, the payload omits it, and Mailcoach supplies the template's subject. When the message sets an explicit subject or body, that value is sent and overrides the template's.

> [!NOTE]
> `MailcoachOptions` is serialized with queued messages, so a template choice survives queueing. You attach one options value per message.

### Replacements

You fill a template's placeholders with `replacement`. Keys are literal placeholder names, such as `first_name` for `::first_name::` in the template, and values are any JSON value, including objects and arrays.

```rust
use rupirate::mailcoach_mailer::MailcoachOptions;

let options = MailcoachOptions::new("order-shipped")
    .replacement("first_name", "Jane")
    .replacement("order", serde_json::json!({"number": 42}));
```

The payload carries them as `replacements`. A repeated call with the same name overwrites the earlier value. You can also build the struct literally, with `replacements` as a map, when a builder does not fit.

| Field | Type | Meaning |
|---|---|---|
| `mail_name` | `Option<String>` | Name or UUID of the saved transactional mail |
| `replacements` | `HashMap<String, Value>` | Placeholder values for the saved template |
| `fake` | `Option<bool>` | Log the mail without sending it |
| `store` | `Option<bool>` | Store the mail in the transactional log |
| `mailer` | `Option<String>` | The Mailcoach mailer to send with |

### Fake and store

You ask Mailcoach to log a mail without sending it with `fake(true)`. A fake send still makes an HTTP request; it is not a local fake. Use the framework mail fake in tests when you want no request at all.

```rust
let options = MailcoachOptions::new("order-shipped").fake(true);
```

You skip the transactional log with `store(false)`. Mailcoach answers that send with an empty 204 instead of a 200 with a UUID, and the transport returns a `SentMessage` with no id. The server default is to store the mail, so you only set `store` when you want to change that.

### Choosing the Mailcoach mailer

You choose which Mailcoach-side mailer sends the mail with `mailer`. This is the mailer configured in Mailcoach, not the framework's named mailer, and Mailcoach uses its account default when you leave it out.

```rust
let options = MailcoachOptions::new("order-shipped").mailer("transactional");
```

## Attachments

`src/transport.rs` encodes attachments for the API payload. You attach files with the framework's native `Attachment` constructors, for bytes, local paths, storage disks, or URLs.

```rust
use laravel::mail::{Attachment, Message};

let message = Message::new()
    .subject("Your invoice")
    .text("Your invoice for order #42 is attached.")
    .attach(Attachment::from_bytes(invoice_pdf, "invoice.pdf")
        .content_type("application/pdf"))
    .attach(Attachment::from_path("resources/terms.pdf"))
    .attach(Attachment::from_storage("exports/orders.csv"))
    .attach(Attachment::from_url("https://cdn.example.com/brochure.pdf"));
```

Each attachment reaches the API as `{name, content, content_type}`, with `content` base64-encoded. Files keep their names and content types. The framework reads local and storage files when the mail is sent, so a queued mail carries only their location and the file must still exist when the worker sends it. URL attachments are downloaded by the transport when the mail is sent; the URL must use HTTPS and carry no credentials, and the download has a 30-second timeout.

### Inline images

You embed an image the HTML shows inline with `Message::embed`, using a content ID as the key and `cid:` plus that key in the HTML.

```rust
let message = Message::new()
    .html(r#"<img src="cid:logo" alt="Acme">"#)
    .embed("logo", Attachment::from_path("resources/images/logo.png"));
```

The attachment keeps its `content_id` in the payload, so Mailcoach renders the image inline instead of as a separate attachment.

### The 25 MiB limit

All of one mail's attachments together may hold 25 MiB, counting URL downloads. A send over the limit fails before anything is posted, with an error that names the total size.

```rust
// A 26 MiB attachment fails here, before any request is sent.
```

A single attachment over 25 MiB also fails, because the framework caps each read at the same limit. A large attachment also grows a queued job, since queued bytes travel encrypted and base64-encoded.

## The send-test command

`src/commands.rs` registers `mailcoach-mailer:send-test`. You check your configuration by sending a short HTML and text mail through the ordinary mail API.

```sh
laravel mailcoach-mailer:send-test --to=jane@example.com
laravel mailcoach-mailer:send-test --mailer=mailcoach --from=orders@example.com --to=jane@example.com
```

| Option | Default | Meaning |
|---|---|---|
| `--mailer` | The application's default mailer (`MAIL_MAILER`) | The named mailer to send with; it must be a `mailcoach` mailer |
| `--from` | The application's mail sender | The sender address |
| `--to` | Asked interactively, offering the sender address | The recipient address |

The command validates the named mailer before sending: a missing mailer and a mailer that uses another driver both fail with a clear error. It confirms acceptance only after the send succeeds, so a delivery failure returns a failing exit status instead of printing success.

## Queuing

You queue mail with the framework's queue API, exactly as with any other transport. The transport needs no package model or job type, but the application that queues must register this provider too, so the worker can build the transport.

```rust
mail::to("jane@example.com")
    .queue(OrderShipped { order_id: 42 })
    .await?;
```

You choose the queue connection and queue with `MAIL_QUEUE_CONNECTION` and `MAIL_QUEUE`, or per dispatch with `.on_connection("redis").on_queue("transactional")`. The framework records the custom mailable and its transport options in the queued job, and the mail fake records them the same way in tests.

## Failures and retries

The transport never retries a send. The Mailcoach API docs say not to retry after a timeout, because the send may already have been accepted, and a retry could deliver the mail twice. A timeout leaves the outcome unknown, so you decide whether to retry, and you check the Mailcoach log first.

### API failures

Mailcoach acceptance is HTTP 200 or 204. Any other status fails the send with the server's readable message attached as context and the framework HTTP error kept as the source.

```text
Mailcoach rejected the email: The given data was invalid.; to: The to field is required.
```

The message comes from the body's `message` field when present, with field validation errors appended, and falls back to the status reason when the body has no usable message. Some send failures return a plain-text body, so the transport checks the status before parsing anything. The queue treats a 4xx status other than 408, 409, or 429 as a permanent rejection, because the HTTP error stays in the error chain; other API failures and connection problems stay retryable under the queue's policy.

### Messages that cannot be delivered

Some failures happen before any request is posted, so nothing reaches Mailcoach. The send fails with a plain error that names the problem.

| Failure | Error |
|---|---|
| No API token, or a token with whitespace or control characters | Token is not configured, or token is invalid (`MAILCOACH_API_TOKEN`) |
| No domain and no base URL, or an unusable domain or base URL | Domain or base URL is invalid |
| Zero timeout | Timeout must be greater than zero (`MAILCOACH_TIMEOUT_SECONDS`) |
| Custom headers or tags on the message | Mailcoach does not support custom headers or tags |
| No recipients | The email has no recipients |
| No saved template and no HTML or text body | The email has neither a template nor a body |
| An attachment with no file name | The attachment has no file name |
| Attachments over 25 MiB combined | The attachments would take the email over 25 MiB |

Custom headers and tags deserve a note: Mailcoach's transactional endpoint has no fields for them, so the transport fails the send instead of dropping them silently. Remove the header or tag from the message when you see this error.

> [!WARNING]
> A 200 answer with a body that is not JSON also fails the send. Mailcoach promises JSON, so a different body means a proxy or a broken server answered, and the transport does not guess that the mail was accepted.

### Timeouts

Every send has a total timeout of 30 seconds by default (`MAILCOACH_TIMEOUT_SECONDS`). The transport also follows no redirects, so a redirect can never carry your Bearer token to another host. A timeout is a connection failure, not a rejection, and it stays retryable under the queue's policy even though retrying risks a duplicate.

## Configuration

`src/config.rs` defines `MailcoachMailerConfig`. The provider reads it from the environment when the mailer is first built.

| Env | Default | Meaning |
|---|---|---|
| `MAILCOACH_DOMAIN` | _(empty)_ | Mailcoach domain, e.g. `my-app.mailcoach.app`, without a scheme |
| `MAILCOACH_API_TOKEN` | _(empty)_ | Mailcoach API token (create one in Mailcoach settings) |
| `MAILCOACH_API_BASE_URL` | _(empty)_ | Full base URL of a self-hosted Mailcoach, e.g. `http://mailcoach-service:8080`; overrides the domain when set |
| `MAILCOACH_TIMEOUT_SECONDS` | `30` | Total timeout per send, in seconds; zero is rejected |

A domain with a scheme prefix, such as `https://my-app.mailcoach.app`, still works: the transport strips the scheme and any path before building the endpoint. A base URL must be an absolute http(s) URL with a host and no credentials, query, or fragment; a path prefix is kept. A misconfigured base URL is never echoed back in an error, so it cannot leak credentials into logs.

You can build the transport directly when you need a custom timeout:

```rust
use rupirate::mailcoach_mailer::MailcoachTransport;
use std::time::Duration;

let transport = MailcoachTransport::new("my-app.mailcoach.app", "token", "")
    .with_timeout(Duration::from_secs(10));
```

`MailcoachTransport::new` keeps the 30-second default. `Debug` output redacts the token.

## Limitations

- The transport never retries and sends no idempotency key. A timed-out send may already have been accepted, so retrying could double-send.
- Custom headers and tags are unsupported by the endpoint; the send fails instead of dropping them.
- The crate has only been exercised against the framework HTTP fake and a local mock server, never against a live Mailcoach installation or a real app.
- Configuration is checked when a mail is sent, not at boot, so a bad domain, token, or timeout fails the first send.
- Webhooks, template management, and reading the sent-mail log are not part of this crate. `rupirate-mailcoach-sdk` covers the Mailcoach API for those.
- `Rejection` and `Refused`, the framework's permanent-failure markers, are not publicly exported by `laravel-rust` 0.3, so a third-party transport cannot construct them. API failures still get permanent treatment through the HTTP error in the error chain; validation failures surface as plain errors instead.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailcoach-mailer/LICENSE).

## Behaviors to verify

- Whether Mailcoach prefers an explicit body over a saved template when both are sent. The API docs say the template supplies content when the fields are empty, and the official Rust mailer docs say an explicit subject or body overrides it; this was not proven against a live server.
- Whether a 200 answer always carries the send UUID at the top level. The API docs show it, and a 200 without one yields a `SentMessage` with no id.
- Whether a 200 answer with a non-JSON body ever occurs on a real installation. It is treated as an error here rather than assumed accepted.
- How the queue treats a 429 in practice, including backoff and the `Retry-After` value. The error keeps the HTTP error as its source, so the queue sees it as retryable, but no queued retry was exercised.
- Whether `store: false` always answers 204. The API docs say so, and only the 204 shape was tested, against the fake.
