# rupirate-newsletter

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Subscribing](#subscribing)
  - [Double Opt-In](#double-opt-in)
  - [Names, Merge Fields, and Tags](#names-merge-fields-and-tags)
  - [Updating an Existing Subscriber](#updating-an-existing-subscriber)
- [Unsubscribing and Deleting](#unsubscribing-and-deleting)
- [Reading Subscribers](#reading-subscribers)
- [Lists](#lists)
- [Providers](#providers)
  - [Mailchimp](#mailchimp)
  - [MailerLite](#mailerlite)
  - [Brevo](#brevo)
  - [Mailcoach](#mailcoach)
- [Errors](#errors)
- [Testing](#testing)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

The framework's mail sends to addresses you name. It knows nothing about mailing lists, consent, or unsubscribes. This package is that layer: you subscribe people to a list at a provider, and the provider owns confirmation emails, campaign sending, and suppression.

Four providers ship as feature-gated drivers of one package, behind one subscription API. You pick the provider in configuration; your code does not change when you switch.

The pieces are:

- `Newsletter` is the configured service your handlers receive.
- `Lists` and `Subscribers` are its concept classes, reached with `newsletter.lists()` and `newsletter.subscribers()`.
- `SubscribeOptions` describes how one subscribe should happen.
- `Mailchimp`, `MailerLite`, `Brevo`, and `Mailcoach` are the provider drivers, for building the service yourself.
- `NewsletterFake` is the recording transport for tests.

This guide follows one running example: a weekly newsletter with a signup form, where readers confirm by email before they count as subscribers.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["newsletter"] }
```

```bash
# Or with cargo:
cargo add rupirate --features newsletter
```

Examples use the facade paths (`rupirate::newsletter::`). If you installed the crate directly, use `rupirate_newsletter::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-newsletter = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-newsletter = { path = "../rupirate-newsletter" }
```

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::newsletter::NewsletterServiceProvider);
})
```

By default all four provider drivers are compiled in. Turn the ones you do not use off with crate features (`mailchimp`, `mailerlite`, `brevo`, `mailcoach`) when you install the crate directly.

## Getting Started

Set the provider, its API key, and your default list in `.env`. This example uses Mailchimp, where the list id is the audience id:

```text
NEWSLETTER_PROVIDER=mailchimp
NEWSLETTER_API_KEY=<redacted>
NEWSLETTER_LIST=a1b2c3d4e5
```

A half-configured newsletter (a provider with no key, an unknown provider name) fails the boot with a clear message. With no provider set, the application boots and no `Newsletter` service is registered, so code that requires it fails closed.

Your handlers receive the service from the container:

```rust
use laravel::container::Inject;
use rupirate::newsletter::Newsletter;

pub async fn signup(newsletter: Inject<Newsletter>) -> laravel::Result<()> {
    newsletter.subscribe_pending("reader@example.com").await?;
    Ok(())
}
```

The subscriber is now pending. Mailchimp sends its confirmation email, and the reader counts as subscribed only after they click.

## Subscribing

`src/newsletter.rs` holds the service and concept classes. The short form subscribes to the default list:

```rust
let subscriber = newsletter.subscribe("reader@example.com").await?;
```

Pass options when the subscribe needs more than an address:

```rust
use rupirate::newsletter::SubscribeOptions;

let subscriber = newsletter
    .subscribers()
    .subscribe(
        "reader@example.com",
        &SubscribeOptions::new().first_name("Ada").last_name("Lovelace"),
    )
    .await?;
```

Name a list explicitly with `subscribe_to` when you run more than one list. A list id is a `ListId`, validated before it reaches a request path:

```rust
use rupirate::newsletter::ListId;

let announcements = ListId::new("f6e5d4c3b2")?;
newsletter
    .subscribers()
    .subscribe_to(&announcements, "reader@example.com", &SubscribeOptions::new())
    .await?;
```

Email addresses are validated and normalized (trimmed, lowercased) before anything reaches the provider. A malformed address returns `NewsletterError::InvalidEmail` and sends nothing.

### Double Opt-In

Double opt-in means the subscriber confirms by email before they count as subscribed. It is the right default for a public signup form, because anyone can type someone else's address into a form.

```rust
let subscriber = newsletter.subscribe_pending("reader@example.com").await?;
assert!(!subscriber.status.is_subscribed());
```

`subscribe_pending` is the short form. With options, set `double_opt_in(true)`:

```rust
let options = SubscribeOptions::new().double_opt_in(true).first_name("Ada");
let subscriber = newsletter.subscribers().subscribe("reader@example.com", &options).await?;
```

The returned status is `SubscriberStatus::Pending`. Never mail a pending subscriber as if they subscribed; check `status.is_subscribed()` before treating anyone as a member.

> [!WARNING]
> A provider that cannot do double opt-in with your configuration refuses the subscribe instead of silently making it single opt-in. Brevo needs a confirmation template configured first; see [Brevo](#brevo).

### Names, Merge Fields, and Tags

First and last names map to each provider's native fields. Custom fields go through `merge_field`, and tags through `tags`:

```rust
let options = SubscribeOptions::new()
    .first_name("Ada")
    .merge_field("CITY", "London")
    .tags(["beta", "weekly"]);
newsletter.subscribers().subscribe("reader@example.com", &options).await?;
```

Keys, values, names, and tags are validated and bounded before sending. A name carrying a newline, for example, is refused: it would become a header-injection attempt once the provider puts the name in an email.

Add or remove tags later without resubscribing:

```rust
newsletter.subscribers().add_tags("reader@example.com", &["beta"]).await?;
newsletter.subscribers().remove_tags("reader@example.com", &["beta"]).await?;
```

Brevo and MailerLite have no tags. Tag operations there return `NewsletterError::Unsupported` instead of being dropped or mapped onto lists, which would subscribe people to lists they never joined. Use the provider's own API if you need its native equivalent; that is the escape hatch.

### Updating an Existing Subscriber

By default, subscribing an address that is already on the list updates their fields. Set `update_existing(false)` to fail instead:

```rust
let options = SubscribeOptions::new().update_existing(false);
newsletter.subscribers().subscribe("reader@example.com", &options).await?;
```

Mailchimp honors this natively. Providers whose API always upserts (MailerLite, Brevo, Mailcoach) return `NewsletterError::Unsupported` for `false` rather than pretending they checked.

## Unsubscribing and Deleting

Unsubscribe marks the subscriber unsubscribed and keeps the record, so a later import cannot silently resubscribe them:

```rust
newsletter.unsubscribe("reader@example.com").await?;
```

Unsubscribe is idempotent. Unsubscribing an address that is not on the list succeeds, because the goal state already holds.

Delete is the erasure operation, for a GDPR-style removal request. It is separate from unsubscribe on purpose:

```rust
newsletter.subscribers().delete("reader@example.com").await?;
```

> [!WARNING]
> Deleting removes the suppression record with the subscriber. If you later import an old list, a deleted address can be resubscribed; an unsubscribed one cannot. Delete only when erasure is what you mean.

Both operations have named-list forms: `unsubscribe_from` and `delete_from`.

## Reading Subscribers

Read one subscriber from the default list:

```rust
if let Some(subscriber) = newsletter.subscribers().get("reader@example.com").await? {
    if subscriber.status.is_subscribed() {
        // A confirmed member.
    }
}
```

`get` returns `Ok(None)` only for "not on this list". Authentication, validation, and network failures are errors, so a provider outage never looks like an empty list.

`has` answers whether the address is on the list in any status. Pending and unsubscribed subscribers are on the list too, so check the status before mailing anyone.

The `Subscriber` value carries the normalized email, the list id, the status, the provider's own identifier when it has one, names, and tags where the provider reports them. A provider status this package does not recognize becomes `SubscriberStatus::Unknown` with the provider's word, never a guessed subscribed.

## Lists

Discover the lists at the provider, for a settings screen or a setup check:

```rust
for list in newsletter.lists().all().await? {
    println!("{} {}", list.id, list.name);
}
```

This returns the first page only: up to 100 lists on Mailchimp, MailerLite, and Mailcoach, and 50 on Brevo.

## Providers

The drivers live in `src/drivers/`, one file per provider. Everything above this section works the same on all four; this section is where they differ.

### Mailchimp

The list id is the audience id. The datacenter is read from the API key's suffix (`...-us1`) and validated before it becomes part of the host, so a crafted key cannot point the driver at another host.

Tags, merge fields, and double opt-in are native. Double opt-in sets the member status to `pending`, which makes Mailchimp send its confirmation email. Delete is Mailchimp's permanent delete, not archive.

### MailerLite

The list id is a group id. Double opt-in uses the `unconfirmed` status; whether MailerLite sends its confirmation email also depends on the account's double opt-in setting, so turn that on in MailerLite too.

MailerLite has groups instead of tags, so tag operations return `NewsletterError::Unsupported`.

> [!WARNING]
> MailerLite unsubscribe and delete act on the subscriber account-wide, not per group. Unsubscribing someone from one group through this package unsubscribes them everywhere in MailerLite. That is the provider's model; if you run several groups with independent consent, remove group membership through MailerLite's own API instead.

### Brevo

The list id is Brevo's numeric list id. Brevo contacts have attributes instead of tags, so tag operations return `NewsletterError::Unsupported`. Merge fields become contact attributes.

Double opt-in is a separate Brevo endpoint that needs a confirmation template id and a redirect URL from your Brevo account:

```text
NEWSLETTER_DOUBLE_OPT_IN_TEMPLATE_ID=3
NEWSLETTER_DOUBLE_OPT_IN_REDIRECT_URL=https://example.com/confirmed
```

Without them, a double opt-in subscribe fails closed. Unsubscribe unlinks the contact from this list only; it does not blacklist the contact. Delete removes the contact itself.

### Mailcoach

The list id is the email-list UUID. Set `NEWSLETTER_ENDPOINT` to your install's base URL:

```text
NEWSLETTER_PROVIDER=mailcoach
NEWSLETTER_API_KEY=<redacted>
NEWSLETTER_ENDPOINT=https://mail.example.com
NEWSLETTER_LIST=9b2f8c1a-0000-4000-8000-000000000000
```

Mailcoach is self-hostable, so this is the one driver with a configurable endpoint. The base URL is validated hard: `https` only (plain `http` only for a loopback development install), no credentials, query, or fragment, and cloud metadata addresses are refused outright.

Tags, merge fields (as `extra_attributes`), and double opt-in are native. The confirmation flag is always sent explicitly, so the account default cannot flip the semantics under your code.

For campaigns, templates, automations, and transactional mail, use `rupirate-mailcoach-sdk` alongside this package. List membership lives here; the rest of Mailcoach lives there, and the two compose rather than duplicate each other.

## Errors

`src/error.rs` defines `NewsletterError`. No variant carries the API key, a provider response body, or a submitted field value, so errors are safe to log.

| Error | Meaning |
|---|---|
| `InvalidEmail` | The address is malformed; nothing was sent |
| `InvalidListId` | The list id is malformed or path-unsafe |
| `InvalidInput` | A tag, name, or merge field is malformed |
| `Configuration` | No provider, no key, unknown provider, or malformed endpoint |
| `Unsupported` | The provider cannot do this; use its own API |
| `Provider` | The provider answered an error status, with a sanitized machine code when it sent one |
| `RateLimited` | The provider rate-limited you; carries a numeric `Retry-After` when sent |
| `Unavailable` | The provider could not be reached; whether the operation landed is unknown |
| `MalformedResponse` | The answer was not the documented shape, or over the size cap |

`error.is_retryable()` is true for rate limits, unavailability, and provider 5xx statuses. After an `Unavailable` subscribe, check the subscriber state before retrying: the subscribe may have landed.

## Testing

`NewsletterFake` records provider calls and answers from a queue, so your tests need no provider account:

```rust
use std::sync::Arc;
use rupirate::newsletter::{Mailchimp, Newsletter, NewsletterFake};

let fake = Arc::new(NewsletterFake::new());
fake.queue_json(r#"{"email_address":"reader@example.com","status":"pending"}"#);
let newsletter = Newsletter::new(Arc::new(
    Mailchimp::new("test-key-us1")?.with_transport(fake.clone()),
))
.with_default_list("a1b2c3d4e5")?;

newsletter.subscribe_pending("reader@example.com").await?;
assert_eq!(fake.sent_count(), 1);
assert_eq!(fake.sent()[0].body().unwrap()["status"], "pending");
```

With nothing queued, every call answers `200 {}`. Queue an error to simulate an outage. `Debug` on a recorded call redacts the credential headers and the body.

Provider calls go through the framework HTTP client, so `client::fake()` also intercepts them in application tests.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `NEWSLETTER_PROVIDER` | _(empty)_ | `mailchimp`, `mailerlite`, `brevo`, or `mailcoach`; empty disables the newsletter |
| `NEWSLETTER_API_KEY` | _(empty)_ | Provider API key (Mailcoach API token); required with a provider |
| `NEWSLETTER_LIST` | _(empty)_ | Default list id for the short forms |
| `NEWSLETTER_ENDPOINT` | _(empty)_ | Mailcoach base URL; required for `mailcoach`, ignored otherwise |
| `NEWSLETTER_DOUBLE_OPT_IN_TEMPLATE_ID` | `0` | Brevo confirmation template id for double opt-in |
| `NEWSLETTER_DOUBLE_OPT_IN_REDIRECT_URL` | _(empty)_ | Where Brevo redirects after confirmation |
| `NEWSLETTER_TIMEOUT_SECONDS` | `10` | Seconds to wait for the provider |

To build the service yourself instead of through the provider, construct a driver and wrap it:

```rust
use std::sync::Arc;
use rupirate::newsletter::{Mailchimp, Newsletter};

let newsletter = Newsletter::new(Arc::new(Mailchimp::new(&api_key)?))
    .with_default_list("a1b2c3d4e5")?;
```

## Limitations

- Brevo and MailerLite have no tags; tag operations return an unsupported error.
- MailerLite unsubscribe and delete are account-wide, not per group.
- List discovery returns the first page only.
- A subscribe that fails with `Unavailable` may or may not have landed; check state before retrying. On Mailchimp, tags are applied in a second call after the subscribe, so a tag failure also leaves the subscribe in place; the error tells you the second call failed, not that nothing happened.
- Whether an existing blacklisted or cleaned address can be resubscribed, and what a provider reports for it, is the provider's policy. Read the subscriber back with `get` when that distinction matters.
- No campaign sending. This package manages list membership; sending belongs to the provider, and for Mailcoach to `rupirate-mailcoach-sdk`.

## License

MIT
