# rupirate-push-notifications

[![crates.io](https://img.shields.io/crates/v/rupirate-push-notifications.svg)](https://crates.io/crates/rupirate-push-notifications)
[![downloads](https://img.shields.io/crates/d/rupirate-push-notifications.svg)](https://crates.io/crates/rupirate-push-notifications)
[![license](https://img.shields.io/crates/l/rupirate-push-notifications.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-push-notifications/LICENSE)
[![docs.rs](https://docs.rs/rupirate-push-notifications/badge.svg)](https://docs.rs/rupirate-push-notifications)

Push notifications for Laravel Rust: FCM, APNs, and Web Push as feature-gated drivers of one package. You build one provider-neutral message, send it to device tokens and browser subscriptions through one send API, and handle one error shape for every provider. A framework notification channel plugs push into the same notification flow as mail and SMS, queued delivery included, and a subscription registry prunes dead targets as providers report them.

## Features

- One send API over FCM (HTTP v1 with service-account OAuth2), APNs (token-based authentication over HTTP/2), and Web Push (VAPID with encrypted payloads), each behind its own cargo feature.
- A provider-neutral `PushMessage` with data, badge, sound, TTL, priority, collapse id, silent mode, image, and click action.
- Typed targets: the provider is part of the target, so a message never goes to the wrong service.
- A framework notification channel: `#[via(PushChannel)]` messages, a route per notifiable, and queued delivery with the framework retry rule.
- Subscription management per owner, deduplicated and capped, with dead targets pruned on delivery.
- One error shape for every provider: prune on `Gone`, retry on `Unavailable`, fix credentials on `Authentication`.
- Per-provider payload caps enforced before sending, so an oversized message fails here with the limit named.
- Credentials fail closed and never leak: provider error bodies are reduced to reason codes, tokens and keys are redacted in `Debug`, and Web Push endpoints are validated as an SSRF surface.
- Recording fakes for tests at both the provider and transport level.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["push_notifications"] }
```

```bash
# Or with cargo:
cargo add rupirate --features push_notifications
```

Or install the crate directly:

```toml
[dependencies]
rupirate-push-notifications = "0.1.1"
```

Examples use the facade paths (`rupirate::push_notifications::...`). If you installed the crate directly, use `rupirate_push_notifications::...` instead.

All three drivers are on by default. To compile only the drivers you use, install the crate directly with the features you need. An Android-only application needs only FCM:

```toml
[dependencies]
rupirate-push-notifications = { version = "0.1.1", default-features = false, features = ["fcm"] }
```

Register the provider in your application:

```rust
use laravel::Application;
use rupirate::push_notifications::PushServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PushServiceProvider);
});
```

The provider discovers the `PUSH_*` configuration, builds the `Push` service with one driver per configured provider, and registers an in-memory `Subscriptions` registry. There are no migrations. Every provider is optional. Configure the ones you send through, and a half-configured provider fails the boot with the missing setting named.

## Quick Start

Configure the providers you send through in your environment. This billing application sends through all three:

```bash
PUSH_FCM_SERVICE_ACCOUNT_JSON={"type":"service_account","project_id":"billing","client_email":"push@billing.iam.gserviceaccount.com","private_key":"-----BEGIN PRIVATE KEY-----\n...\n-----END PRIVATE KEY-----\n"}
PUSH_APNS_PRIVATE_KEY=-----BEGIN PRIVATE KEY-----...
PUSH_APNS_KEY_ID=ABC123DEFG
PUSH_APNS_TEAM_ID=TEAM123456
PUSH_APNS_BUNDLE_ID=com.example.billing
PUSH_VAPID_PRIVATE_KEY=<base64url private key>
PUSH_VAPID_SUBJECT=mailto:push@example.com
```

Then resolve the `Push` service and send. Ada's invoice 42 is paid, and her Android phone gets the news:

```rust
use rupirate::push_notifications::{Push, PushMessage, PushTarget};

async fn invoice_paid(device_token: &str) -> laravel::Result<()> {
    let push = laravel::resolve::<Push>().await?;
    let message = PushMessage::alert("Invoice paid", "Your invoice is paid.")
        .data("invoice_id", "42")
        .click_action("/invoices/42");
    let target = PushTarget::fcm(device_token).map_err(|error| error.into_laravel_error())?;
    let receipt = push
        .send(&target, &message)
        .await
        .map_err(|error| error.into_laravel_error())?;
    println!("{} accepted the message", receipt.provider);
    Ok(())
}
```

**Note:** Keep personal data out of titles, bodies, and data. Payloads travel through Apple, Google, and browser push infrastructure and sit on lock screens. Send an identifier, as above, and fetch the details in the app.

Most applications send through notifications instead, with the channel doing the delivery and pruning. The [full guide](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-push-notifications/DOCUMENTATION.md) shows that flow end to end.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `PUSH_FCM_SERVICE_ACCOUNT_JSON` | _(empty)_ | The FCM service account JSON document. When set, the `PUSH_FCM_*` parts below are ignored. |
| `PUSH_FCM_PROJECT_ID` | _(empty)_ | The Firebase project id, when configuring FCM from parts. |
| `PUSH_FCM_CLIENT_EMAIL` | _(empty)_ | The service account client email, from parts. |
| `PUSH_FCM_PRIVATE_KEY` | _(empty)_ | The service account private key PEM, from parts. |
| `PUSH_APNS_PRIVATE_KEY` | _(empty)_ | The APNs `.p8` private key contents. |
| `PUSH_APNS_KEY_ID` | _(empty)_ | The APNs key id, 10 characters. |
| `PUSH_APNS_TEAM_ID` | _(empty)_ | The Apple team id, 10 characters. |
| `PUSH_APNS_BUNDLE_ID` | _(empty)_ | The app bundle id, sent as the APNs topic. |
| `PUSH_APNS_ENVIRONMENT` | `production` | `production` or `sandbox`. |
| `PUSH_VAPID_PRIVATE_KEY` | _(empty)_ | The VAPID private key: PKCS#8 PEM or base64url DER. |
| `PUSH_VAPID_PUBLIC_KEY` | _(empty)_ | The VAPID public key browsers subscribe with. Derived from the private key when empty. |
| `PUSH_VAPID_SUBJECT` | _(empty)_ | The VAPID subject: a `mailto:` address or `https:` URL. |
| `PUSH_WEBPUSH_ALLOWED_HOSTS` | _(empty)_ | Comma-separated allowed Web Push endpoint host suffixes. Empty accepts any public `https` host. |
| `PUSH_TIMEOUT_SECONDS` | `10` | How long one provider call may take, in seconds. Clamped to 1 to 60. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-push-notifications/DOCUMENTATION.md) for the full guide: messages, targets, the notification channel, subscriptions, each provider driver, errors, testing, and the API reference.

## Limitations

- Sends are sequential per batch and capped at 1000 targets. Chunk large audiences across queue jobs.
- The bundled subscription store is in-memory. Implement `SubscriptionStore` over your database for production. The trait is four methods.
- There are no FCM topic or condition sends, no APNs Live Activities or VoIP pushes, and no provider-side scheduling.
- Delivery past the provider is best-effort. A receipt means the provider accepted the message, not that a human saw it.
- The drivers are tested against fake transports with provider-shaped answers. They have not been run against live FCM, APNs, or browser push services with real credentials.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-push-notifications/LICENSE).
