# rupirate-newsletter

Mailing-list management for Laravel Rust.

The framework's mail is transactional only: it sends to addresses you name and knows nothing about lists, consent, or unsubscribes. This package adds that layer, in the shape of spatie/laravel-newsletter rebuilt natively: Mailchimp, MailerLite, Brevo, and Mailcoach as feature-gated drivers of one package, behind one subscription API. It is not affiliated with Laravel, Spatie, or any provider.

## Features

- One subscription API over four providers: subscribe, double opt-in pending subscribe, unsubscribe, get, tags, delete, and list discovery.
- Concept classes with no god-class: `Newsletter` is the configured service, `Lists` and `Subscribers` are the operations, one driver class per provider.
- Consent fails closed: a double opt-in subscribe stays pending, a provider that cannot do what was asked (tags where there are no tags) returns an error instead of silently dropping it, and unsubscribe is idempotent and never deletes.
- API keys travel in headers only and never appear in errors, logs, or `Debug` output; provider error bodies are never echoed.
- Fixed provider endpoints, no redirects, size-capped responses, and a hard-validated endpoint for self-hosted Mailcoach.
- A recording `NewsletterFake` transport for tests, and provider-specific escape hatches documented where providers differ.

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

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::newsletter::NewsletterServiceProvider);
})
```

## Quick Start

Set the provider, key, and default list in `.env`:

```text
NEWSLETTER_PROVIDER=mailchimp
NEWSLETTER_API_KEY=<redacted>
NEWSLETTER_LIST=a1b2c3d4e5
```

Then subscribe with double opt-in, so the provider sends its confirmation email and the subscriber stays pending until they click:

```rust
use rupirate::newsletter::{Newsletter, SubscribeOptions};

let subscriber = newsletter
    .subscribers()
    .subscribe(
        "reader@example.com",
        &SubscribeOptions::new()
            .double_opt_in(true)
            .first_name("Ada")
            .tags(["beta"]),
    )
    .await?;
assert!(!subscriber.status.is_subscribed()); // pending until confirmed

newsletter.unsubscribe("reader@example.com").await?;
```

**Note:** `NEWSLETTER_LIST` is a Mailchimp audience id, a MailerLite group id, a Brevo numeric list id, or a Mailcoach email-list UUID, depending on the provider. For Mailcoach, also set `NEWSLETTER_ENDPOINT` to your install's base URL.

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

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-newsletter/DOCUMENTATION.md) for the full guide: per-provider differences and escape hatches, double opt-in semantics, tags, error handling, and testing.

## Limitations

- Brevo and MailerLite have no tags; tag operations return an unsupported error instead of being dropped or mapped onto lists.
- MailerLite unsubscribe and delete act on the subscriber account-wide, not per group; that is the provider's model.
- List discovery returns the first page only (50 to 100 lists, depending on the provider).
- No campaign sending: this package manages list membership. For Mailcoach campaigns and templates, use `rupirate-mailcoach-sdk` alongside it.

## License

MIT
