# rupirate-mailcoach-sdk

[![crates.io](https://img.shields.io/crates/v/rupirate-mailcoach-sdk.svg)](https://crates.io/crates/rupirate-mailcoach-sdk)
[![downloads](https://img.shields.io/crates/d/rupirate-mailcoach-sdk.svg)](https://crates.io/crates/rupirate-mailcoach-sdk)
[![license](https://img.shields.io/crates/l/rupirate-mailcoach-sdk.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailcoach-sdk/LICENSE)
[![docs.rs](https://docs.rs/rupirate-mailcoach-sdk/badge.svg)](https://docs.rs/rupirate-mailcoach-sdk)

You manage email lists, subscribers, campaigns, templates, automation mails, and transactional mail through the Mailcoach REST API, on Mailcoach Cloud or self-hosted Mailcoach v6+. With the `mailer` feature, the same crate also sends your application's mail through Mailcoach's transactional mail API as a `mailcoach` mail transport, one package, one configuration, one provider for one Mailcoach account.

## Features

- Email lists, subscribers, campaigns, templates, automation mails, and transactional mail, grouped behind concept accessors (`lists_api()`, `subscribers_api()`, `campaigns_api()`, `templates_api()`, `automation_mails_api()`, `automations_api()`, `transactional_api()`), one name for every operation.
- Typed errors: status, kind, message, field validation errors, and `Retry-After` stay attached to every failure.
- Pagination with `next_page` and `previous_page`; links outside the API origin or path are rejected before credentials are sent.
- List options: page, page size, sort, and `filter[name]` filters, URL-encoded once.
- `find_by_email`, `unsubscribe_email`, `resend_confirmation`, campaign statistics (opens, clicks, unsubscribes, bounces), and custom endpoints.
- With the mailer feature: a `mailcoach` mail transport for `POST /api/transactional-mails/send`, with saved-template options (`mail_name`, `replacements`, `fake`, `store`, `mailer`), attachments base64-encoded with a combined 25 MiB limit, inline images keeping their content ID, and the `mailcoach-mailer:send-test` command.
- 30-second total timeout, no redirects, no retries; the token never appears in `Debug` output or error messages.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["mailcoach_sdk"] }
```

```bash
# Or with cargo:
cargo add rupirate --features mailcoach_sdk
```

For the `mailcoach` mail transport as well as the API client, enable `features = ["mailcoach_sdk_mailer"]` on the facade.

Or install the crate directly:

```toml
[dependencies]
rupirate-mailcoach-sdk = "0.5.0"
```

With the mail transport, the direct install is `rupirate-mailcoach-sdk = { version = "0.5.0", features = ["mailer"] }`. A plain install is the API client only and compiles no mail-transport code.

Examples use the facade paths (`rupirate::mailcoach_sdk::...`). If you installed the crate directly, use `rupirate_mailcoach_sdk::...` instead.

Register the provider in your application:

```rust
use laravel::Application;
use rupirate::mailcoach_sdk::MailcoachServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(MailcoachServiceProvider);
});
```

The provider registers the `Mailcoach` client built from the `MAILCOACH_*` settings below. With the mailer feature it also registers the `mailcoach` mailer and the `mailcoach-mailer:send-test` command. It ships no migrations.

## Quick Start

```rust
use rupirate::mailcoach_sdk::{CreateSubscriber, ListOptions, Mailcoach};

let mailcoach = Mailcoach::new("api-token", "https://my-app.mailcoach.app/api");

let lists = mailcoach.lists_api().all(&ListOptions::default()).await?;
let subscriber = mailcoach
    .subscribers_api()
    .create("list-uuid", CreateSubscriber::new("john@example.com"))
    .await?;
let campaign = mailcoach
    .campaigns_api()
    .create(serde_json::json!({
        "email_list_uuid": "list-uuid",
        "name": "November newsletter",
    }))
    .await?;
mailcoach.campaigns_api().send_test(&campaign.uuid, &["john@example.com"]).await?;
mailcoach.campaigns_api().send(&campaign.uuid).await?;
```

With the `mailer` feature, send application mail through Mailcoach with the ordinary mail API:

```rust
use laravel::mail::{self, Mailable, Message};
use rupirate::mailcoach_sdk::MailcoachOptions;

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

One section (`MailcoachConfig`) serves the API client and the mail transport.

| Env | Default | Meaning |
|---|---|---|
| `MAILCOACH_URL` | _(empty)_ | Mailcoach API base URL; `/api` is appended when missing |
| `MAILCOACH_API_TOKEN` | _(empty)_ | Mailcoach API token |
| `MAILCOACH_TIMEOUT_SECONDS` | `30` | Total timeout per request/send, in seconds; zero is rejected |
| `MAILCOACH_DOMAIN` | _(empty)_ | Deprecated legacy form: bare domain, e.g. `my-app.mailcoach.app` |
| `MAILCOACH_API_BASE_URL` | _(empty)_ | Deprecated legacy form: full base URL of a self-hosted Mailcoach |

Endpoint precedence is `MAILCOACH_API_BASE_URL` over `MAILCOACH_URL` over `MAILCOACH_DOMAIN`, so existing SDK and mailer deployments keep working unchanged. The two legacy forms are deprecated and will be removed in a future release; prefer `MAILCOACH_URL`.

## Migrating from 0.3.0

- The flat resource methods on `Mailcoach` are removed; use the concept accessors (`mailcoach.email_lists(..)` → `mailcoach.lists_api().all(..)`, `mailcoach.send_campaign(..)` → `mailcoach.campaigns_api().send(..)`, `mailcoach.send_transaction_mail(..)` → `mailcoach.transactional_api().send(..)`). Construction, custom-endpoint verbs (`get`/`post`/`put`/`patch`/`delete`/`request`), and pagination stay on `Mailcoach`.
- `MailcoachSdkConfig` → `MailcoachConfig` and `MailcoachSdkServiceProvider` → `MailcoachServiceProvider` (the old names remain as deprecated aliases for this release).
- From `rupirate-mailcoach-mailer`: depend on this crate with `features = ["mailer"]`, register `MailcoachServiceProvider` instead of `MailcoachMailerServiceProvider`, and import `MailcoachOptions` / `MailcoachTransport` from `rupirate::mailcoach_sdk` (or `rupirate_mailcoach_sdk` on a direct install). Environment variables are unchanged. The deprecated nine-argument `build_payload` is gone; use `build_payload_from` with `PayloadParts`.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailcoach-sdk/DOCUMENTATION.md) for the full guide: every method, list options, error handling, custom endpoints, the mail transport, and migration.

## Limitations

- The client and transport never retry: a timed-out write/send has an unknown server-side outcome, so retrying could double-send.
- Action calls (`confirm`, `unsubscribe`, tag changes, sends) return `()`; the API may answer them with an empty body.
- Webhooks, segments, suppressions, and subscriber imports are not typed methods; use the custom `get`, `post`, `put`, `patch`, and `delete` endpoints for them.
- Responses are decoded strictly: a 2xx body that is not JSON of the expected type fails with a `Decode` error.
- The mail transport rejects custom headers and tags instead of dropping them silently; Mailcoach's transactional endpoint has no fields for them.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailcoach-sdk/LICENSE).
