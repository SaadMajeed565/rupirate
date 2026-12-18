# rupirate-push-notifications

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Messages](#messages)
- [Targets](#targets)
- [Sending Directly](#sending-directly)
- [The Notification Channel](#the-notification-channel)
- [Subscriptions](#subscriptions)
- [Providers](#providers)
  - [FCM](#fcm)
  - [APNs](#apns)
  - [Web Push](#web-push)
- [Errors](#errors)
- [Testing](#testing)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

rupirate-push-notifications sends push notifications for Laravel Rust through Firebase Cloud Messaging, Apple Push Notification service, and Web Push. One provider-neutral message renders into each service's payload, and one error shape covers every provider, so application code handles pruning and retries once instead of three times.

The running example in this guide is a billing application. When an invoice is paid, the customer gets a push on whichever devices they registered: an Android phone through FCM, an iPhone through APNs, and a browser through Web Push.

Each driver sits behind its own cargo feature (`fcm`, `apns`, `webpush`, all on by default), and the framework notification channel plugs push into the same notification flow as mail and SMS, queued delivery included.

> [!WARNING]
> Push payloads travel through Apple, Google, and browser push infrastructure and sit on lock screens. Keep personal data out of titles, bodies, and data. Send an identifier and fetch the details in the app.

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

To compile only the drivers you use, install the crate directly with the features you need:

```toml
[dependencies]
rupirate-push-notifications = { version = "0.1.0", default-features = false, features = ["fcm"] }
```

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::push_notifications::PushServiceProvider);
})
```

## Getting Started

Configure the providers you send through in `.env`. Every provider is optional, and a half-configured one fails the boot with the missing setting named.

```text
PUSH_FCM_SERVICE_ACCOUNT_JSON={"type":"service_account","project_id":"billing",...}
PUSH_APNS_PRIVATE_KEY=-----BEGIN PRIVATE KEY-----...
PUSH_APNS_KEY_ID=ABC123DEFG
PUSH_APNS_TEAM_ID=TEAM123456
PUSH_APNS_BUNDLE_ID=com.example.billing
PUSH_VAPID_PRIVATE_KEY=<base64url private key>
PUSH_VAPID_SUBJECT=mailto:push@example.com
```

Then resolve the `Push` service and send:

```rust
use rupirate::push_notifications::{Push, PushMessage, PushTarget};

let push = laravel::resolve::<Push>().await?;
let message = PushMessage::alert("Invoice paid", "Your invoice is paid.")
    .data("invoice_id", "42");
push.send(&PushTarget::fcm(device_token)?, &message).await?;
```

Most applications send through notifications instead. The channel section below shows that flow.

## Messages

Messages live in `src/message.rs`. `PushMessage::alert(title, body)` is the common case; every other field is a builder method.

```rust
use rupirate::push_notifications::{Priority, PushMessage};

let message = PushMessage::alert("Invoice paid", "Your invoice is paid.")
    .data("invoice_id", "42")
    .badge(1)
    .sound("default")
    .priority(Priority::High)
    .ttl_seconds(3600)
    .collapse_id("invoice-42")
    .click_action("/invoices/42");
```

| Method | Meaning |
| --- | --- |
| `title`, `body` | The alert text. |
| `data(key, value)` | One custom entry for the app or service worker. At most 32 entries; provider-reserved keys are refused. |
| `badge(count)` | The app badge count, iOS and supporting launchers. |
| `sound(name)` | A bundled sound file name, or `default`. |
| `ttl_seconds(seconds)` | How long the provider holds the message for an offline device, at most 28 days. |
| `priority(Priority)` | `Low`, `Normal`, or `High`, mapped to each provider's priority or urgency. |
| `collapse_id(id)` | A newer message with the same id replaces an undelivered older one. |
| `silent(true)` | A data-only background message with no alert. |
| `image_url(url)` | An `https` image shown with the notification where supported. |
| `click_action(action)` | Where a tap leads, delivered as data. |

Fields a provider does not support are dropped for that provider. A silent message must not carry a title or body, and an alert message needs at least one of them; validation refuses combinations providers would silently drop.

Payload caps are enforced before sending: 4096 bytes for FCM and APNs, about 3993 bytes of plaintext for Web Push. An oversized message fails with the limit named, before anything is sent.

## Targets

Targets live in `src/target.rs`. The provider is part of the target, so a message can never go to the wrong service by mixing up token lists.

```rust
use rupirate::push_notifications::{PushTarget, WebPushSubscription};

let android = PushTarget::fcm(registration_token)?;
let iphone = PushTarget::apns(device_token)?;
let browser = PushTarget::webpush(WebPushSubscription::from_json(&subscription_json)?);
```

Device tokens are validated for shape and never echoed in errors or `Debug` output. `target.identity()` is a provider-plus-fingerprint string that is safe to log and to use as a store key.

A browser subscription is the JSON `PushSubscription.toJSON()` produces. Its endpoint is a URL your server POSTs to, so it is validated as a server-side request forgery surface: `https` only, no credentials, no private, loopback, link-local, or local-name host, and redirects are never followed.

> [!NOTE]
> Hostnames are not resolved by this package. A public name that resolves to a private address is not caught here. The Web Push driver accepts an allowed-hosts list (`PUSH_WEBPUSH_ALLOWED_HOSTS`) for applications that only accept the known browser push services.

## Sending Directly

Direct sending lives in `src/push.rs`. `send` delivers to one target; `send_many` delivers to many and returns one outcome per target, so one dead token never blocks the rest.

```rust
let outcomes = push.send_many(&targets, &message).await?;
for outcome in &outcomes {
    if outcome.should_prune() {
        // Remove outcome.target_identity from your store.
    }
}
```

One send carries at most 1000 targets, sequentially. Providers rate-limit per project, and a bounded rate beats a burst that earns a quota refusal for the whole batch. Chunk large audiences across queue jobs.

A target whose provider has no configured driver is an error naming the provider, never a silent skip.

## The Notification Channel

The channel lives in `src/channel.rs`. Add `PushChannel` to a notification and build the message with a `#[via(PushChannel)]` method. The notifiable returns its `PushRoute` from `Receives<PushChannel>`.

```rust
use rupirate::push_notifications::{PushChannel, PushMessage, PushRoute};

#[notification]
impl InvoicePaid {
    #[via(PushChannel)]
    fn push(&self, user: &User) -> PushMessage {
        PushMessage::alert("Invoice paid", "Your invoice is paid.")
            .data("invoice_id", self.invoice_id.to_string())
    }
}

impl Receives<PushChannel> for User {
    fn route(&self) -> Option<PushRoute> {
        PushRoute::new(self.push_targets.clone())
            .ok()
            .map(|route| route.owner(self.id.to_string()))
    }
}
```

Sending and queueing work like every other channel: `notification::to(&user).send(InvoicePaid { .. })` or `.queue(..)`. Queued delivery retries transient failures and gives up on permanent ones, and this package's error statuses are mapped for that rule. The message is also checked before anything is sent, so a malformed message fails in the code that sent it.

A send counts as delivered when at least one target accepts. When every target fails, a retryable error wins over a permanent one, so the queue retries a batch that might still land. When the route names an owner and a `Subscriptions` registry is registered, dead targets are pruned after the send.

## Subscriptions

Subscriptions live in `src/subscriptions.rs`. Register targets per owner when a device signs in or a browser subscribes, and deliver through the registry so dead targets are pruned as providers report them.

```rust
use rupirate::push_notifications::Subscriptions;

let subscriptions = laravel::resolve::<Subscriptions>().await?;
subscriptions.register(&user.id.to_string(), PushTarget::fcm(token)?)?;

let outcomes = subscriptions
    .deliver(&push, &user.id.to_string(), &message)
    .await?;
```

Registration deduplicates by target identity and caps each owner at 32 targets. An owner with no targets is an empty outcome list, not an error: not having the app installed is normal. `remove` handles logout, and `remove_all` handles account deletion.

The bundled store is in-memory, which suits tests and single-process applications. For production, implement `SubscriptionStore` over your database table (owner id, provider, token or subscription JSON, identity for dedupe) and register `Subscriptions::with_store(..)` in place of the default.

> [!WARNING]
> Stored targets contain device tokens and subscription keys. Treat them as credentials: keep them out of logs, and encrypt them at rest if your threat model asks for it.

## Providers

Drivers live in `src/providers/`. Each renders the neutral message into its service's payload, enforces the service's cap, and maps the answer onto the shared error shape. Endpoints are fixed per provider; there is no configurable URL a typo or an attacker can point at an internal address.

### FCM

The FCM driver (`src/providers/fcm.rs`) uses the HTTP v1 API. Authentication is the service-account OAuth2 flow: a short-lived RS256 JWT signed with the service account key is exchanged at Google's fixed token endpoint, and the access token is cached until shortly before it expires.

Configure it with the service account JSON document, or from parts:

```text
PUSH_FCM_SERVICE_ACCOUNT_JSON={"type":"service_account","project_id":"billing","client_email":"...","private_key":"-----BEGIN PRIVATE KEY-----\n..."}
```

The message renders into `notification` plus `data`, with Android priority, TTL, and collapse key, and an APNs section carrying badge and sound for iOS devices reached through FCM. An `UNREGISTERED` answer is `Gone`; quota and server answers are `Unavailable` with the provider's retry hint when it sends one.

### APNs

The APNs driver (`src/providers/apns.rs`) uses token-based authentication: an ES256 JWT signed with your `.p8` key, cached and refreshed inside Apple's window. It sends over HTTP/2 with its own client, because APNs requires HTTP/2 and the framework HTTP client does not negotiate it.

```text
PUSH_APNS_PRIVATE_KEY=-----BEGIN PRIVATE KEY-----...
PUSH_APNS_KEY_ID=ABC123DEFG
PUSH_APNS_TEAM_ID=TEAM123456
PUSH_APNS_BUNDLE_ID=com.example.billing
PUSH_APNS_ENVIRONMENT=production
```

Device tokens are environment-specific. A sandbox token sent to production is refused as a bad token, which is why the environment is explicit. Set `PUSH_APNS_ENVIRONMENT=sandbox` for development builds.

The message renders into `aps.alert` with badge and sound, custom data as top-level keys, and `mutable-content` when an image is set, so your notification service extension can fetch it. Silent messages use the background push type at priority 5, as Apple requires. A 410 answer is `Gone`; an expired provider token is refreshed and retried exactly once.

### Web Push

The Web Push driver (`src/providers/webpush.rs`) signs VAPID tokens (RFC 8292) and encrypts payloads with the `aes128gcm` content encoding (RFC 8291), so the push service cannot read the message.

Generate one VAPID key pair per application and keep it stable. Browsers bind subscriptions to the public key, so rotating it invalidates every existing subscription.

```rust
use rupirate::push_notifications::VapidKeys;

let keys = VapidKeys::generate()?;
let private = keys.private_key().expose(); // Store as a secret.
let public = keys.public_key(); // Ship to the browser.
```

```text
PUSH_VAPID_PRIVATE_KEY=<the generated private key>
PUSH_VAPID_SUBJECT=mailto:push@example.com
```

The private key may be PKCS#8 PEM or base64url DER. A raw 32-byte scalar from another VAPID tool is refused; generate the pair with `VapidKeys::generate` or convert the key to PEM. The public key is derived when `PUSH_VAPID_PUBLIC_KEY` is empty, and a set public key must match the private one. The subject is a `mailto:` address or `https:` URL the push service can contact about your traffic; services refuse VAPID tokens without one.

The service worker receives the message as JSON: `title`, `body`, `data`, and the optional fields you set. Browsers generally require a visible notification for Web Push, so silent Web Push may be throttled or shown as a generic alert by the browser.

To accept only the known browser push services, list their host suffixes:

```text
PUSH_WEBPUSH_ALLOWED_HOSTS=fcm.googleapis.com,push.services.mozilla.com,web.push.apple.com
```

## Errors

Every failure is a `PushError`, whatever the provider. Match on it, or convert it with `into_laravel_error()` in a handler.

| Variant | Meaning | What to do |
| --- | --- | --- |
| `Configuration` | A setting or credential is missing or malformed; the message names the setting. | Fix the configuration. |
| `InvalidMessage` | The message or target failed validation before sending. | Fix the message or target. |
| `ProviderNotConfigured` | No driver covers the target's provider. | Configure the provider or drop the target. |
| `Authentication` | The provider rejected the credentials. Nothing was delivered. | Fix the credentials; retrying as-is will not help. |
| `Gone` | The token or subscription is dead. | Prune the target. `should_prune()` is true. |
| `Rejected` | The provider refused this message permanently. | Fix the message. |
| `Unavailable` | Rate-limited or temporarily unavailable, with a retry hint when sent. | Retry later. `is_retryable()` is true. |
| `Transport` | The request never completed. The message may or may not have been accepted. | Retry later if a duplicate is acceptable. |

Error text never contains credentials, device tokens, subscription keys, or payload text. Provider response bodies are reduced to their documented reason codes before they reach an error.

## Testing

Two fakes cover the two seams. `PushProviderFake` replaces a whole driver in application tests:

```rust
use rupirate::push_notifications::{ProviderKind, Push, PushProviderFake};

let fake = std::sync::Arc::new(PushProviderFake::new(ProviderKind::Fcm));
let push = Push::new().with_provider(fake.clone());
// Send through push, then assert on fake.sent().
```

`PushFake` replaces the transport under a real driver, so payload rendering, signing, and error mapping run for real against queued answers:

```rust
use rupirate::push_notifications::PushFake;

let fake = std::sync::Arc::new(PushFake::new());
fake.queue_json(410, r#"{"reason":"Unregistered"}"#);
let driver = apns_driver.with_transport(fake.clone());
```

`fail_with` on the provider fake simulates a dead token or an outage for pruning and retry tests.

## Configuration

Configuration lives in `src/config.rs`. The provider discovers the `PushConfig` section from the environment; applications override it in `src/config/` like any other section.

| Variable | Default | Meaning |
| --- | --- | --- |
| `PUSH_FCM_SERVICE_ACCOUNT_JSON` | empty | The FCM service account JSON document. |
| `PUSH_FCM_PROJECT_ID` | empty | The Firebase project id, when configuring from parts. |
| `PUSH_FCM_CLIENT_EMAIL` | empty | The service account client email, from parts. |
| `PUSH_FCM_PRIVATE_KEY` | empty | The service account private key PEM, from parts. |
| `PUSH_APNS_PRIVATE_KEY` | empty | The APNs `.p8` key contents. |
| `PUSH_APNS_KEY_ID` | empty | The APNs key id, 10 characters. |
| `PUSH_APNS_TEAM_ID` | empty | The Apple team id, 10 characters. |
| `PUSH_APNS_BUNDLE_ID` | empty | The app bundle id, sent as the APNs topic. |
| `PUSH_APNS_ENVIRONMENT` | `production` | `production` or `sandbox`. |
| `PUSH_VAPID_PRIVATE_KEY` | empty | The VAPID private key: PEM or base64url DER. |
| `PUSH_VAPID_PUBLIC_KEY` | empty | The VAPID public key. Derived when empty; must match when set. |
| `PUSH_VAPID_SUBJECT` | empty | A `mailto:` address or `https:` URL. |
| `PUSH_WEBPUSH_ALLOWED_HOSTS` | empty | Comma-separated allowed endpoint host suffixes. |
| `PUSH_TIMEOUT_SECONDS` | `10` | Seconds one provider call may take, 1 to 60. |

Configuring a provider whose cargo feature is disabled is a boot error naming the provider, not a silent skip. Drivers can also be built by hand and handed to `Push::with_provider`, outside an application or with per-tenant credentials.

## Limitations

- Sends are sequential per batch, capped at 1000 targets. Chunk large audiences across queue jobs.
- The bundled subscription store is in-memory. Implement `SubscriptionStore` over your database for production.
- No FCM topic or condition sends, no APNs Live Activities or VoIP pushes, and no provider-side scheduling in this version.
- Delivery past the provider is best-effort. A receipt means the provider accepted the message, not that a human saw it.
- Web Push endpoint hostnames are not resolved by this package, as described under Targets.
- One driver per provider per `Push` service. For multiple Firebase projects or bundle ids, build one `Push` per tenant.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-push-notifications/LICENSE).
