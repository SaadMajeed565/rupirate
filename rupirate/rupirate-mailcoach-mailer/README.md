# rupirate-mailcoach-mailer

Transactional mail through Mailcoach, for Laravel Rust.

You send your application's mail through Mailcoach's transactional mail API, on Mailcoach Cloud or self-hosted Mailcoach. It is inspired by Spatie `spatie/laravel-mailcoach-mailer` and Spatie's official Rust mailer, rebuilt natively in Rust. It is not affiliated with Spatie or Mailcoach.

## Features

- A `mailcoach` mail transport for `POST /api/transactional-mails/send`, with saved-template options (`mail_name`, `replacements`, `fake`, `store`, `mailer`).
- Attachments from bytes, files, storage, and URLs, base64-encoded with a combined 25 MiB limit; inline images keep their content ID.
- Readable API failures: the server's message and field errors stay attached, and the framework HTTP error stays the source.
- 30-second total timeout, no redirects, no retries; the token never appears in `Debug` output or error messages.
- `mailcoach-mailer:send-test` command with `--mailer`, `--from`, and `--to` options.
- Display names are preserved and quoted when they hold commas or quotes.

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

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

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

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use laravel::mail::{self, Mailable, Message};
use rupirate::mailcoach_mailer::MailcoachOptions;

struct OrderShipped { order_id: u64 }

impl Mailable for OrderShipped {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new().with(
            MailcoachOptions::new("order-shipped")
                .replacement("first_name", "Jane")
                .replacement("order", serde_json::json!({"number": self.order_id})),
        ))
    }
}

mail::mailer("mailcoach")
    .to("jane@example.com")
    .send(OrderShipped { order_id: 42 })
    .await?;
```

**Note:** make `mailcoach` the default mailer with `MAIL_MAILER=mailcoach`, and then plain `mail::to(..).send(..)` uses it.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `MAILCOACH_DOMAIN` | _(empty)_ | Mailcoach domain, e.g. `my-app.mailcoach.app` |
| `MAILCOACH_API_TOKEN` | _(empty)_ | Mailcoach API token |
| `MAILCOACH_API_BASE_URL` | _(empty)_ | Full base URL of a self-hosted Mailcoach; overrides the domain |
| `MAILCOACH_TIMEOUT_SECONDS` | `30` | Total timeout per send, in seconds; zero is rejected |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailcoach-mailer/DOCUMENTATION.md) for the full guide: saved templates, replacements, attachments, queuing, failures, and the test command.

## Limitations

- The transport never retries and sends no idempotency key: a timed-out send may already have been accepted, so retrying could double-send.
- Custom headers and tags are not supported by Mailcoach's transactional endpoint; the send fails instead of dropping them silently.
- The crate has only been exercised against the framework HTTP fake and a local mock server, never against a live Mailcoach installation.
- Configuration is checked when a mail is sent, not at boot, so a bad domain or token fails the first send.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailcoach-mailer/LICENSE).
