# rupirate-push-notifications

- [Introduction](#introduction)
- [Installation](#installation)
  - [Driver features](#driver-features)
- [Getting Started](#getting-started)
- [Messages](#messages)
  - [Alert messages](#alert-messages)
  - [Silent messages](#silent-messages)
  - [Message limits](#message-limits)
- [Targets](#targets)
  - [Device tokens](#device-tokens)
  - [Web Push subscriptions](#web-push-subscriptions)
- [Sending Directly](#sending-directly)
  - [One target](#one-target)
  - [Many targets](#many-targets)
- [The Notification Channel](#the-notification-channel)
- [Subscriptions](#subscriptions)
  - [Your own store](#your-own-store)
- [Providers](#providers)
  - [FCM](#fcm)
  - [APNs](#apns)
  - [Web Push](#web-push)
  - [Building drivers by hand](#building-drivers-by-hand)
- [Errors](#errors)
- [Testing](#testing)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Push](#push)
  - [PushMessage](#pushmessage)
  - [Targets and routes](#targets-and-routes)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-push-notifications` sends push notifications for your Laravel Rust application through Firebase Cloud Messaging, Apple Push Notification service, and Web Push. One provider-neutral message renders into each service's payload, and one error shape covers every provider, so your code handles pruning and retries once instead of three times.

The core pieces are:

- **`PushServiceProvider`** wires the package into your application, and **`PushConfig`** is the `PUSH_*` environment section.
- **`Push`** is the service: one send API over the configured drivers.
- **`PushMessage`** is the provider-neutral message, with **`Priority`** as its delivery urgency.
- **`PushTarget`** is where a message goes: an FCM token, an APNs token, or a **`WebPushSubscription`**. The provider is part of the target.
- **The drivers**, behind the `PushProvider` trait: `FcmProvider`, `ApnsProvider`, and `WebPushProvider`, each behind its cargo feature.
- **`Subscriptions`** manages registrations per owner and prunes dead targets as providers report them. `SubscriptionStore` is the storage seam and `InMemorySubscriptions` is the bundled store.
- **`PushChannel`** is the framework notification channel, so push sends through the same notification flow as mail and SMS, queued delivery included.
- **`PushError`** is the one error shape: prune on `Gone`, retry on `Unavailable`, fix credentials on `Authentication`.
- **`PushFake`** and **`PushProviderFake`** record sends in tests.

Credentials fail closed and never leak. Provider error bodies are reduced to their documented reason codes, tokens and keys are redacted in `Debug` output, endpoints are fixed per provider, and Web Push subscription endpoints are validated as a server-side request forgery surface. Payload caps are enforced before sending, per provider.

This guide uses one example throughout: a billing application. Ada is a customer, invoice `42` is hers, and she has registered three devices: an Android phone through FCM, an iPhone through APNs, and a browser through Web Push. When invoice 42 is paid, Ada gets a push on whichever devices she registered. Swap in your own users, devices, and events. The flow stays the same.

**Warning:** Push payloads travel through Apple, Google, and browser push infrastructure and sit on lock screens. Keep personal data out of titles, bodies, and data. Send an identifier and fetch the details in the app.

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

Examples in this guide use the facade paths (`rupirate::push_notifications::...`). If you installed the crate directly, use `rupirate_push_notifications::...` instead. Everything else is identical.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::push_notifications::PushServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PushServiceProvider);
});
```

The provider discovers the `PushConfig` section from the environment, builds the `Push` service with one driver per configured provider, and registers an in-memory `Subscriptions` registry and the `PushConfig` itself. There are no migrations and no routes. A half-configured provider fails the boot with the missing setting named, rather than failing the first send.

### Driver features

Each driver sits behind its own cargo feature, and all three are on by default:

| Feature | Driver |
|---|---|
| `fcm` | Firebase Cloud Messaging, for Android and for iOS and web through FCM. |
| `apns` | Apple Push Notification service, direct. |
| `webpush` | Web Push with VAPID, to browser push services. |

The facade install compiles all three. To compile only the drivers you use, install the crate directly. The billing application sends to Android, iPhone, and browsers, so it keeps all three. An Android-only application needs only FCM:

```toml
[dependencies]
rupirate-push-notifications = { version = "0.1.1", default-features = false, features = ["fcm"] }
```

Configuring a provider in the environment while its feature is disabled is a boot error naming the provider, not a silent skip.

## Getting Started

Configure the providers you send through in your environment. Every provider is optional. The billing application configures all three:

```bash
PUSH_FCM_SERVICE_ACCOUNT_JSON={"type":"service_account","project_id":"billing","client_email":"push@billing.iam.gserviceaccount.com","private_key":"-----BEGIN PRIVATE KEY-----\n...\n-----END PRIVATE KEY-----\n"}
PUSH_APNS_PRIVATE_KEY=-----BEGIN PRIVATE KEY-----...
PUSH_APNS_KEY_ID=ABC123DEFG
PUSH_APNS_TEAM_ID=TEAM123456
PUSH_APNS_BUNDLE_ID=com.example.billing
PUSH_VAPID_PRIVATE_KEY=<base64url private key>
PUSH_VAPID_SUBJECT=mailto:push@example.com
```

Register Ada's devices when they sign in, then deliver through the registry. Dead targets prune themselves as providers report them:

```rust
use laravel::container::Inject;
use rupirate::push_notifications::{Push, PushMessage, PushTarget, Subscriptions};

async fn ada_invoice_paid(
    push: Inject<Push>,
    subscriptions: Inject<Subscriptions>,
    android_token: &str,
    iphone_token: &str,
) -> laravel::Result<()> {
    // Registration deduplicates by target identity.
    subscriptions
        .register("ada", PushTarget::fcm(android_token).map_err(|e| e.into_laravel_error())?)
        .map_err(|e| e.into_laravel_error())?;
    subscriptions
        .register("ada", PushTarget::apns(iphone_token).map_err(|e| e.into_laravel_error())?)
        .map_err(|e| e.into_laravel_error())?;

    let message = PushMessage::alert("Invoice paid", "Your invoice is paid.")
        .data("invoice_id", "42")
        .click_action("/invoices/42");

    let outcomes = subscriptions
        .deliver(&push, "ada", &message)
        .await
        .map_err(|e| e.into_laravel_error())?;
    for outcome in &outcomes {
        match &outcome.result {
            Ok(receipt) => println!("{} accepted the message", receipt.provider),
            Err(error) => println!("{} failed: {error}", outcome.provider),
        }
    }
    Ok(())
}
```

In a real application you register each device once, when it signs in or subscribes, not on every send. Registration is idempotent, so the example above is safe to run twice.

Most applications send through notifications instead of calling the service directly. The notification channel section below shows that flow, including queued delivery.

## Messages

Messages live in `src/message.rs`. The same `PushMessage` renders into each provider's payload shape: FCM's `notification` plus `data`, APNs' `aps.alert` plus custom keys, and the JSON a Web Push service worker receives. Fields a provider does not support are dropped for that provider.

### Alert messages

`PushMessage::alert(title, body)` is the common case. Every other field is a builder method:

```rust
use rupirate::push_notifications::{Priority, PushMessage};

fn invoice_message() -> PushMessage {
    PushMessage::alert("Invoice paid", "Your invoice is paid.")
        .data("invoice_id", "42")
        .badge(1)
        .sound("default")
        .priority(Priority::High)
        .ttl_seconds(3600)
        .collapse_id("invoice-42")
        .click_action("/invoices/42")
}
```

| Method | Meaning |
|---|---|
| `title(text)`, `body(text)` | The alert text. An alert needs at least one of them. |
| `data(key, value)` | One custom entry for the app or service worker. At most 32 entries. Provider-reserved keys are refused. |
| `badge(count)` | The app badge count, on iOS and supporting Android launchers. At most 9999. |
| `sound(name)` | A bundled sound file name, or `default`. |
| `ttl_seconds(seconds)` | How long the provider holds the message for an offline device, at most 28 days. `0` means deliver now or drop. |
| `priority(Priority)` | `Low`, `Normal` (the default), or `High`, mapped to each provider's priority or urgency field. |
| `collapse_id(id)` | A newer message with the same id replaces an undelivered older one. At most 64 characters of letters, digits, `-`, and `_`. |
| `image_url(url)` | An `https` image shown with the notification where supported. Web Push service workers receive it in the payload. |
| `click_action(action)` | Where a tap leads: an in-app route or an `https` URL, delivered to the app or service worker as data. |

Data keys must be letters, digits, `_`, `-`, or `.`, at most 128 characters. The reserved names `aps`, `notification`, `data`, `from`, `message_type`, and `collapse_key`, and anything starting with `google` or `gcm`, are refused, because providers would collide with them.

`Priority::High` wakes the device now. Providers throttle abuse of it, so reserve it for messages a person is waiting on, like Ada's payment confirmation. `Priority::Low` may be batched by the operating system.

### Silent messages

A silent message is data-only. No alert is shown, and the app or service worker wakes in the background:

```rust
use rupirate::push_notifications::PushMessage;

fn sync_message() -> PushMessage {
    PushMessage::new()
        .silent(true)
        .data("sync", "invoices")
        .collapse_id("sync-invoices")
}
```

A silent message must not carry a title or body. Validation refuses the combination, so nothing is silently dropped by a provider.

**Note:** Browsers generally require a visible notification for Web Push. Silent Web Push may be throttled or shown as a generic alert by the browser. On APNs, silent messages send with the background push type at priority 5, as Apple requires.

### Message limits

Validation runs before anything is sent, in the drivers and in the notification channel's check hook, so a bad message fails in the code that sent it. Call `message.validate()` yourself to check early:

```rust
use rupirate::push_notifications::{PushError, PushMessage};

fn check(message: &PushMessage) -> Result<(), PushError> {
    message.validate()
}
```

| Limit | Value |
|---|---|
| Title | At most 256 characters (`MAX_TITLE_CHARS`). |
| Body | At most 2048 characters (`MAX_BODY_CHARS`). |
| Data entries | At most 32 (`MAX_DATA_ENTRIES`). |
| Data key | At most 128 characters. |
| Data value | At most 1024 characters (`MAX_DATA_CHARS`). |
| Badge | At most 9999. |
| TTL | At most 28 days. |
| Collapse id | At most 64 characters. |
| FCM payload | At most 4096 bytes, enforced before sending. |
| APNs payload | At most 4096 bytes, enforced before sending. |
| Web Push plaintext | At most 3993 bytes (`MAX_WEBPUSH_PLAINTEXT_BYTES`), so the encrypted body fits. |

Control characters are refused in text fields. An oversized payload fails with `PushError::InvalidMessage` naming the limit, before anything reaches the provider.

## Targets

Targets live in `src/target.rs`. The provider is part of the target, so a message can never go to the wrong service by mixing up token lists:

```rust
use rupirate::push_notifications::{PushError, PushTarget, WebPushSubscription};

fn ada_targets(
    android_token: &str,
    iphone_token: &str,
    subscription_json: &str,
) -> Result<Vec<PushTarget>, PushError> {
    Ok(vec![
        PushTarget::fcm(android_token)?,
        PushTarget::apns(iphone_token)?,
        PushTarget::webpush(WebPushSubscription::from_json(subscription_json)?),
    ])
}
```

`target.provider()` returns the `ProviderKind`: `Fcm`, `Apns`, or `WebPush`. `target.identity()` is a stable provider-plus-fingerprint string, such as `fcm:0123abcdef45`. It is safe to log and to use as a store key, and it is how pruning names the target to remove. `target.validate()` re-checks a target that came from storage or a queued job payload. Drivers call it before every send.

Targets serialize with serde, tagged by provider, so you can store them in a database column or a queued job payload.

### Device tokens

`PushTarget::fcm(token)` and `PushTarget::apns(token)` validate the token's shape on construction: 16 to 4096 printable characters without whitespace or URL-breaking characters. FCM tokens are long opaque strings and APNs tokens are hex. Both pass this check, and the provider remains the authority on whether the token is live.

A device token is a credential of sorts. Anyone holding it can target that device through your provider account. `Debug` output shows only the token's length, error messages never contain it, and `DeviceToken::fingerprint()` gives you a short hash for logs and dedupe keys. Do not log `token.as_str()`.

### Web Push subscriptions

A browser subscription is the JSON `PushSubscription.toJSON()` produces: the push service endpoint plus the subscription's public key and auth secret. Parse it with `WebPushSubscription::from_json`, or build it from parts with `WebPushSubscription::new(endpoint, p256dh, auth)`.

The endpoint is a URL your server POSTs to, which makes it a server-side request forgery vector when it comes from a client. Construction validates it: `https` only, no credentials, and no private, loopback, link-local, or local-name host. The `p256dh` key must be a 65 byte uncompressed P-256 point and the `auth` secret 16 to 64 bytes, both base64url. Redirects are never followed. The full endpoint URL is a capability. Do not log it. `Debug` shows only the origin, with the keys redacted.

**Note:** Hostnames are not resolved by this package. A public name that resolves to a private address is not caught here. Set `PUSH_WEBPUSH_ALLOWED_HOSTS` to the known browser push service suffixes for a stricter policy, as shown under Web Push below.

## Sending Directly

Direct sending lives in `src/push.rs`. Resolve `Push` from the container, or build one by hand as shown under Providers.

### One target

`push.send(target, message)` delivers to one target and returns a `DeliveryReceipt`: the provider, the provider's message id when it returns one, and the target identity.

```rust
use rupirate::push_notifications::{Push, PushError, PushMessage, PushTarget};

async fn send_to_ada(push: &Push, android_token: &str) -> Result<(), PushError> {
    let message = PushMessage::alert("Invoice paid", "Your invoice is paid.")
        .data("invoice_id", "42");
    let receipt = push.send(&PushTarget::fcm(android_token)?, &message).await?;
    println!(
        "{} accepted it as {:?} for {}",
        receipt.provider, receipt.message_id, receipt.target_identity
    );
    Ok(())
}
```

A receipt means the provider accepted the message. Delivery past the provider is best-effort, and a receipt does not mean a human saw it.

A target whose provider has no configured driver is `PushError::ProviderNotConfigured` naming the provider, never a silent skip. `push.configured_providers()` lists the drivers you have and `push.has_provider(kind)` checks one.

### Many targets

`push.send_many(targets, message)` delivers to many targets and returns one `TargetOutcome` per target, in order. One dead token never blocks the rest, and every outcome names its target by identity so you can prune:

```rust
use rupirate::push_notifications::{Push, PushError, PushMessage, PushTarget};

async fn send_to_all(
    push: &Push,
    targets: &[PushTarget],
    message: &PushMessage,
) -> Result<usize, PushError> {
    let outcomes = push.send_many(targets, message).await?;
    let mut delivered = 0;
    for outcome in &outcomes {
        match &outcome.result {
            Ok(_) => delivered += 1,
            Err(error) if outcome.should_prune() => {
                println!("prune {}: {error}", outcome.target_identity);
            }
            Err(error) => println!("{} failed: {error}", outcome.target_identity),
        }
    }
    Ok(delivered)
}
```

The message is validated once before anything is sent, so an invalid message fails the whole call with `PushError::InvalidMessage`. Per-target failures are outcomes, not errors of the whole send.

One send carries at most 1000 targets (`MAX_TARGETS`), and sends are sequential. Providers rate-limit per project, and a bounded, predictable rate beats a burst that earns a quota refusal for the whole batch. Chunk large audiences across queue jobs.

## The Notification Channel

The channel lives in `src/channel.rs`. Add `PushChannel` to a notification with a `#[via(PushChannel)]` method that builds the message, and have the notifiable return its `PushRoute` from `Receives<PushChannel>`. The route carries Ada's targets and her owner id, so dead targets prune after the send:

```rust
use laravel::notification;
use laravel::notification::Receives;
use rupirate::push_notifications::{PushChannel, PushMessage, PushRoute, PushTarget};

pub struct User {
    pub id: u64,
    pub push_targets: Vec<PushTarget>,
}

impl Receives<PushChannel> for User {
    fn route(&self) -> Option<PushRoute> {
        PushRoute::new(self.push_targets.clone())
            .ok()
            .map(|route| route.owner(self.id.to_string()))
    }
}

pub struct InvoicePaid {
    pub invoice_id: u64,
}

#[notification]
impl InvoicePaid {
    #[via(PushChannel)]
    fn push(&self, _user: &User) -> PushMessage {
        PushMessage::alert("Invoice paid", "Your invoice is paid.")
            .data("invoice_id", self.invoice_id.to_string())
            .click_action(format!("/invoices/{}", self.invoice_id))
    }
}

async fn notify_ada(ada: &User) -> laravel::Result<()> {
    notification::to(ada)
        .send(InvoicePaid { invoice_id: 42 })
        .await?;
    Ok(())
}

async fn queue_for_ada(ada: &User) -> laravel::Result<()> {
    notification::to(ada)
        .queue(InvoicePaid { invoice_id: 42 })
        .await?;
    Ok(())
}
```

Sending and queueing work like every other channel. Queued delivery uses the framework channel job, which retries transient failures and gives up on permanent ones. This package's error statuses are mapped for exactly that rule, as the Errors section shows. The message is checked before anything is sent, so a malformed message fails in the code that sent it.

A send counts as delivered when at least one target accepts. When every target fails, a retryable error wins over a permanent one, so the queue retries a batch that might still land. When the route names an owner and a `Subscriptions` registry is registered, dead targets are pruned after the send.

A `PushRoute` needs at least one target and at most 1000. `PushRoute::new` returns an error for an empty list, which the example turns into `None`, meaning no push route for that user. A single target converts into a route with `PushRoute::from(target)`.

## Subscriptions

Subscriptions live in `src/subscriptions.rs`. Register targets per owner when a device signs in or a browser subscribes, and deliver through the registry so dead targets are pruned as providers report them. This is the piece that keeps token lists honest: a target the provider calls gone is removed instead of failing every future send.

```rust
use rupirate::push_notifications::{
    Push, PushError, PushMessage, PushTarget, Subscriptions, WebPushSubscription,
};

async fn ada_devices(
    push: &Push,
    subscriptions: &Subscriptions,
    android_token: &str,
    subscription_json: &str,
) -> Result<(), PushError> {
    subscriptions.register("ada", PushTarget::fcm(android_token)?)?;
    subscriptions.register(
        "ada",
        PushTarget::webpush(WebPushSubscription::from_json(subscription_json)?),
    )?;

    let message = PushMessage::alert("Invoice paid", "Your invoice is paid.")
        .data("invoice_id", "42");
    let outcomes = subscriptions.deliver(push, "ada", &message).await?;
    println!("{} target(s) tried", outcomes.len());

    // On logout, remove one target by identity. On account
    // deletion, remove them all.
    let identity = PushTarget::fcm(android_token)?.identity();
    subscriptions.remove("ada", &identity);
    Ok(())
}
```

Registration deduplicates by target identity, replacing an existing target with the same identity, and caps each owner at 32 targets (`MAX_TARGETS_PER_OWNER`). A person has a handful of devices. A registration endpoint without a cap is a storage and send-amplification hole. The owner id must be 1 to 256 characters without control characters.

An owner with no targets is an empty outcome list, not an error. Not having the app installed is normal. `subscriptions.targets_for(owner)` lists what is registered, `remove(owner, identity)` removes one target and reports whether it existed, `remove_all(owner)` removes every target and returns the count, and `prune(owner, outcomes)` removes the targets a batch of outcomes reported as gone. `deliver` prunes for you.

**Warning:** Stored targets contain device tokens and subscription keys. Treat them as credentials: keep them out of logs, and encrypt them at rest if your threat model asks for it.

### Your own store

The bundled store is in-memory, which suits tests and single-process applications. It is wrong for anything that restarts or scales out. For production, implement `SubscriptionStore` over your database table: owner id, provider, token or subscription JSON, and identity for dedupe. The trait is four methods:

```rust
use std::sync::Arc;

use rupirate::push_notifications::{
    InMemorySubscriptions, PushTarget, Result, SubscriptionStore, Subscriptions,
};

struct BillingStore {
    inner: InMemorySubscriptions,
}

impl SubscriptionStore for BillingStore {
    fn targets_for(&self, owner: &str) -> Vec<PushTarget> {
        self.inner.targets_for(owner)
    }

    fn register(&self, owner: &str, target: PushTarget) -> Result<()> {
        self.inner.register(owner, target)
    }

    fn remove(&self, owner: &str, identity: &str) -> bool {
        self.inner.remove(owner, identity)
    }

    fn remove_all(&self, owner: &str) -> usize {
        self.inner.remove_all(owner)
    }
}

fn registry() -> Subscriptions {
    Subscriptions::with_store(Arc::new(BillingStore {
        inner: InMemorySubscriptions::new(),
    }))
}
```

Replace the inner store with your table access. Register your `Subscriptions` after `PushServiceProvider` to replace the default registry, so the notification channel prunes through your store too.

## Providers

Drivers live in `src/providers/`. Each renders the neutral message into its service's payload, enforces the service's size cap, and maps the answer onto the shared error shape. Endpoints are fixed per provider. There is no configurable URL a typo or an attacker can point at an internal address.

### FCM

The FCM driver in `src/providers/fcm.rs` uses the HTTP v1 API. Authentication is the service-account OAuth2 flow: a short-lived RS256 JWT signed with the service account key is exchanged at Google's fixed token endpoint, and the access token is cached until shortly before it expires.

Configure it with the service account JSON document, or from parts. The JSON document wins when both are set:

```bash
PUSH_FCM_SERVICE_ACCOUNT_JSON={"type":"service_account","project_id":"billing","client_email":"push@billing.iam.gserviceaccount.com","private_key":"-----BEGIN PRIVATE KEY-----\n...\n-----END PRIVATE KEY-----\n"}
```

```bash
PUSH_FCM_PROJECT_ID=billing
PUSH_FCM_CLIENT_EMAIL=push@billing.iam.gserviceaccount.com
PUSH_FCM_PRIVATE_KEY=-----BEGIN PRIVATE KEY-----...
```

The key is parsed at construction, so a malformed credential fails the boot with the setting named, not the first send. The message renders into `notification` plus `data`, with Android priority, TTL, and collapse key, and an APNs section carrying badge and sound for iOS devices reached through FCM. An `UNREGISTERED` answer is `Gone`. Quota and server answers are `Unavailable`, with the provider's retry hint when it sends one.

### APNs

The APNs driver in `src/providers/apns.rs` uses token-based authentication: an ES256 JWT signed with your `.p8` key, cached and refreshed inside Apple's window. It sends over HTTP/2 with its own client, because APNs requires HTTP/2 and the framework HTTP client does not negotiate it.

```bash
PUSH_APNS_PRIVATE_KEY=-----BEGIN PRIVATE KEY-----...
PUSH_APNS_KEY_ID=ABC123DEFG
PUSH_APNS_TEAM_ID=TEAM123456
PUSH_APNS_BUNDLE_ID=com.example.billing
PUSH_APNS_ENVIRONMENT=production
```

The key id and team id are 10 alphanumeric characters each. The bundle id is sent as the APNs topic. Device tokens are environment-specific. A sandbox token sent to production is refused as a bad token, which is why the environment is explicit. Set `PUSH_APNS_ENVIRONMENT=sandbox` for development builds.

The message renders into `aps.alert` with badge and sound, custom data as top-level keys, and `mutable-content` when an image is set, so your notification service extension can fetch it. A 410 answer is `Gone`. An expired provider token is refreshed and the send retried exactly once.

### Web Push

The Web Push driver in `src/providers/webpush.rs` signs VAPID tokens (RFC 8292) and encrypts payloads with the `aes128gcm` content encoding (RFC 8291), so the push service cannot read the message.

Generate one VAPID key pair per application and keep it stable. Browsers bind subscriptions to the public key, so rotating it invalidates every existing subscription:

```rust
use rupirate::push_notifications::{PushError, VapidKeys};

fn generate_keys() -> Result<(String, String), PushError> {
    let keys = VapidKeys::generate()?;
    // Store the private key as a secret. Ship the public key to
    // the browser as the applicationServerKey.
    Ok((keys.private_key().expose().to_owned(), keys.public_key().to_owned()))
}
```

```bash
PUSH_VAPID_PRIVATE_KEY=<the generated private key>
PUSH_VAPID_SUBJECT=mailto:push@example.com
```

The private key may be PKCS#8 PEM or base64url DER. A raw 32-byte scalar from another VAPID tool is refused, because it carries no public key. Generate the pair with `VapidKeys::generate()` or convert the key to PEM. The public key is derived when `PUSH_VAPID_PUBLIC_KEY` is empty, and a set public key must match the private one. Resolve `PushConfig` and call `vapid_public_key()` to get the public key your pages hand to the browser. The subject is a `mailto:` address or `https:` URL the push service can contact about your traffic. Services refuse VAPID tokens without one.

The service worker receives the message as JSON: `title`, `body`, `data`, and the optional fields you set. TTL defaults to 28 days when you do not set one, priority maps to the `urgency` header, and the collapse id maps to the `topic` header.

To accept only the known browser push services, list their host suffixes:

```bash
PUSH_WEBPUSH_ALLOWED_HOSTS=fcm.googleapis.com,push.services.mozilla.com,web.push.apple.com
```

Empty accepts any public `https` host that passes endpoint validation.

### Building drivers by hand

Drivers can be built by hand and handed to `Push::with_provider`, outside an application or with per-tenant credentials. One driver per provider per `Push` service. Adding a second driver for the same provider replaces the first. For multiple Firebase projects or bundle ids, build one `Push` per tenant:

```rust
use std::sync::Arc;
use std::time::Duration;

use rupirate::push_notifications::{ApnsEnvironment, ApnsProvider, FcmProvider, Push, PushError};

fn tenant_push(
    service_account_json: &str,
    apns_key: &str,
) -> Result<Push, PushError> {
    let fcm = FcmProvider::from_service_account_json(service_account_json)?
        .with_timeout(Duration::from_secs(10));
    let apns = ApnsProvider::new(apns_key, "ABC123DEFG", "TEAM123456", "com.example.billing")?
        .with_environment(ApnsEnvironment::Production)
        .with_timeout(Duration::from_secs(10));
    Ok(Push::new()
        .with_provider(Arc::new(fcm))
        .with_provider(Arc::new(apns)))
}
```

`FcmProvider::new(project_id, client_email, private_key_pem)` builds from parts. `WebPushProvider::new(keys, subject)` takes `VapidKeys` from `VapidKeys::generate()` or `VapidKeys::from_parts(private, public)`, and `with_allowed_hosts` sets the endpoint policy. Every driver takes `with_timeout`, clamped to 1 to 60 seconds, and `with_transport` for tests. `PushConfig::push()` builds the whole service from a configuration value, which is what the provider does at boot.

The `PushProvider` trait is public, so you can wrap a driver with metrics or add a service this package does not cover. A driver receives only targets of its own kind. A target of another kind is `PushError::InvalidMessage`.

## Errors

Every failure is a `PushError`, whatever the provider. It lives in `src/error.rs`. Match on it, or convert it with `into_laravel_error()` in a handler.

| Variant | Meaning | What to do |
|---|---|---|
| `Configuration(String)` | A setting or credential is missing or malformed. The message names the setting, never its value. | Fix the configuration. |
| `InvalidMessage(String)` | The message or target failed validation before anything was sent. | Fix the message or target. |
| `ProviderNotConfigured { provider }` | No driver covers the target's provider. | Configure the provider or drop the target. |
| `Authentication { provider, reason }` | The provider rejected the credentials. Nothing was delivered. | Fix the credentials. Retrying as-is will not help. |
| `Gone { provider, reason }` | The token or subscription is dead: the app was uninstalled, the token rotated, the subscription expired. | Prune the target. `should_prune()` is true. |
| `Rejected { provider, reason }` | The provider refused this message permanently. | Fix the message. Retrying it will not help. |
| `Unavailable { provider, reason, retry_after_seconds }` | The provider is rate-limiting or temporarily unavailable. | Retry later, after the hint when one is sent. `is_retryable()` is true. |
| `Transport { provider }` | The request never reached the provider, or its answer could not be read. The message may or may not have been accepted. | Retry later if a duplicate is acceptable. `is_retryable()` is true. |

Helpers: `error.is_retryable()`, `error.should_prune()`, and `error.provider()` for the provider an error belongs to, when it has one.

`error.status()` maps an error to an HTTP status for handlers and the notification queue. Permanent failures map to 422, configuration problems to 503, and unavailable providers to 429 when a retry hint was sent and 503 otherwise. The framework's queued channel delivery retries unless the error carries a 4xx status other than 408, 409, or 429, so the mapping is what makes queued push retry transient failures and give up on permanent ones.

Error text never contains credentials, device tokens, subscription keys, or payload text. Provider response bodies are reduced to their documented reason codes before they reach an error, and secrets are scrubbed from any text that is kept. `Secret` wraps credentials so `Debug` and `Display` print `[redacted]` and the value is reachable only through `expose()`, which makes every use greppable.

Handling an outcome in application code:

```rust
use rupirate::push_notifications::PushError;

fn handle(error: &PushError) {
    if error.should_prune() {
        println!("prune the target");
    } else if error.is_retryable() {
        println!("retry later: {error}");
    } else {
        println!("fix and resend: {error}");
    }
}
```

## Testing

Two fakes cover the two seams. `PushProviderFake` replaces a whole driver in application tests. It accepts every message and records what it was asked to send:

```rust
use std::sync::Arc;

use rupirate::push_notifications::{
    ProviderKind, Push, PushError, PushMessage, PushProviderFake, PushTarget,
};

async fn test_send() -> Result<(), PushError> {
    let fake = Arc::new(PushProviderFake::new(ProviderKind::Fcm));
    let push = Push::new().with_provider(fake.clone());

    let message = PushMessage::alert("Invoice paid", "Your invoice is paid.")
        .data("invoice_id", "42");
    push.send(&PushTarget::fcm("ada-android-registration-token")?, &message)
        .await?;

    let sent = fake.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.title_text(), Some("Invoice paid"));
    Ok(())
}
```

`fake.fail_with(error)` makes every send fail with that error. Use a `Gone` error to test pruning and an `Unavailable` error to test retry handling.

`PushFake` replaces the transport under a real driver, so payload rendering, signing, and error mapping run for real against queued answers:

```rust
use std::sync::Arc;

use rupirate::push_notifications::{ApnsProvider, PushError, PushFake};

fn apns_with_fake(apns_key: &str) -> Result<(ApnsProvider, Arc<PushFake>), PushError> {
    let fake = Arc::new(PushFake::new());
    fake.queue_json(410, r#"{"reason":"Unregistered"}"#);
    let driver = ApnsProvider::new(apns_key, "ABC123DEFG", "TEAM123456", "com.example.billing")?
        .with_transport(fake.clone());
    Ok((driver, fake))
}
```

`fake.queue(answer)` queues a full `ProviderAnswer`, `queue_json(status, json)` queues a JSON body, and `queue_with_headers` adds headers such as a retry hint. After the send, `fake.sent()` returns the `ProviderCall` values the driver made, with the URL, headers, and body, and `fake.sent_count()` counts them. Provider calls carry credentials in their headers. Assert on them in tests, and never log them.

## Configuration

Configuration lives in `src/config.rs`. The provider discovers the `PushConfig` section from the environment. The section holds credentials and has no `Debug` implementation, so it cannot leak into a log line by accident.

| Env var | Default | Effect |
|---|---|---|
| `PUSH_FCM_SERVICE_ACCOUNT_JSON` | _(empty)_ | The FCM service account JSON document. When set, the driver is configured from it and the parts below are ignored. |
| `PUSH_FCM_PROJECT_ID` | _(empty)_ | The Firebase project id, when configuring FCM from parts. |
| `PUSH_FCM_CLIENT_EMAIL` | _(empty)_ | The service account client email, from parts. |
| `PUSH_FCM_PRIVATE_KEY` | _(empty)_ | The service account private key PEM, from parts. |
| `PUSH_APNS_PRIVATE_KEY` | _(empty)_ | The APNs `.p8` private key contents. |
| `PUSH_APNS_KEY_ID` | _(empty)_ | The APNs key id, 10 alphanumeric characters. |
| `PUSH_APNS_TEAM_ID` | _(empty)_ | The Apple team id, 10 alphanumeric characters. |
| `PUSH_APNS_BUNDLE_ID` | _(empty)_ | The app bundle id, sent as the APNs topic. |
| `PUSH_APNS_ENVIRONMENT` | `production` | `production` or `sandbox`. |
| `PUSH_VAPID_PRIVATE_KEY` | _(empty)_ | The VAPID private key: PKCS#8 PEM or base64url DER. |
| `PUSH_VAPID_PUBLIC_KEY` | _(empty)_ | The VAPID public key browsers subscribe with. Derived from the private key when empty. When set, it must match. |
| `PUSH_VAPID_SUBJECT` | _(empty)_ | The VAPID subject: a `mailto:` address or `https:` URL. Required with the private key. |
| `PUSH_WEBPUSH_ALLOWED_HOSTS` | _(empty)_ | Comma-separated allowed Web Push endpoint host suffixes. Empty accepts any public `https` host. |
| `PUSH_TIMEOUT_SECONDS` | `10` | How long one provider call may take, in seconds. Clamped to 1 to 60. |

Every provider is optional. A provider with some settings set and the rest missing is half-configured and fails the boot with the missing setting named. FCM counts as configured when the JSON document is set, or when any of its three parts is set. APNs counts as configured when any of its four settings is set. Web Push counts as configured when the private key or the subject is set, and then both are required.

## API Reference

### Push

`Push` lives in `src/push.rs`.

| Method | What it does |
|---|---|
| `Push::new()` | A service with no drivers yet. |
| `with_provider(driver)` | Add a driver. One per provider. A second for the same provider replaces the first. |
| `configured_providers()` | The `ProviderKind` values with drivers, sorted by name. |
| `has_provider(kind)` | Whether a driver is configured for a provider. |
| `send(target, message)` | Send to one target. Returns a `DeliveryReceipt`. |
| `send_many(targets, message)` | Send to at most 1000 targets, in order. Returns one `TargetOutcome` per target. |

`ProviderKind` is `Fcm`, `Apns`, or `WebPush`. `kind.name()` returns `fcm`, `apns`, or `webpush`, and `ProviderKind::parse(name)` reads a name back, case-insensitively, with `firebase`, `apple`, `web-push`, and `web_push` accepted as aliases.

### PushMessage

`PushMessage` lives in `src/message.rs`. Build with `alert(title, body)` or `new()`, then the builder methods in the table under Messages. Read back with `title_text()`, `body_text()`, `data_entries()`, `badge_count()`, `sound_name()`, `ttl()`, `priority_value()`, `collapse_key()`, `is_silent()`, `image()`, and `action()`. `validate()` checks the message against the package limits. Messages serialize with serde, so a queued job can carry one.

### Targets and routes

| Type | What it is |
|---|---|
| `PushTarget::fcm(token)` / `PushTarget::apns(token)` | A device-token target, validated on construction. |
| `PushTarget::webpush(subscription)` | A browser subscription target. |
| `DeviceToken` | A validated token. `as_str()` for storage, `fingerprint()` for logs. |
| `WebPushSubscription` | `new(endpoint, p256dh, auth)`, `from_json(json)`, `validate()`, `endpoint()`, `origin()`, `host()`, `p256dh()`, `auth()`, `fingerprint()`. |
| `PushRoute` | The targets a notifiable receives push on, with an optional owner id for pruning. |
| `Subscriptions` | `register`, `targets_for`, `remove`, `remove_all`, `prune`, `deliver`. |
| `DeliveryReceipt` | Provider, optional message id, and target identity for an accepted message. |
| `TargetOutcome` | Target identity, provider, and the receipt or error for one target of a batch. |

## Limitations

- Sends are sequential per batch and capped at 1000 targets. Chunk large audiences across queue jobs.
- The bundled subscription store is in-memory. Implement `SubscriptionStore` over your database for production.
- There are no FCM topic or condition sends, no APNs Live Activities or VoIP pushes, and no provider-side scheduling.
- Delivery past the provider is best-effort, and push has no exactly-once guarantee. A `Transport` error means the message may or may not have been accepted, so a retry can duplicate it.
- Web Push endpoint hostnames are not resolved by this package. A public name that resolves to a private address is not caught. Use `PUSH_WEBPUSH_ALLOWED_HOSTS` for a stricter policy.
- One driver per provider per `Push` service. For multiple Firebase projects or bundle ids, build one `Push` per tenant.
- Silent Web Push may be throttled or shown as a generic alert by the browser, because browsers generally require a visible notification.
- The drivers are tested against fake transports with provider-shaped answers, including signing and payload encryption. They have not been run against live FCM, APNs, or browser push services with real credentials.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-push-notifications/LICENSE).
