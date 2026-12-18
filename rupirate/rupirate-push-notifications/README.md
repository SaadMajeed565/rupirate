# rupirate-push-notifications

Push notifications for Laravel Rust: FCM, APNs, and Web Push as feature-gated drivers of one package.

The framework notifies by mail, SMS, and Slack, and lets packages add channels. This package is the push channel pack: one provider-neutral message, three drivers, subscription management with pruning, and a notification channel that plugs into the framework flow, queued delivery included. It is not affiliated with Laravel, Firebase, or Apple.

## Features

- One send API over FCM (HTTP v1 with service-account OAuth2), APNs (token-based, HTTP/2), and Web Push (VAPID with encrypted payloads), each behind its own cargo feature.
- A framework notification channel: `#[via(PushChannel)]` messages, routes per notifiable, queued delivery with the framework's retry rule.
- Subscription management per owner, deduplicated and capped, with dead targets pruned as providers report them.
- One error shape for every provider: prune on `Gone`, retry on `Unavailable`, fix credentials on `Authentication`.
- Per-provider payload caps enforced before sending, so an oversized message fails with the limit named.
- Credentials fail closed and never leak: provider bodies are reduced to reason codes, tokens and keys are redacted in `Debug`, and Web Push endpoints are validated as an SSRF surface.
- Recording fakes for tests at both the transport and provider level.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["push_notifications"] }
```

```bash
# Or with cargo:
cargo add rupirate --features push_notifications
```

Examples use the facade paths (`rupirate::push_notifications::`). If you installed the crate directly, use `rupirate_push_notifications::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-push-notifications = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-push-notifications = { path = "../rupirate-push-notifications" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::push_notifications::PushServiceProvider);
})
```

All three drivers are on by default. An Android-only application can turn the rest off with `default-features = false, features = ["fcm"]` on the direct crate.

## Quick Start

Configure the providers you send through in `.env`, then send:

```text
PUSH_FCM_SERVICE_ACCOUNT_JSON={"type":"service_account",...}
PUSH_APNS_PRIVATE_KEY=-----BEGIN PRIVATE KEY-----...
PUSH_APNS_KEY_ID=ABC123DEFG
PUSH_APNS_TEAM_ID=TEAM123456
PUSH_APNS_BUNDLE_ID=com.example.app
PUSH_VAPID_PRIVATE_KEY=<base64url private key>
PUSH_VAPID_SUBJECT=mailto:push@example.com
```

```rust
use rupirate::push_notifications::{Push, PushMessage, PushTarget};

let push = laravel::resolve::<Push>().await?;
let message = PushMessage::alert("Invoice paid", "Your invoice is paid.")
    .data("invoice_id", "42");
push.send(&PushTarget::fcm(device_token)?, &message).await?;
```

Or send through a notification, with the channel doing the delivery:

```rust
#[notification]
impl InvoicePaid {
    #[via(PushChannel)]
    fn push(&self, user: &User) -> PushMessage {
        PushMessage::alert("Invoice paid", "Your invoice is paid.")
            .data("invoice_id", self.invoice_id.to_string())
    }
}
```

## Configuration

| Variable | Default | Meaning |
| --- | --- | --- |
| `PUSH_FCM_SERVICE_ACCOUNT_JSON` | empty | The FCM service account JSON document. |
| `PUSH_FCM_PROJECT_ID` / `PUSH_FCM_CLIENT_EMAIL` / `PUSH_FCM_PRIVATE_KEY` | empty | FCM credentials from parts, when no JSON document is set. |
| `PUSH_APNS_PRIVATE_KEY` | empty | The APNs `.p8` key contents. |
| `PUSH_APNS_KEY_ID` / `PUSH_APNS_TEAM_ID` / `PUSH_APNS_BUNDLE_ID` | empty | The APNs key id, team id, and app bundle id. |
| `PUSH_APNS_ENVIRONMENT` | `production` | `production` or `sandbox`. |
| `PUSH_VAPID_PRIVATE_KEY` | empty | The VAPID private key (PEM or base64url DER). |
| `PUSH_VAPID_PUBLIC_KEY` | empty | The VAPID public key. Derived from the private key when empty. |
| `PUSH_VAPID_SUBJECT` | empty | A `mailto:` address or `https:` URL for the push service. |
| `PUSH_WEBPUSH_ALLOWED_HOSTS` | empty | Comma-separated allowed Web Push endpoint host suffixes. |
| `PUSH_TIMEOUT_SECONDS` | `10` | Seconds one provider call may take. |

A half-configured provider fails the boot with the missing setting named.

## Documentation

The full guide is in [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-push-notifications/DOCUMENTATION.md).

## Limitations

- Sends are sequential per batch, capped at 1000 targets. Chunk large audiences across queue jobs.
- The bundled subscription store is in-memory. Implement `SubscriptionStore` over your database for production; the trait is four methods.
- No FCM topic or condition sends, no APNs Live Activities or VoIP pushes, and no provider-side scheduling in this version.
- Delivery past the provider is best-effort. A receipt means the provider accepted the message, not that a human saw it.
- Keep personal data out of payloads: they travel through Apple, Google, and browser push infrastructure and sit on lock screens. Send an identifier and fetch details in the app.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-push-notifications/LICENSE).
