# rupirate-mailcoach-sdk

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Email lists](#email-lists)
  - [List tags](#list-tags)
- [Subscribers](#subscribers)
  - [Find a subscriber by email](#find-a-subscriber-by-email)
  - [Tags on a subscriber](#tags-on-a-subscriber)
- [Campaigns](#campaigns)
  - [Send a test, then send](#send-a-test-then-send)
  - [Campaign statistics](#campaign-statistics)
- [Templates](#templates)
- [Automation mails](#automation-mails)
- [Automations](#automations)
- [Transactional mail](#transactional-mail)
  - [Send a transactional mail](#send-a-transactional-mail)
- [List options and pagination](#list-options-and-pagination)
  - [List options](#list-options)
  - [Pagination](#pagination)
- [Custom endpoints](#custom-endpoints)
- [Error handling](#error-handling)
  - [API errors](#api-errors)
  - [Config errors](#config-errors)
  - [Decode errors](#decode-errors)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)
- [Behaviors to verify](#behaviors-to-verify)

## Introduction

You use this crate to talk to the Mailcoach API from a Laravel Rust app. It covers email lists, subscribers, campaigns, templates, automation mails, and transactional mail, on Mailcoach Cloud or self-hosted Mailcoach v6+.

The moving parts are small: a `Mailcoach` client (`src/client.rs`), resources such as `EmailList`, `Subscriber`, and `Campaign` (`src/resources.rs`), list options (`src/options.rs`), typed request bodies (`src/requests.rs`), and typed errors (`src/error.rs`). Configuration lives in `src/config.rs` and the provider in `src/provider.rs`.

Your running example through this guide is a newsletter. You have a list called Newsletter, one subscriber called John (`john@example.com`), and a campaign called November newsletter. Every example below uses those names.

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

Or use a local checkout:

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

Then inject `Mailcoach` wherever you need it. The provider builds the client from `MAILCOACH_URL`, `MAILCOACH_API_TOKEN`, and `MAILCOACH_TIMEOUT_SECONDS`. A bad token, URL, or timeout fails when the client is first resolved.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

Build a client directly when you are outside an app, for example in a test or a script:

```rust
use rupirate::mailcoach_sdk::Mailcoach;

let mailcoach = Mailcoach::new("api-token", "https://my-app.mailcoach.app/api");
```

The base URL may omit the `/api` suffix; the client appends it when missing. You can pass a bare host (`https://my-app.mailcoach.app`) and the client still calls the right endpoints.

List your email lists:

```rust
use rupirate::mailcoach_sdk::ListOptions;

let lists = mailcoach.email_lists(&ListOptions::default()).await?;
for list in &lists.data {
    println!("{} {}", list.uuid, list.name);
}
```

List endpoints return `Paginated<T>` with `data`, `links`, and `meta`. Single-resource endpoints return the resource itself, with unknown API fields kept in its `extra` map.

## Email lists

The methods in this section live in `src/client.rs`; the resource lives in `src/resources.rs`.

```rust
let lists = mailcoach.email_lists(&ListOptions::default()).await?;
let list = mailcoach.email_list("list-uuid").await?;
let created = mailcoach
    .create_email_list(serde_json::json!({ "name": "Newsletter" }))
    .await?;
let updated = mailcoach
    .update_email_list("list-uuid", serde_json::json!({ "name": "Newsletter v2" }))
    .await?;
mailcoach.delete_email_list("list-uuid").await?;
```

Create and update accept a JSON value or any serializable value, so you can pass your own struct instead of `json!`. The response gives you the created or updated list under `data`. Deleting a list returns `()`.

An `EmailList` carries its UUID, name, active subscriber count, default sender and reply-to addresses, confirmation settings, mailer overrides, report settings, and timestamps. Fields the client does not know stay in `extra`.

You unsubscribe an address without knowing its subscriber UUID:

```rust
mailcoach.unsubscribe_email("list-uuid", "john@example.com").await?;
```

The call posts to `email-lists/{uuid}/unsubscribe` with the address. It returns `()`.

### List tags

Tags belong to a list. You create them on the list, then attach them to subscribers.

```rust
let tag = mailcoach
    .add_tag_to_email_list("list-uuid", serde_json::json!({ "name": "vip" }))
    .await?;
let tags = mailcoach
    .email_list_tags("list-uuid", &ListOptions::default())
    .await?;
let fetched = mailcoach.email_list_tag("list-uuid", "tag-uuid").await?;
mailcoach
    .update_tag_on_email_list("list-uuid", "tag-uuid", serde_json::json!({ "name": "vip2" }))
    .await?;
mailcoach.delete_tag_from_email_list("list-uuid", "tag-uuid").await?;
```

A `Tag` carries its UUID, name, list UUID, and timestamps.

## Subscribers

The methods in this section live in `src/client.rs`; the resource lives in `src/resources.rs`.

```rust
use rupirate::mailcoach_sdk::CreateSubscriber;

let subscribers = mailcoach
    .subscribers("list-uuid", &ListOptions::default())
    .await?;
let subscriber = mailcoach.subscriber("subscriber-uuid").await?;
let created = mailcoach
    .create_subscriber("list-uuid", CreateSubscriber::new("john@example.com"))
    .await?;
let updated = mailcoach
    .update_subscriber("subscriber-uuid", serde_json::json!({ "first_name": "John" }))
    .await?;
mailcoach.delete_subscriber("subscriber-uuid").await?;
```

`CreateSubscriber` is the typed shape for subscribing. It takes the email address and offers names, tags, custom attributes, `skip_confirmation`, and `strict` as builder methods. Unset options are omitted from the request. `skip_confirmation` skips the confirmation mail, so only use it when you already have the subscriber's consent.

A `Subscriber` carries its UUID, list UUID, email, names, status, tags, custom attributes (`extra_attributes`), subscription timestamps, and `extra` for unknown fields. Use `is_subscribed()` to check that the subscriber confirmed and did not unsubscribe, and `is_unconfirmed()` to check that confirmation is still pending.

Confirm, unsubscribe, and resubscribe work by UUID:

```rust
mailcoach.confirm_subscriber("subscriber-uuid").await?;
mailcoach.unsubscribe_subscriber("subscriber-uuid").await?;
mailcoach.resubscribe_subscriber("subscriber-uuid").await?;
mailcoach.resend_confirmation("subscriber-uuid").await?;
```

These calls return `()`. The API may answer them with an empty body, and the client accepts that. Deleting a subscriber removes the record, so the address can subscribe again later; prefer unsubscribe when you want to keep the subscription history.

### Find a subscriber by email

```rust
let found = mailcoach.find_by_email("list-uuid", "john@example.com").await?;
```

You get `Some(subscriber)` when the address is on the list and `None` when it is not. Only an empty successful result returns `None`; authentication, validation, and connection failures are still errors. The email is URL-encoded once, so a `+` in the address stays `%2B`.

### Tags on a subscriber

```rust
mailcoach.add_tags("subscriber-uuid", &["newsletter", "vip"]).await?;
mailcoach.remove_tags("subscriber-uuid", &["vip"]).await?;
```

Adding tags keeps the tags the subscriber already has. Removing tags touches only the tags you pass. Both calls return `()` and accept an empty success body.

> [!WARNING]
> Do not resubscribe a subscriber on a guess. Resubscription is a consent decision, and the caller decides when it is appropriate.

## Campaigns

The methods in this section live in `src/client.rs`; the resource lives in `src/resources.rs`.

```rust
use rupirate::mailcoach_sdk::CreateCampaign;

let campaigns = mailcoach.campaigns(&ListOptions::default()).await?;
let campaign = mailcoach.campaign("campaign-uuid").await?;
let draft = mailcoach
    .create_campaign(CreateCampaign {
        subject: Some("News from us".into()),
        template_uuid: Some("template-uuid".into()),
        ..CreateCampaign::new("November newsletter", "list-uuid")
    })
    .await?;
mailcoach
    .update_campaign("campaign-uuid", serde_json::json!({ "name": "November newsletter v2" }))
    .await?;
mailcoach.delete_campaign("campaign-uuid").await?;
```

`CreateCampaign` takes the campaign name and list UUID, with optional subject, sender, template UUID, raw HTML, and template fields. Use `html` when you supply HTML directly, and `fields` when you render a template. Creating a campaign only creates a draft; nothing is sent until you send it.

A `Campaign` carries its UUID, name, subject, status, list UUID, sender, HTML and webview HTML, template UUID, segment, open/click/unsubscribe/bounce counts and rates, and sent, scheduled, and statistics timestamps.

### Send a test, then send

```rust
mailcoach
    .send_test_campaign("campaign-uuid", &["john@example.com"])
    .await?;
mailcoach.send_campaign("campaign-uuid").await?;
```

Send a test first and check the result before you send to the real audience. Several test addresses are sent as one comma-separated `email` value, as the API expects. Sending a campaign is a single call with a large real-world effect, so gate it behind an explicit human approval in your app.

### Campaign statistics

```rust
let opens = mailcoach.campaign_opens("campaign-uuid", &ListOptions::default()).await?;
let clicks = mailcoach.campaign_clicks("campaign-uuid", &ListOptions::default()).await?;
let unsubscribes = mailcoach
    .campaign_unsubscribes("campaign-uuid", &ListOptions::default())
    .await?;
let bounces = mailcoach.campaign_bounces("campaign-uuid", &ListOptions::default()).await?;
```

Opens come back grouped per subscriber (`CampaignOpen`), clicks grouped per URL (`CampaignClick`), unsubscribes as `CampaignUnsubscribe`, and bounces as `CampaignBounce`. Each call takes list options, so you can page and filter the results.

## Templates

The methods in this section live in `src/client.rs`; the resource lives in `src/resources.rs`.

```rust
let templates = mailcoach.templates(&ListOptions::default()).await?;
let template = mailcoach.template("template-uuid").await?;
let created = mailcoach
    .create_template(serde_json::json!({ "name": "Receipt", "html": "<p>hi</p>" }))
    .await?;
mailcoach
    .update_template("template-uuid", serde_json::json!({ "name": "Receipt v2" }))
    .await?;
mailcoach.delete_template("template-uuid").await?;
```

A `Template` carries its UUID, name, HTML, structured HTML, and timestamps. You reference a template from a campaign with its UUID and fill its fields through `CreateCampaign`.

## Automation mails

The methods in this section live in `src/client.rs`; the resource lives in `src/resources.rs`.

```rust
let mails = mailcoach.automation_mails(&ListOptions::default()).await?;
let mail = mailcoach.automation_mail("automation-mail-uuid").await?;
let created = mailcoach
    .create_automation_mail(serde_json::json!({ "name": "Welcome" }))
    .await?;
mailcoach
    .update_automation_mail("automation-mail-uuid", serde_json::json!({ "subject": "Welcome!" }))
    .await?;
mailcoach.delete_automation_mail("automation-mail-uuid").await?;
```

An `AutomationMail` carries its UUID, name, template UUID, sender, subject, HTML variants, template fields, mailable class, UTM and subscriber-tag flags, and sent, open, and click statistics.

## Automations

The method in this section lives in `src/client.rs`.

```rust
mailcoach
    .trigger_automation("automation-uuid", &["subscriber-uuid-1", "subscriber-uuid-2"])
    .await?;
```

The automation must have a webhook trigger configured in Mailcoach. The call posts the subscriber UUIDs and returns `()`. Triggering is the most coupled call in the SDK: it only works when the automation on the Mailcoach side expects it.

## Transactional mail

The methods in this section live in `src/client.rs`; the resources live in `src/resources.rs`.

```rust
let mails = mailcoach.transactional_mails(&ListOptions::default()).await?;
let mail = mailcoach.transactional_mail("mail-uuid").await?;
let templates = mailcoach.transactional_mail_templates(&ListOptions::default()).await?;
let template = mailcoach.transactional_mail_template("template-uuid").await?;
```

`TransactionalMail` is a sent mail (a log item) with its subject, sender, recipients, body, and HTML. `TransactionalMailTemplate` is a named template with fixed recipients, a subject, HTML, and a `store_mail` flag.

### Send a transactional mail

```rust
mailcoach
    .send_transaction_mail(serde_json::json!({
        "mail_name": "receipt",
        "from": "sender@example.com",
        "to": "john@example.com",
        "replacements": { "name": "John" },
        "attachments": [{
            "name": "receipt.txt",
            "content": "aGVsbG8=",
            "content_type": "text/plain",
            "content_id": null
        }],
        "store": false
    }))
    .await?;
```

`mail_name`, `from`, and `to` are required. Optional fields are `subject`, `cc`, `bcc`, `reply_to`, `replacements`, `attachments`, `fake`, and `store`. Attachment content is base64. A `false` option is sent unchanged, not omitted. The response body is ignored, so the call returns `()`.

## List options and pagination

The options type lives in `src/options.rs`; pagination lives in `src/client.rs` and `src/resources.rs`.

### List options

```rust
use rupirate::mailcoach_sdk::ListOptions;

let options = ListOptions::default()
    .page(2)
    .per_page(25)
    .sort("-sent")
    .filter("status", "sent");
let campaigns = mailcoach.campaigns(&options).await?;
```

Every list method takes `&ListOptions`. Unset values use the server defaults. Filters use the `filter[name]` convention and are URL-encoded once. Which filters and sorts an endpoint accepts depends on the endpoint and Mailcoach version.

| Method | Meaning |
|---|---|
| `page(n)` | Request page `n` (1-based). |
| `per_page(n)` | Request `n` items per page. |
| `sort(field)` | Sort by a field; prefix with `-` for descending. |
| `filter(name, value)` | Add a `filter[name]=value` filter. |

### Pagination

```rust
let mut page = mailcoach.campaigns(&ListOptions::default()).await?;
loop {
    for campaign in &page.data {
        println!("{}", campaign.name);
    }
    let Some(next) = mailcoach.next_page(&page).await? else {
        break;
    };
    page = next;
}
```

`next_page` follows `links.next` and returns `None` when there is no next page. `previous_page` follows `links.prev` the same way. `Paginated` also exposes `next_url()`, `prev_url()`, `current_page()`, and `total()`.

> [!WARNING]
> A pagination link comes from the server, so the client checks it before sending credentials. A link outside the configured API origin or API path fails with `InvalidApiUrl`. If your self-hosted install returns links on a different origin, fix its public URL configuration.

## Custom endpoints

The methods in this section live in `src/client.rs`.

```rust
let value = mailcoach.get("templates?filter[name]=receipt").await?;
let created = mailcoach
    .post("templates", Some(serde_json::json!({ "name": "Receipt" })))
    .await?;
mailcoach.put("templates/template-uuid", Some(serde_json::json!({ "name": "Receipt v2" }))).await?;
mailcoach.patch("subscribers/subscriber-uuid", Some(serde_json::json!({ "first_name": "John" }))).await?;
mailcoach.delete("templates/template-uuid", None).await?;
```

`get`, `post`, `put`, `patch`, and `delete` cover endpoints without a typed method, such as webhooks, segments, suppressions, and subscriber imports. `request(method, uri, payload)` accepts the method directly and is what the five helpers call.

URIs are relative to the API base, or absolute URLs inside the API origin and path. Absolute URLs outside the API fail with `InvalidApiUrl` before any credentials are sent. These methods return the JSON body, or the body as a string when it is not JSON (empty bodies become `""`). They share the same authentication, timeout, error classification, and no-retry policy as the typed methods.

## Error handling

The error types live in `src/error.rs`. Every fallible client method returns `Result<T, Error>`. `Error` converts into `laravel::Error` with `?`, so handlers keep working unchanged.

```rust
use rupirate::mailcoach_sdk::{ApiErrorKind, Error};

match mailcoach.campaign("campaign-uuid").await {
    Ok(campaign) => println!("{}", campaign.name),
    Err(Error::Api(error)) if error.kind == ApiErrorKind::NotFound => {
        println!("Campaign no longer exists");
    }
    Err(error) => return Err(error),
}
```

| Variant | Meaning |
|---|---|
| `Error::Config` | Bad token, endpoint, or timeout. |
| `Error::Transport` | No response arrived (DNS, TLS, connection refused, timeout). |
| `Error::Api` | The API answered with a non-2xx status. |
| `Error::Decode` | A 2xx body was not JSON of the expected type. |
| `Error::InvalidIdentifier` | An identifier would escape its URL segment; nothing was sent. |
| `Error::InvalidApiUrl` | A link or URI points outside the API origin or path; nothing was sent. |
| `Error::UnsupportedMethod` | `request` got an unknown HTTP method. |

### API errors

An `ApiError` keeps its status, kind, message, field validation errors, `Retry-After` value, and original body:

```rust
Err(Error::Api(error)) => {
    println!("{} {}", error.status, error.message);
    println!("{:?}", error.errors);
    println!("{:?}", error.retry_after);
}
```

The kind classifies the status: 400 is `ActionFailed`, 401 is `Unauthorized`, 403 is `Forbidden`, 404 is `NotFound`, 422 is `InvalidData`, 429 is `RateLimited`, 5xx is `Server`, and anything else is `Unknown`. A 422 response fills `errors` with field names and their messages. A 429 response fills `retry_after` with the `Retry-After` header, as seconds or as an HTTP date; call `retry_after.seconds()` for the wait in seconds.

`Display` shows only the status and the short message. `Debug` also shows the body, which can hold personal data, so do not log it verbatim.

### Config errors

A `ConfigError` tells you what is wrong without a request ever leaving the process: `MissingToken`, `InvalidToken` (whitespace or control characters), `MissingEndpoint`, `InvalidEndpoint` (not an absolute http(s) URL, no host, embedded credentials, or a query string or fragment), and `InvalidTimeout` (zero). `Mailcoach::try_new` and `Mailcoach::with_timeout` fail eagerly with these; `Mailcoach::new` fails on the first request instead.

### Decode errors

A `DecodeError` carries the request URL (without its query string), the status, the expected type, and the first line of the decode failure. A 2xx body that is not JSON of the expected type fails this way rather than silently returning an empty record.

## Configuration

The section lives in `src/config.rs`.

| Env | Default | Meaning |
|---|---|---|
| `MAILCOACH_URL` | _(empty)_ | Mailcoach API base URL, e.g. `https://my-app.mailcoach.app/api`. The `/api` suffix is appended when missing. |
| `MAILCOACH_API_TOKEN` | _(empty)_ | Mailcoach API token. Create one in the Mailcoach settings under API Tokens. |
| `MAILCOACH_TIMEOUT_SECONDS` | `30` | Total timeout for every API request, in seconds. Zero is rejected. |

You can also build a client with a custom timeout in code:

```rust
use std::time::Duration;

let mailcoach = Mailcoach::with_timeout("api-token", "https://my-app.mailcoach.app/api", Duration::from_secs(5))?;
```

Requests have a 30-second total timeout by default, follow no redirects, and never retry. The client sends `Authorization: Bearer <token>` and `Accept: application/json` on every request. Cloning a client is cheap.

## Limitations

- The SDK never retries. A timed-out write has an unknown server-side outcome, so retrying could double-send.
- Action calls (`confirm`, `unsubscribe`, `resubscribe`, tag changes, sends) return `()`. The API may answer them with an empty body, and the client does not parse one.
- Resources are plain data, not active records. To save changed fields, pass them to the matching client update method.
- Webhooks, segments, suppressions, and subscriber imports have no typed methods. Use the custom endpoints for them.
- The crate has never run against a real Mailcoach install. Its proofs are the framework HTTP fake and a local mock server.
- Mailcoach API field names follow the upstream SDKs. A field the API adds later still arrives in the resource's `extra` map.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailcoach-sdk/LICENSE).

## Behaviors to verify

- Whether the real API wraps created resources in `{"data": ...}` or returns them bare. The client accepts both shapes, and the local mock returns them bare.
- Whether confirm, unsubscribe, resubscribe, and tag changes return an empty body or the updated subscriber. The client ignores the body either way.
- Whether `send_test_campaign` with several addresses joined by commas is accepted by every Mailcoach version. The upstream PHP SDK sends them that way.
- Whether the `filter[name]` names an endpoint accepts vary by Mailcoach version. The server decides; unknown filters fail on the server side.
- Whether the real API uses `default_reply_to_mail` for the list reply-to address. The client maps that name, following the upstream PHP SDK's resource.
