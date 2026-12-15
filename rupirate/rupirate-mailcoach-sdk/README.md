# rupirate-mailcoach-sdk

Mailcoach API client for Laravel Rust.

You manage email lists, subscribers, campaigns, templates, automation mails, and transactional mail through the Mailcoach REST API, on Mailcoach Cloud or self-hosted Mailcoach v6+. It is inspired by Spatie `spatie/mailcoach-sdk-php` and Spatie's official Rust SDK, rebuilt natively in Rust. It is not affiliated with Spatie or Mailcoach.

## Features

- Email lists, subscribers, campaigns, templates, automation mails, and transactional mail, in the shape of the upstream SDKs.
- Typed errors: status, kind, message, field validation errors, and `Retry-After` stay attached to every failure.
- Pagination with `next_page` and `previous_page`; links outside the API origin or path are rejected before credentials are sent.
- List options: page, page size, sort, and `filter[name]` filters, URL-encoded once.
- `find_by_email`, `unsubscribe_email`, `resend_confirmation`, campaign statistics (opens, clicks, unsubscribes, bounces), and custom endpoints.
- 30-second total timeout, no redirects, no retries; the token never appears in `Debug` output or error messages.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["mailcoach_sdk"] }
```

```bash
# Or with cargo:
cargo add rupirate --features mailcoach_sdk
```

Examples use the facade paths (`rupirate::mailcoach_sdk::`). If you installed the crate directly, use `rupirate_mailcoach_sdk::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-mailcoach-sdk = "0.2.1"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-mailcoach-sdk = { path = "../rupirate-mailcoach-sdk" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::mailcoach_sdk::MailcoachSdkServiceProvider);
})
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::mailcoach_sdk::{CreateSubscriber, ListOptions, Mailcoach};

let mailcoach = app.resolve::<Mailcoach>().await;

let lists = mailcoach.email_lists(&ListOptions::default()).await?;
let subscriber = mailcoach
    .create_subscriber("list-uuid", CreateSubscriber::new("john@example.com"))
    .await?;
let campaign = mailcoach
    .create_campaign(serde_json::json!({
        "email_list_uuid": "list-uuid",
        "name": "November newsletter",
    }))
    .await?;
mailcoach.send_test_campaign(&campaign.uuid, &["john@example.com"]).await?;
mailcoach.send_campaign(&campaign.uuid).await?;
```

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `MAILCOACH_URL` | _(empty)_ | Mailcoach API base URL; `/api` is appended when missing |
| `MAILCOACH_API_TOKEN` | _(empty)_ | Mailcoach API token |
| `MAILCOACH_TIMEOUT_SECONDS` | `30` | Total timeout per request, in seconds; zero is rejected |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailcoach-sdk/DOCUMENTATION.md) for the full guide: every method, list options, error handling, and custom endpoints.

## Limitations

- The SDK never retries: a timed-out write has an unknown server-side outcome, so retrying could double-send.
- Action calls (`confirm`, `unsubscribe`, tag changes, sends) return `()`; the API may answer them with an empty body.
- Webhooks, segments, suppressions, and subscriber imports are not typed methods; use the custom `get`, `post`, `put`, `patch`, and `delete` endpoints for them.
- Responses are decoded strictly: a 2xx body that is not JSON of the expected type fails with a `Decode` error.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailcoach-sdk/LICENSE).
