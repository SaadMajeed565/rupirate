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
- [Sending application mail (the `mailer` feature)](#sending-application-mail-the-mailer-feature)
  - [Saved templates and replacements](#saved-templates-and-replacements)
  - [Attachments](#attachments)
  - [The send-test command](#the-send-test-command)
  - [Queuing](#queuing)
  - [Failures and retries](#failures-and-retries)
- [Concept accessors](#concept-accessors)
- [List options and pagination](#list-options-and-pagination)
  - [List options](#list-options)
  - [Pagination](#pagination)
- [Custom endpoints](#custom-endpoints)
- [Error handling](#error-handling)
  - [API errors](#api-errors)
  - [Config errors](#config-errors)
  - [Decode errors](#decode-errors)
- [Configuration](#configuration)
- [Migrating from 0.3.0](#migrating-from-030)
- [API Reference](#api-reference)
  - [Mailcoach](#mailcoach)
  - [Concept accessors](#concept-accessors)
  - [Supporting types](#supporting-types)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-mailcoach-sdk` talks to the Mailcoach API from your Laravel Rust app. It covers email lists, subscribers, campaigns, templates, automation mails, and transactional mail, on Mailcoach Cloud or self-hosted Mailcoach v6+. With the `mailer` feature it also sends your application's mail through Mailcoach's transactional mail API as a `mailcoach` mail transport, so one Mailcoach account has one package, one configuration, and one provider. Resource operations live behind concept accessors only: `mailcoach.lists_api()`, `mailcoach.campaigns_api()`, and so on, one name for every operation.

The moving parts are small: a `Mailcoach` client (`src/client.rs`) whose resource operations live behind concept accessors (`src/concepts.rs`), resources such as `EmailList`, `Subscriber`, and `Campaign` (`src/resources.rs`), list options (`src/options.rs`), typed request bodies (`src/requests.rs`), and typed errors (`src/error.rs`). Configuration lives in `src/config.rs`, the provider in `src/provider.rs`, and the mail transport in `src/mailer/` (the `mailer` feature).

Your running example through this guide is a newsletter. You have a list called Newsletter, one subscriber called John (`john@example.com`), and a campaign called November newsletter. The mail-transport examples use an online store called Acme sending an order confirmation to Jane (`jane@example.com`) for order #42.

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

Examples use the facade paths (`rupirate::mailcoach_sdk::...`). If you installed the crate directly, use `rupirate::mailcoach_sdk::...` instead.

```toml
# Or install the crate directly. The `mailer` feature adds the
# `mailcoach` mail transport; omit it for the API client only.
[dependencies]
rupirate-mailcoach-sdk = { version = "0.5.0", features = ["mailer"] }
```


Register the provider in your application:

```rust
use laravel::Application;
use rupirate::mailcoach_sdk::MailcoachServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(MailcoachServiceProvider);
});
```

Then inject `Mailcoach` wherever you need it. The provider builds the client from `MAILCOACH_API_TOKEN`, `MAILCOACH_TIMEOUT_SECONDS`, and the endpoint (`MAILCOACH_API_BASE_URL` over `MAILCOACH_URL` over the legacy bare `MAILCOACH_DOMAIN`; see [Configuration](#configuration)). A bad token, endpoint, or timeout fails when the client is first resolved. With the `mailer` feature, the same provider also registers the `mailcoach` mailer and the `mailcoach-mailer:send-test` command, reading the same configuration section.

## Getting Started

Build a client directly when you are outside an app, for example in a test or a script:

```rust
use rupirate::mailcoach_sdk::Mailcoach;

let mailcoach = Mailcoach::new("api-token", "https://my-app.mailcoach.app/api");
```

The base URL may omit the `/api` suffix; the client appends it when missing. You can pass a bare host (`https://my-app.mailcoach.app`) and the client still calls the right endpoints.

List your email lists:

```rust
use rupirate::mailcoach_sdk::ListOptions;

let lists = mailcoach.lists_api().all(&ListOptions::default()).await?;
for list in &lists.data {
    println!("{} {}", list.uuid, list.name);
}
```

List endpoints return `Paginated<T>` with `data`, `links`, and `meta`. Single-resource endpoints return the resource itself, with unknown API fields kept in its `extra` map.

## Email lists

The methods in this section live in `src/concepts.rs`; the resource lives in `src/resources.rs`.

```rust
let lists = mailcoach.lists_api().all(&ListOptions::default()).await?;
let list = mailcoach.lists_api().get("list-uuid").await?;
let created = mailcoach
    .lists_api().create(serde_json::json!({ "name": "Newsletter" }))
    .await?;
let updated = mailcoach
    .lists_api().update("list-uuid", serde_json::json!({ "name": "Newsletter v2" }))
    .await?;
mailcoach.lists_api().delete("list-uuid").await?;
```

Create and update accept a JSON value or any serializable value, so you can pass your own struct instead of `json!`. The response gives you the created or updated list under `data`. Deleting a list returns `()`.

An `EmailList` carries its UUID, name, active subscriber count, default sender and reply-to addresses, confirmation settings, mailer overrides, report settings, and timestamps. Fields the client does not know stay in `extra`.

You unsubscribe an address without knowing its subscriber UUID:

```rust
mailcoach.lists_api().unsubscribe_email("list-uuid", "john@example.com").await?;
```

The call posts to `email-lists/{uuid}/unsubscribe` with the address. It returns `()`.

### List tags

Tags belong to a list. You create them on the list, then attach them to subscribers.

```rust
let tag = mailcoach
    .lists_api().add_tag("list-uuid", serde_json::json!({ "name": "vip" }))
    .await?;
let tags = mailcoach
    .lists_api().tags("list-uuid", &ListOptions::default())
    .await?;
let fetched = mailcoach.lists_api().tag("list-uuid", "tag-uuid").await?;
mailcoach
    .lists_api().update_tag("list-uuid", "tag-uuid", serde_json::json!({ "name": "vip2" }))
    .await?;
mailcoach.lists_api().delete_tag("list-uuid", "tag-uuid").await?;
```

A `Tag` carries its UUID, name, list UUID, and timestamps.

## Subscribers

The methods in this section live in `src/concepts.rs`; the resource lives in `src/resources.rs`.

```rust
use rupirate::mailcoach_sdk::CreateSubscriber;

let subscribers = mailcoach
    .subscribers_api().all("list-uuid", &ListOptions::default())
    .await?;
let subscriber = mailcoach.subscribers_api().get("subscriber-uuid").await?;
let created = mailcoach
    .subscribers_api().create("list-uuid", CreateSubscriber::new("john@example.com"))
    .await?;
let updated = mailcoach
    .subscribers_api().update("subscriber-uuid", serde_json::json!({ "first_name": "John" }))
    .await?;
mailcoach.subscribers_api().delete("subscriber-uuid").await?;
```

`CreateSubscriber` is the typed shape for subscribing. It takes the email address and offers names, tags, custom attributes, `skip_confirmation`, and `strict` as builder methods. Unset options are omitted from the request. `skip_confirmation` skips the confirmation mail, so only use it when you already have the subscriber's consent.

A `Subscriber` carries its UUID, list UUID, email, names, status, tags, custom attributes (`extra_attributes`), subscription timestamps, and `extra` for unknown fields. Use `is_subscribed()` to check that the subscriber confirmed and did not unsubscribe, and `is_unconfirmed()` to check that confirmation is still pending.

Confirm, unsubscribe, and resubscribe work by UUID:

```rust
mailcoach.subscribers_api().confirm("subscriber-uuid").await?;
mailcoach.subscribers_api().unsubscribe("subscriber-uuid").await?;
mailcoach.subscribers_api().resubscribe("subscriber-uuid").await?;
mailcoach.subscribers_api().resend_confirmation("subscriber-uuid").await?;
```

These calls return `()`. The API may answer them with an empty body, and the client accepts that. Deleting a subscriber removes the record, so the address can subscribe again later; prefer unsubscribe when you want to keep the subscription history.

### Find a subscriber by email

```rust
let found = mailcoach.subscribers_api().find_by_email("list-uuid", "john@example.com").await?;
```

You get `Some(subscriber)` when the address is on the list and `None` when it is not. Only an empty successful result returns `None`; authentication, validation, and connection failures are still errors. The email is URL-encoded once, so a `+` in the address stays `%2B`.

### Tags on a subscriber

```rust
mailcoach.subscribers_api().add_tags("subscriber-uuid", &["newsletter", "vip"]).await?;
mailcoach.subscribers_api().remove_tags("subscriber-uuid", &["vip"]).await?;
```

Adding tags keeps the tags the subscriber already has. Removing tags touches only the tags you pass. Both calls return `()` and accept an empty success body.

**Warning:** Do not resubscribe a subscriber on a guess. Resubscription is a consent decision, and the caller decides when it is appropriate.

## Campaigns

The methods in this section live in `src/concepts.rs`; the resource lives in `src/resources.rs`.

```rust
use rupirate::mailcoach_sdk::CreateCampaign;

let campaigns = mailcoach.campaigns_api().all(&ListOptions::default()).await?;
let campaign = mailcoach.campaigns_api().get("campaign-uuid").await?;
let draft = mailcoach
    .campaigns_api().create(CreateCampaign {
        subject: Some("News from us".into()),
        template_uuid: Some("template-uuid".into()),
        ..CreateCampaign::new("November newsletter", "list-uuid")
    })
    .await?;
mailcoach
    .campaigns_api().update("campaign-uuid", serde_json::json!({ "name": "November newsletter v2" }))
    .await?;
mailcoach.campaigns_api().delete("campaign-uuid").await?;
```

`CreateCampaign` takes the campaign name and list UUID, with optional subject, sender, template UUID, raw HTML, and template fields. Use `html` when you supply HTML directly, and `fields` when you render a template. Creating a campaign only creates a draft; nothing is sent until you send it.

A `Campaign` carries its UUID, name, subject, status, list UUID, sender, HTML and webview HTML, template UUID, segment, open/click/unsubscribe/bounce counts and rates, and sent, scheduled, and statistics timestamps.

### Send a test, then send

```rust
mailcoach
    .campaigns_api().send_test("campaign-uuid", &["john@example.com"])
    .await?;
mailcoach.campaigns_api().send("campaign-uuid").await?;
```

Send a test first and check the result before you send to the real audience. Several test addresses are sent as one comma-separated `email` value, as the API expects. Sending a campaign is a single call with a large real-world effect, so gate it behind an explicit human approval in your app.

### Campaign statistics

```rust
let opens = mailcoach.campaigns_api().opens("campaign-uuid", &ListOptions::default()).await?;
let clicks = mailcoach.campaigns_api().clicks("campaign-uuid", &ListOptions::default()).await?;
let unsubscribes = mailcoach
    .campaigns_api().unsubscribes("campaign-uuid", &ListOptions::default())
    .await?;
let bounces = mailcoach.campaigns_api().bounces("campaign-uuid", &ListOptions::default()).await?;
```

Opens come back grouped per subscriber (`CampaignOpen`), clicks grouped per URL (`CampaignClick`), unsubscribes as `CampaignUnsubscribe`, and bounces as `CampaignBounce`. Each call takes list options, so you can page and filter the results.

## Templates

The methods in this section live in `src/concepts.rs`; the resource lives in `src/resources.rs`.

```rust
let templates = mailcoach.templates_api().all(&ListOptions::default()).await?;
let template = mailcoach.templates_api().get("template-uuid").await?;
let created = mailcoach
    .templates_api().create(serde_json::json!({ "name": "Receipt", "html": "<p>hi</p>" }))
    .await?;
mailcoach
    .templates_api().update("template-uuid", serde_json::json!({ "name": "Receipt v2" }))
    .await?;
mailcoach.templates_api().delete("template-uuid").await?;
```

A `Template` carries its UUID, name, HTML, structured HTML, and timestamps. You reference a template from a campaign with its UUID and fill its fields through `CreateCampaign`.

## Automation mails

The methods in this section live in `src/concepts.rs`; the resource lives in `src/resources.rs`.

```rust
let mails = mailcoach.automation_mails_api().all(&ListOptions::default()).await?;
let mail = mailcoach.automation_mails_api().get("automation-mail-uuid").await?;
let created = mailcoach
    .automation_mails_api().create(serde_json::json!({ "name": "Welcome" }))
    .await?;
mailcoach
    .automation_mails_api().update("automation-mail-uuid", serde_json::json!({ "subject": "Welcome!" }))
    .await?;
mailcoach.automation_mails_api().delete("automation-mail-uuid").await?;
```

An `AutomationMail` carries its UUID, name, template UUID, sender, subject, HTML variants, template fields, mailable class, UTM and subscriber-tag flags, and sent, open, and click statistics.

## Automations

The method in this section lives in `src/concepts.rs`.

```rust
mailcoach
    .automations_api().trigger("automation-uuid", &["subscriber-uuid-1", "subscriber-uuid-2"])
    .await?;
```

The automation must have a webhook trigger configured in Mailcoach. The call posts the subscriber UUIDs and returns `()`. Triggering is the most coupled call in the SDK: it only works when the automation on the Mailcoach side expects it.

## Transactional mail

The methods in this section live in `src/concepts.rs`; the resources live in `src/resources.rs`.

```rust
let mails = mailcoach.transactional_api().all(&ListOptions::default()).await?;
let mail = mailcoach.transactional_api().get("mail-uuid").await?;
let templates = mailcoach.transactional_api().templates(&ListOptions::default()).await?;
let template = mailcoach.transactional_api().template("template-uuid").await?;
```

`TransactionalMail` is a sent mail (a log item) with its subject, sender, recipients, body, and HTML. `TransactionalMailTemplate` is a named template with fixed recipients, a subject, HTML, and a `store_mail` flag.

### Send a transactional mail

```rust
mailcoach
    .transactional_api().send(serde_json::json!({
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

## Sending application mail (the `mailer` feature)

With `features = ["mailer"]`, the provider registers a `mailcoach` mailer backed by `MailcoachTransport` (`src/mailer/transport.rs`), reading the same `MailcoachConfig` section as the API client. You send with the ordinary mail API; the transport posts the rendered email to `POST /api/transactional-mails/send` through the same internal client core as `transactional_api().send(..)`. A plain install without the feature compiles none of this.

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

The send returns a `SentMessage`. When Mailcoach answers with a send UUID, `sent.id()` returns it; when it answers with an empty body (for example `store: false`, answered 204), `sent.id()` returns `None`. A successful send means Mailcoach accepted the mail; it does not prove inbox delivery.

You select the named mailer per send with `mail::mailer("mailcoach")`. To make it the default for every send, set `MAIL_MAILER=mailcoach` and then plain `mail::to(..).send(..)` uses it. The provider only adds the `mailcoach` mailer; it never changes your default.

Cc and Bcc stay in their own fields and are never copied into To. Reply-to addresses go into the `reply_to` field. Display names are preserved, and a name with a comma or quote is quoted, so `Doe, Jane` reaches Mailcoach as `"Doe, Jane" <jane@example.com>`. One email may name at most 1000 addresses (`MAX_ADDRESSES`).

### Saved templates and replacements

`MailcoachOptions` (`src/mailer/options.rs`) names a saved transactional mail in Mailcoach. You attach it to a message with `Message::with`, and Mailcoach renders that template instead of the message's own HTML and text.

```rust
use laravel::mail::{Mailable, Message};
use rupirate::mailcoach_sdk::MailcoachOptions;

impl Mailable for OrderShipped {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new().with(
            MailcoachOptions::new("order-shipped")
                .replacement("first_name", "Jane")
                .replacement("order", serde_json::json!({"number": self.order_id})),
        ))
    }
}
```

Create the saved mail first in the Mailcoach interface under Transactional, Emails, New transactional mail. When the message sets no subject, the payload omits it and Mailcoach supplies the template's subject. When the message sets an explicit subject or body, that value is sent and overrides the template's. `MailcoachOptions` is serialized with queued messages, so a template choice survives queueing.

Replacement keys are literal placeholder names, such as `first_name` for `::first_name::` in the template, and values are any JSON value, including objects and arrays. A repeated call with the same name overwrites the earlier value. Options are validated before anything is posted: template and mailer names must be non-empty, and replacements are capped at 256 entries (`MAX_REPLACEMENTS`) and 1 MiB serialized (`MAX_REPLACEMENTS_BYTES`).

| Field | Type | Meaning |
|---|---|---|
| `mail_name` | `Option<String>` | Name or UUID of the saved transactional mail |
| `replacements` | `HashMap<String, Value>` | Placeholder values for the saved template |
| `fake` | `Option<bool>` | Log the mail without sending it |
| `store` | `Option<bool>` | Store the mail in the transactional log |
| `mailer` | `Option<String>` | The Mailcoach mailer to send with |

You ask Mailcoach to log a mail without sending it with `fake(true)`. A fake send still makes an HTTP request; it is not a local fake. You skip the transactional log with `store(false)`; Mailcoach answers that send with an empty 204 instead of a 200 with a UUID. You choose which Mailcoach-side mailer sends the mail with `mailer(...)`; that is the mailer configured in Mailcoach, not the framework's named mailer.

### Attachments

You attach files with the framework's native `Attachment` constructors, for bytes, local paths, storage disks, or URLs.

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

Each attachment reaches the API as `{name, content, content_type}`, with `content` base64-encoded. The framework reads local and storage files when the mail is sent, so a queued mail carries only their location and the file must still exist when the worker sends it. URL attachments are downloaded when the mail is sent; the URL must use HTTPS and carry no credentials, and the download has a 30-second timeout.

An inline image keeps its content ID, so the HTML `cid:` reference resolves:

```rust
let message = Message::new()
    .html(r#"<img src="cid:logo" alt="Acme">"#)
    .embed("logo", Attachment::from_path("resources/images/logo.png"));
```

All of one mail's attachments together may hold 25 MiB (`MAX_ATTACHMENTS_BYTES`), counting URL downloads. A send over the limit fails before anything is posted, with an error that names the total size. An attachment with no file name also fails before posting.

### The send-test command

`src/mailer/commands.rs` registers `mailcoach-mailer:send-test`. You check your configuration by sending a short HTML and text mail through the ordinary mail API.

```sh
laravel mailcoach-mailer:send-test --to=jane@example.com
laravel mailcoach-mailer:send-test --mailer=mailcoach --from=orders@example.com --to=jane@example.com
```

| Option | Default | Meaning |
|---|---|---|
| `--mailer` | The application's default mailer (`MAIL_MAILER`) | The named mailer to send with; it must be a `mailcoach` mailer |
| `--from` | The application's mail sender | The sender address |
| `--to` | Asked interactively, offering the sender address | The recipient address |

### Queuing

You queue mail with the framework's queue API, exactly as with any other transport. The application that queues must register this provider too, so the worker can build the transport. `MailcoachOptions` is recorded in the queued job, so template choices and replacements survive queueing.

### Failures and retries

The transport never retries a send and sends no idempotency key. The Mailcoach API docs say not to retry after a timeout, because the send may already have been accepted, and a retry could deliver the mail twice. A timeout leaves the outcome unknown, so you decide whether to retry, and you check the Mailcoach log first.

Mailcoach acceptance is HTTP 200 or 204. Any other status fails the send with the server's readable message attached as context and the framework HTTP error kept as the source, so the queue treats a 4xx status other than 408, 409, or 429 as a permanent rejection; other API failures and connection problems stay retryable under the queue's policy.

```text
Mailcoach rejected the email: The given data was invalid.; to: The to field is required.
```

Some failures happen before any request is posted, so nothing reaches Mailcoach:

| Failure | Error |
|---|---|
| No API token, or a token with whitespace or control characters | Token is not configured, or token is invalid (`MAILCOACH_API_TOKEN`) |
| No endpoint in any form, or an unusable domain or base URL | Domain or base URL is not configured / invalid |
| Zero timeout | Timeout must be greater than zero (`MAILCOACH_TIMEOUT_SECONDS`) |
| Custom headers or tags on the message | Mailcoach does not support custom headers or tags |
| No recipients, or more than 1000 addresses | The email has no recipients / names too many addresses |
| No saved template and no HTML or text body | The email has neither a template nor a body |
| An attachment with no file name | The attachment has no file name |
| Attachments over 25 MiB combined | The attachments would take the email over 25 MiB |

Custom headers and tags deserve a note: Mailcoach's transactional endpoint has no fields for them, so the transport fails the send instead of dropping them silently. Remove the header or tag from the message when you see this error.

A 200 answer with a body that is not JSON also fails the send. Mailcoach promises JSON, so a different body means a proxy or a broken server answered, and the transport does not guess that the mail was accepted. Response bodies over 1 MiB are not parsed for a UUID, and implausible UUIDs are ignored, so `sent.id()` is `None` for those accepted sends.

You can build the transport directly when you need a custom timeout. Construction takes a bare domain, a token, and a base URL, and configuration is validated when a mail is sent, not at construction:

```rust
use rupirate::mailcoach_sdk::MailcoachTransport;
use std::time::Duration;

let transport = MailcoachTransport::new("my-app.mailcoach.app", "token", "")
    .with_timeout(Duration::from_secs(10));
```

`build_payload_from` with `PayloadParts` builds the send payload by hand from an email's parts, grouped so the four address lists cannot be swapped by accident.


## Concept accessors

Resource operations live behind concept accessors, the one method vocabulary since 0.4.0. A call site reads `mailcoach.campaigns_api().send(uuid)`, and each resource's whole surface is one small borrowed type:

```rust
let lists = mailcoach.lists_api().all(&ListOptions::default()).await?;
let subscriber = mailcoach.subscribers_api().find_by_email(list_uuid, "john@example.com").await?;
mailcoach.campaigns_api().send(campaign_uuid).await?;
mailcoach.transactional_api().send(fields).await?;
```

`lists_api`, `subscribers_api`, `campaigns_api`, `templates_api`, `automation_mails_api`, `automations_api`, and `transactional_api` each return a type holding only that resource's methods. Construction (`new`, `try_new`, `with_timeout`, `endpoint`, `timeout`), the custom-endpoint verbs, and pagination (`next_page`, `previous_page`) stay on `Mailcoach` itself. The pre-0.4.0 flat methods (`mailcoach.email_lists(..)`, `mailcoach.send_campaign(..)`, ...) are removed; see [Migrating from 0.3.0](#migrating-from-030).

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
let campaigns = mailcoach.campaigns_api().all(&options).await?;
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
let mut page = mailcoach.campaigns_api().all(&ListOptions::default()).await?;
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

**Warning:** A pagination link comes from the server, so the client checks it before sending credentials. A link outside the configured API origin or API path fails with `InvalidApiUrl`. If your self-hosted install returns links on a different origin, fix its public URL configuration.

## Custom endpoints

The custom-endpoint verbs live on `Mailcoach` itself, in `src/client.rs`.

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

match mailcoach.campaigns_api().get("campaign-uuid").await {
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

The section lives in `src/config.rs` (`MailcoachConfig`). One section serves the API client and, with the `mailer` feature, the mail transport.

| Env | Default | Meaning |
|---|---|---|
| `MAILCOACH_URL` | _(empty)_ | Mailcoach API base URL, e.g. `https://my-app.mailcoach.app/api`. The `/api` suffix is appended when missing. |
| `MAILCOACH_API_TOKEN` | _(empty)_ | Mailcoach API token. Create one in the Mailcoach settings under API Tokens. |
| `MAILCOACH_TIMEOUT_SECONDS` | `30` | Total timeout for every API request and mail send, in seconds. Zero is rejected. |
| `MAILCOACH_DOMAIN` | _(empty)_ | Deprecated legacy form: bare Mailcoach domain, e.g. `my-app.mailcoach.app`, without a scheme. |
| `MAILCOACH_API_BASE_URL` | _(empty)_ | Deprecated legacy form: full base URL of a self-hosted Mailcoach, e.g. `http://mailcoach-service:8080`. A path prefix is kept. |

Endpoint precedence is `MAILCOACH_API_BASE_URL` over `MAILCOACH_URL` over `MAILCOACH_DOMAIN`, so an existing deployment keeps working unchanged. A domain with a scheme prefix, such as `https://my-app.mailcoach.app`, still works: the scheme and any path are stripped and the host is served over HTTPS, punycoded when needed, with its port kept. A base URL must be an absolute http(s) URL with a host and no credentials, query, or fragment; `/api` is appended only when missing, so a base URL already ending in `/api` is no longer doubled. A misconfigured endpoint value is never echoed back in an error, so it cannot leak credentials into logs. The legacy `MAILCOACH_DOMAIN` and `MAILCOACH_API_BASE_URL` forms are deprecated and will be removed in a future release, leaving `MAILCOACH_URL` as the one endpoint setting.

You can also build a client with a custom timeout in code:

```rust
use std::time::Duration;

let mailcoach = Mailcoach::with_timeout("api-token", "https://my-app.mailcoach.app/api", Duration::from_secs(5))?;
```

Requests and sends have a 30-second total timeout by default (`DEFAULT_TIMEOUT`; timeouts clamp to `MAX_TIMEOUT`, 600 seconds), follow no redirects, and never retry. The client sends `Authorization: Bearer <token>` and `Accept: application/json` on every request. Cloning a client is cheap.

**Warning:** A self-hosted base URL may be plain http on a private network. The API token and the email itself then travel unencrypted. Use https unless the hop never leaves a network you control.

## Migrating from 0.3.0

0.4.0 merges `rupirate-mailcoach-mailer` into this crate and settles on one method vocabulary. The breaks:

**Flat methods are removed.** Every resource operation now lives behind its concept accessor. The mapping is mechanical:

| 0.3.0 flat call | 0.4.0 call |
|---|---|
| `email_lists` / `email_list` / `create_email_list` / `update_email_list` / `delete_email_list` | `lists_api().all` / `get` / `create` / `update` / `delete` |
| `unsubscribe_email` | `lists_api().unsubscribe_email` |
| `email_list_tags` / `email_list_tag` / `add_tag_to_email_list` / `update_tag_on_email_list` / `delete_tag_from_email_list` | `lists_api().tags` / `tag` / `add_tag` / `update_tag` / `delete_tag` |
| `subscribers` / `subscriber` / `create_subscriber` / `update_subscriber` / `delete_subscriber` | `subscribers_api().all` / `get` / `create` / `update` / `delete` |
| `find_by_email` / `confirm_subscriber` / `unsubscribe_subscriber` / `resubscribe_subscriber` / `resend_confirmation` | `subscribers_api().find_by_email` / `confirm` / `unsubscribe` / `resubscribe` / `resend_confirmation` |
| `add_tags` / `remove_tags` | `subscribers_api().add_tags` / `remove_tags` |
| `campaigns` / `campaign` / `create_campaign` / `update_campaign` / `delete_campaign` | `campaigns_api().all` / `get` / `create` / `update` / `delete` |
| `send_test_campaign` / `send_campaign` | `campaigns_api().send_test` / `send` |
| `campaign_opens` / `campaign_clicks` / `campaign_unsubscribes` / `campaign_bounces` | `campaigns_api().opens` / `clicks` / `unsubscribes` / `bounces` |
| `templates` / `template` / `create_template` / `update_template` / `delete_template` | `templates_api().all` / `get` / `create` / `update` / `delete` |
| `automation_mails` / `automation_mail` / `create_automation_mail` / `update_automation_mail` / `delete_automation_mail` | `automation_mails_api().all` / `get` / `create` / `update` / `delete` |
| `trigger_automation` | `automations_api().trigger` |
| `transactional_mails` / `transactional_mail` / `transactional_mail_templates` / `transactional_mail_template` / `send_transaction_mail` | `transactional_api().all` / `get` / `templates` / `template` / `send` |

Construction, `endpoint`, `timeout`, the custom-endpoint verbs, and pagination stay on `Mailcoach` unchanged.

**Config and provider are renamed.** `MailcoachSdkConfig` is now `MailcoachConfig` and `MailcoachSdkServiceProvider` is now `MailcoachServiceProvider`. The old names remain as deprecated aliases and will be removed in a future release. Environment variables are unchanged, and the legacy mailer forms (`MAILCOACH_DOMAIN`, `MAILCOACH_API_BASE_URL`) are now read by the same section.

**From `rupirate-mailcoach-mailer`:** replace the dependency with this crate plus `features = ["mailer"]`, register `MailcoachServiceProvider` instead of `MailcoachMailerServiceProvider`, and import `MailcoachOptions`, `MailcoachTransport`, `PayloadParts`, `build_payload_from`, and `format_address` from `rupirate_mailcoach_sdk` (or `rupirate::mailcoach_sdk::mailer`). `MailcoachMailerConfig` is gone; the unified `MailcoachConfig` reads the same environment variables, so no deployment change is needed. The `mailcoach` mailer name, the `mailcoach-mailer:send-test` command name, `MailcoachTransport::new(domain, token, api_base_url)`, and all send semantics are unchanged. Two deliberate differences: the deprecated nine-argument `build_payload` is not carried over (use `build_payload_from` with `PayloadParts`), and an `api_base_url` already ending in `/api` is no longer doubled to `/api/api`.

## API Reference

### Mailcoach

| Method | What it does |
|---|---|
| `Mailcoach::new(token, base_url)` | Build a client. Configuration errors surface on the first request. |
| `Mailcoach::try_new(token, base_url)` / `with_timeout(token, base_url, timeout)` | Build a client, failing eagerly on bad configuration. |
| `endpoint()` / `timeout()` | Read the resolved endpoint and timeout back. |
| `lists_api()` / `subscribers_api()` / `campaigns_api()` / `templates_api()` / `automation_mails_api()` / `automations_api()` / `transactional_api()` | The concept accessors. Every resource operation lives behind one of these. |
| `get(uri)` / `post(uri, payload)` / `put(uri, payload)` / `patch(uri, payload)` / `delete(uri, payload)` / `request(method, uri, payload)` | Custom endpoints without a typed method. |
| `next_page(&page)` / `previous_page(&page)` | Follow pagination links, checked against the API origin and path. |

### Concept accessors

| Accessor | Methods |
|---|---|
| `Lists` | `all`, `get`, `create`, `update`, `delete`, `unsubscribe_email`, `tags`, `tag`, `add_tag`, `update_tag`, `delete_tag` |
| `Subscribers` | `all`, `get`, `find_by_email`, `create`, `update`, `confirm`, `unsubscribe`, `resubscribe`, `resend_confirmation`, `delete`, `add_tags`, `remove_tags` |
| `Campaigns` | `all`, `get`, `create`, `update`, `delete`, `send_test`, `send`, `opens`, `clicks`, `unsubscribes`, `bounces` |
| `Templates` | `all`, `get`, `create`, `update`, `delete` |
| `AutomationMails` | `all`, `get`, `create`, `update`, `delete` |
| `Automations` | `trigger` |
| `Transactional` | `all`, `get`, `templates`, `template`, `send` |

### Supporting types

| Type | What it is |
|---|---|
| `ListOptions` | Page, page size, sort, and `filter[name]` filters for list calls. |
| `CreateSubscriber` / `CreateCampaign` | Typed request bodies with builder methods and `validate()`. |
| `EmailList` / `Subscriber` / `Campaign` / `Template` / `AutomationMail` / `TransactionalMail` / `TransactionalMailTemplate` / `Tag` | The resources. Unknown API fields stay in each resource's `extra` map. |
| `Paginated<T>` / `Single<T>` / `Links` / `Meta` | List and single-resource response shapes. |
| `Error` / `ApiError` / `ApiErrorKind` / `ConfigError` / `DecodeError` / `RetryAfter` | The typed errors. |
| `MailcoachConfig` | The `MAILCOACH_*` section serving the client and the transport. |
| `MailcoachOptions` / `MailcoachTransport` | The mailer feature: saved-template options and the `mailcoach` transport. |
| `build_payload_from(parts)` / `PayloadParts` / `format_address(..)` | Build a transactional send payload by hand. |

## Limitations

- The client and the mail transport never retry, and sends carry no idempotency key. A timed-out write or send has an unknown server-side outcome, so retrying could double-send.
- Action calls (`confirm`, `unsubscribe`, `resubscribe`, tag changes, sends) return `()`. The API may answer them with an empty body, and the client does not parse one.
- Resources are plain data, not active records. To save changed fields, pass them to the matching concept accessor's update method.
- Webhooks, segments, suppressions, and subscriber imports have no typed methods. Use the custom endpoints for them.
- The crate has never run against a real Mailcoach install. Its proofs are the framework HTTP fake and a local mock server.
- The mail transport rejects custom headers and tags instead of dropping them silently; Mailcoach's transactional endpoint has no fields for them.
- `Rejection` and `Refused`, the framework's permanent-failure markers, are not publicly exported by `laravel-rust` 0.5, so a third-party transport cannot construct them. API failures still get permanent treatment through the HTTP error in the error chain; validation failures surface as plain errors instead.

- Whether the real API wraps created resources in `{"data": ...}` or returns them bare. The client accepts both shapes, and the local mock returns them bare.
- Whether confirm, unsubscribe, resubscribe, and tag changes return an empty body or the updated subscriber. The client ignores the body either way.
- Whether `campaigns_api().send_test` with several addresses joined by commas is accepted by every Mailcoach version. Several addresses are sent joined by commas.
- Whether the `filter[name]` names an endpoint accepts vary by Mailcoach version. The server decides; unknown filters fail on the server side.
- Whether the real API uses `default_reply_to_mail` for the list reply-to address. The client maps that name.
- Whether Mailcoach prefers an explicit body over a saved template when both are sent. The API docs say the template supplies content when the fields are empty, and an explicit subject or body is sent and overrides it; this was not proven against a live server.
- Whether a 200 send answer always carries the send UUID at the top level. The API docs show it, and a 200 without one yields a `SentMessage` with no id.
- Whether a 200 send answer with a non-JSON body ever occurs on a real installation. It is treated as an error here rather than assumed accepted.
- How the queue treats a 429 send failure in practice, including backoff and the `Retry-After` value. The error keeps the HTTP error as its source, so the queue sees it as retryable, but no queued retry was exercised.
- Whether `store: false` always answers 204. The API docs say so, and only the 204 shape was tested, against the fake.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mailcoach-sdk/LICENSE).

