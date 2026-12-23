# rupirate-webhook

- [Introduction](#introduction)
- [Installation](#installation)
- [Features](#features)
- [Getting Started](#getting-started)
- [Sending Webhooks](#sending-webhooks)
  - [Events and Headers](#events-and-headers)
  - [Per-Tenant Secrets](#per-tenant-secrets)
  - [Raw Payloads](#raw-payloads)
- [Signing and Verification](#signing-and-verification)
- [Retries and Timeouts](#retries-and-timeouts)
- [Destination Policy](#destination-policy)
- [Delivery Log](#delivery-log)
- [Receiving Webhooks](#receiving-webhooks)
  - [Processors](#processors)
  - [Secret Rotation](#secret-rotation)
  - [Your Own Endpoint](#your-own-endpoint)
  - [Deduplication and Retries](#deduplication-and-retries)
  - [Deferred Processing](#deferred-processing)
  - [Storage](#storage)
  - [Custom Validators and Signers](#custom-validators-and-signers)
- [Testing](#testing)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Shared](#shared)
  - [Send](#send)
  - [Receive](#receive)
- [Migrating from webhook-client / webhook-server](#migrating-from-webhook-client--webhook-server)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-webhook` sends and receives signed webhooks. Sending and receiving are two directions of one protocol pair, so they live in one package with one signing scheme, one `SigningSecret` type, and one `WebhookError` type: the receiver verifies exactly what the sender signs, and an application that does both registers one provider and sets one secret.

The running example in this guide is an orders application that tells a customer's system when an order is paid, and receives `order.paid` deliveries from a partner system. The same shape fits any event your application publishes or consumes.

- `send::Webhooks` is the send entry point. It holds the defaults and sends `send::WebhookCall`s.
- `send::HmacSigner` signs each attempt; `receive::HmacValidator` verifies the same scheme in constant time, with rotation and replay tolerance.
- `send::DestinationPolicy` decides which destinations are allowed at all; `send::RetryPolicy` bounds attempts and waits; `send::DeliveryLog` records what happened, without payloads or secrets.
- `receive::WebhookReceiver` is the receive entry point. The order of its checks is fixed: payload cap, signature, JSON, store, process.
- `receive::StoredWebhook` is one verified delivery, kept before it is processed; `receive::Processors` maps event names to the code that handles them; `receive::WebhookStore` is where deliveries and deduplication live.

```mermaid
flowchart LR
    A[Your app] -->|send: sign, retry, log| B[Receiver endpoint]
    B -->|verify, store, deduplicate| C[Your processor]
    D[Partner system] -->|POST /webhooks| E[WebhookReceiver]
    E -->|verify, store, deduplicate| C
```

Stripe and Paddle deliveries are not this package's job. `rupirate-cashier` verifies those provider schemes itself; this package is the generic pair.

> **Migration (signing scheme v2):** the signed message is now the domain separator `rupirate-webhook/v2` followed by the timestamp, delivery id, event, and raw payload, each length-prefixed with its length as a big-endian `u64`, HMAC-SHA256 hex in the same `t=<unix>,v1=<hex>` header. The old dotted `<timestamp>.<id>.<event>.<payload>` construction no longer verifies, so senders and receivers must upgrade together; a mixed fleet will reject each other's deliveries with a generic 400.

Examples use the facade paths (`rupirate::webhook::`). If you installed the crate directly, swap the prefix for `rupirate_webhook::` and every example works unchanged.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need). The `webhook` feature enables both directions plus the Laravel Rust integration:

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["webhook"] }
```

```bash
# Or with cargo:
cargo add rupirate --features webhook
```

Examples use the facade paths (`rupirate::webhook::`). If you installed the crate directly, use `rupirate_webhook::` instead, with `send::` / `receive::` for direction types and shared types (`SigningSecret`, `SigningSecrets`, `WebhookError`, the header and cap constants) at the root.

Or install the crate directly. Both directions compile by default, with no framework:

```toml
[dependencies]
rupirate-webhook = "0.2.0"
```

Register the provider in `src/app.rs`:

```rust
use laravel::Application;
use rupirate::webhook::WebhookServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(WebhookServiceProvider);
});
```

The provider discovers the `WEBHOOK_*` configuration and registers whichever directions are enabled: one `Webhooks` service and one `WebhookReceiver` for injection, plus the endpoint at `POST /webhooks` (or your `WEBHOOK_RECEIVE_PATH`). The route has no middleware group, so no CSRF token or session is involved, and it is throttled at 120 requests a minute per client network (IPv4 address, IPv6 /64). A set-but-invalid secret or policy fails the boot with a clear message. No migration is needed.

## Features

| Feature | Default | What it adds |
|---|---|---|
| `send` | yes | `send::Webhooks`, signing, retries, destination policy, delivery log |
| `receive` | yes | `receive::WebhookReceiver`, verification, store-then-process, processors |
| `laravel` | no | `WebhookServiceProvider`, `WEBHOOK_*` env configuration, the throttled endpoint, `receive_request`, and the framework HTTP sender |

Framework integration is never a default feature. Without `laravel` the core still works framework-free: send through your own `send::Sender` (set with `Webhooks::sender`; with no sender set, sending fails closed rather than pretending to deliver), and receive by handing `receive::RawDelivery` bytes to `WebhookReceiver::receive`. With neither direction enabled, only the shared core compiles: the scheme constants, `SigningSecret`/`SigningSecrets`, and `WebhookError`; a provider registered in that shape boots as a no-op.

```toml
# Receive only, framework-free:
rupirate-webhook = { version = "0.2.0", default-features = false, features = ["receive"] }
# Both directions in Laravel Rust (what the facade's `webhook` feature enables):
rupirate-webhook = { version = "0.2.0", features = ["laravel"] }
```

## Getting Started

The configuration lives in `src/config.rs`. Set the shared signing secret in `.env`:

```text
WEBHOOK_SECRET=replace-with-at-least-16-random-bytes
```

Use at least 16 bytes of random secret, the same secret on both sides. Shorter secrets are refused, because a captured signature can be brute-forced offline against a weak secret. With no secret set, sends must carry a per-call secret and the receive endpoint fails closed: every delivery gets a 500 and nothing is accepted unverified.

Inject `Webhooks` where you send, and send the first call:

```rust
use laravel::container::Inject;
use rupirate::webhook::send::{WebhookCall, Webhooks};
use serde_json::json;

pub async fn order_paid(webhooks: Inject<Webhooks>) -> laravel::Result<()> {
    let report = webhooks
        .send(
            WebhookCall::new("https://hooks.example.com/orders", &json!({ "id": 42 }))?
                .event("order.paid"),
        )
        .await?;
    Ok(())
}
```

The receiver gets a JSON POST with `x-webhook-signature`, `x-webhook-id`, and `x-webhook-event` headers. The report carries the delivery id, the attempt count, and the status that delivered.

**Warning:** `send` waits between attempts. With the default backoff that can be minutes, so send from a queued job, not a request handler.

Register a processor on the injected receiver during application boot:

```rust
receiver.processors().on("order.paid", |webhook| async move {
    let payload = webhook.json().unwrap_or_default();
    // Mark the order paid, idempotently.
    Ok(())
});
```

Point the sender at `POST /webhooks`. A verified delivery is stored, processed, and answered 200. The event name comes from the `x-webhook-event` header, or from the payload's `type` or `event` field. The delivery id comes from `x-webhook-id`, or the payload's `id` field, or is derived from the signature.

## Sending Webhooks

The call builder lives in `src/send/call.rs` and the sender in `src/send/webhooks.rs`. A payload is serialized once when the call is built, and those exact bytes are signed and sent on every attempt.

### Events and Headers

```rust
let call = WebhookCall::new(url, &payload)?
    .event("order.paid")
    .header("x-tenant", "acme");
```

The event name travels as `x-webhook-event` and is 1 to 128 characters of letters, digits, dot, underscore, dash, or colon. Custom headers are capped at 32 per call. Values must be visible ASCII or spaces, and the headers the package sets itself (signature, id, event, content type, content length, host) cannot be overridden, so a call cannot forge its own signature header.

### Per-Tenant Secrets

```rust
use rupirate::webhook::SigningSecret;

let call = WebhookCall::new(tenant.webhook_url, &payload)?
    .event("order.paid")
    .secret(SigningSecret::new(tenant.webhook_secret)?);
```

A per-call secret replaces the configured default for that call. This is how each tenant endpoint gets its own secret, so one tenant cannot forge another tenant's webhooks. A call with no secret anywhere is refused. Unsigned webhooks are never sent.

`SigningSecret` redacts itself in `Debug` output, and errors never contain the secret, the payload, or the destination URL beyond its host. The same secret type configures the receiver, and `Webhooks::secrets` takes a whole rotation set (`SigningSecrets`), signing with its current secret, so one set configures both directions.

### Raw Payloads

```rust
let call = WebhookCall::raw(url, payload_bytes).event("order.paid");
```

Use `raw` when you already hold the exact bytes to sign. They are sent as `application/json`. Empty payloads and payloads over the configured cap (256 KiB by default, 1 MiB at most) are refused before anything is sent.

You may also set the delivery id yourself with `.id("...")` when your own system already has one (8 to 128 visible ASCII characters). Retries keep the id either way, so the receiver can deduplicate.

## Signing and Verification

The one scheme lives in `src/scheme.rs`; the signer is in `src/send/signer.rs` and the validator in `src/receive/validator.rs`. Each attempt carries a fresh signature:

```text
x-webhook-signature: t=1700000000,v1=<hex hmac-sha256>
```

The signed message is the domain separator `rupirate-webhook/v2` followed by the timestamp (as its decimal text), delivery id, event (empty when the call has none), and raw payload bytes, each prefixed with its length as a big-endian `u64`, so the id and event headers are bound to the signature and cannot be swapped or re-split on a captured delivery to defeat deduplication or reroute processing. The MAC is HMAC-SHA256, hex encoded, verified in constant time. Senders and receivers must upgrade together: signatures in the old dotted `<timestamp>.<id>.<event>.<payload>` construction no longer verify. The fresh timestamp per attempt means a retry never replays a stale signature, while the stable `x-webhook-id` lets the receiver drop duplicates. The timestamp must be within `WEBHOOK_RECEIVE_TOLERANCE_SECONDS` of the receiver's clock (300 by default), so a captured delivery cannot be replayed later. Malformed headers, stale timestamps, and wrong secrets all answer the same generic 400, so a forger cannot tell which check failed. Nothing is stored or processed for a delivery that fails verification.

The header format (`t=<unix>,v1=<hex>`) is unchanged, but the signed bytes are not: the v2 length-prefixed construction replaces the dotted construction of `rupirate-webhook` 0.1.x and the old `rupirate-webhook-server` / `rupirate-webhook-client` pair, and old signatures no longer verify. Upgrade senders and receivers together; there is no mixed-version interop for the default scheme.

Both directions share one payload-cap vocabulary: `DEFAULT_MAX_PAYLOAD_BYTES` is 256 KiB and `HARD_MAX_PAYLOAD_BYTES` is a unified 1 MiB, whatever the configuration says. (The old sender already capped at 1 MiB while the old receiver allowed 5 MiB; the unified cap is the sender's, so no payload this package's sender could produce is affected. Receivers that accepted 1-5 MiB payloads from other senders must now refuse them.) The built-in route sets the framework body limit to the configured cap, so an oversized body is refused while it is read, not after it is buffered. Payloads must be valid JSON unless you turn `WEBHOOK_RECEIVE_REQUIRE_JSON` off for a sender that posts another format you parse yourself.

## Retries and Timeouts

The policy lives in `src/send/retry.rs`. The default is 5 attempts with waits of 10, 20, 40, and 80 seconds:

```rust
use std::time::Duration;
use rupirate::webhook::send::RetryPolicy;

let call = WebhookCall::new(url, &payload)?.retry(
    RetryPolicy::new()
        .max_attempts(3)
        .base_delay(Duration::from_secs(5))
        .max_delay(Duration::from_secs(300)),
);
```

Timeouts, rate limits (429), and server errors (5xx) retry, as do connection failures. Other client errors and redirects do not, because resending the same bytes gets the same answer. A receiver's `Retry-After` header (delta-seconds form) is honored up to the policy's max delay, never beyond it, so a hostile receiver cannot park your job.

Attempts are capped at 10 and the max delay at one hour, whatever the configuration says. The per-attempt timeout defaults to 10 seconds and is capped at 120; set it per call with `.timeout(...)` or for every call in configuration.

After the last attempt, `send` returns `WebhookError::DeliveryFailed` with the attempt count, the last status, and the destination host. `error.is_retryable()` tells you whether queueing the whole call again later could succeed.

## Destination Policy

The policy lives in `src/send/destination.rs`. By default a destination must be HTTPS and public:

- Private, loopback, link-local, multicast, unspecified, and reserved IP literals are refused, including IPv4-mapped IPv6 forms such as `::ffff:127.0.0.1` and the cloud metadata address `169.254.169.254`.
- `localhost`, `*.localhost`, `*.local`, `*.internal`, `*.home.arpa`, and single-label intranet names are refused. NAT64, 6to4, and Teredo forms are judged by the IPv4 address they embed, and multicast, broadcast, documentation, and reserved addresses are refused even with `allow_private`.
- URLs with embedded credentials or a fragment are refused.
- Redirects are never followed. A 3xx is reported as the attempt's status, so a public URL cannot bounce a signed payload to an internal address.

This is the SSRF boundary for user-supplied webhook URLs: a tenant who can register a URL cannot point your server at its own internal services.

For a local development receiver, opt in explicitly:

```rust
use rupirate::webhook::send::DestinationPolicy;

let call = WebhookCall::new("http://127.0.0.1:9000/hook", &payload)?
    .destination_policy(DestinationPolicy::new().allow_http().allow_private());
```

**Warning:** Never enable `allow_private` for user-supplied URLs. It exists for destinations your own code chooses.

One limit is honest: a public hostname that resolves to a private address (DNS rebinding) is not caught, because the framework HTTP client resolves names itself and offers no way to pin the checked address. Run egress controls if that threat is in scope.

## Delivery Log

The log lives in `src/send/delivery.rs`. Every attempt records the delivery id, event, destination host, attempt number, status, and finish time. It never records the payload, the secret, or the URL beyond the host, so it is safe to show in an admin page:

```rust
for record in webhooks.log().recent(50) {
    // record.id, record.event, record.host, record.attempt,
    // record.status, record.delivered, record.finished_at
}
```

The default log is in memory and bounded (`WEBHOOK_SEND_LOG_CAPACITY`, 1000 by default, 100000 at most): when it fills, the oldest records drop, so growth is capped by construction. For a durable log, implement `DeliveryLog` over your database and pass it to `Webhooks::delivery_log`. Prune the in-memory log by time with `prune_before`.

## Receiving Webhooks

The receiver lives in `src/receive/receiver.rs`. Senders POST to one endpoint; the package verifies the signature, stores the delivery, deduplicates retries, and runs your processor for the event, in that order.

### Processors

The registry lives in `src/receive/processor.rs`. Register one processor per event, plus a fallback for everything else:

```rust
receiver.processors().on("order.paid", |webhook| async move { Ok(()) });
receiver.processors().on_any(|webhook| async move { Ok(()) });
```

A delivery whose event has no processor, and no fallback, stays stored and pending. It is never silently marked processed: register a processor later and drain with `process_pending`, or prune it. The endpoint still answers 200, because the delivery was received and verified.

Return `Err` from a processor to mark the delivery failed. The endpoint answers 500, and the sender's retry reprocesses the delivery. The error text is truncated, stripped of control characters, and stored for inspection; it is never sent back to the sender.

For a processor with its own state, implement `WebhookProcessor` and register it with `on_processor`.

**Warning:** Processors must be idempotent. Deduplication drops known retries, but a crash between processing and recording can still deliver twice, as with any webhook receiver.

Inline processing is bounded by `WEBHOOK_RECEIVE_PROCESS_TIMEOUT_SECONDS` (25 by default, 120 at most). A processor that runs past it is aborted, marked failed, and the sender is told to retry, so a slow processor never blocks the response unboundedly and never applies its side effects after being declared failed.

### Secret Rotation

To rotate the secret, set the new one as current and the old one as previous:

```text
WEBHOOK_SECRET=replace-with-the-new-secret
WEBHOOK_PREVIOUS_SECRET=replace-with-the-old-secret
```

Deliveries signed with either secret verify; the send side signs with the current one. Once every sender uses the new secret, remove the previous one. Secrets shorter than 16 bytes are refused at boot, because a captured signature can be brute-forced offline against a weak secret.

### Your Own Endpoint

The request-based helper lives on `WebhookReceiver` (with the `laravel` feature). When you mount your own route instead of the built-in endpoint, hand the framework request over and the receiver reads the exact raw body and the signature, id, and event headers itself:

```rust
use laravel::container::Inject;
use laravel::http::{Request, Response};
use rupirate::webhook::receive::WebhookReceiver;

pub async fn receive_webhook(
    receiver: Inject<WebhookReceiver>,
    mut request: Request,
) -> laravel::Result<Response> {
    receiver.receive_request(&mut request).await.map_err(|error| {
        laravel::abort_with(error.http_status(), error.public_message())
    })?;
    Ok(Response::new("Received"))
}
```

`receive_request` runs the usual order (cap, verify, store, deduplicate, process) and reads the signature from the header your validator names, so a custom validator's header works without extra wiring. The signature is checked over the exact bytes the sender sent, never over a re-serialized body. In a handler the framework has already read the body; in middleware the helper reads it first, under the route's body limit. A missing or malformed signature header is the same generic 400 as a wrong secret. A multipart body is refused: the framework does not keep multipart bodies as raw bytes, and a signed webhook body is not multipart. Because the framework reads the body before a handler runs, a body over the route limit or malformed for its content type is refused by the framework before verification; the bytes that reach verification are still the exact bytes sent, and the receiver's own payload cap still applies after extraction.

`RawDelivery::from_request(&mut request, signature_header)` builds the delivery without receiving it, for a route that inspects or forwards deliveries itself. The byte form stays public for deliveries you already hold as bytes, from a queue or a test: build a `RawDelivery { payload, signature, id, event }` and call `receiver.receive(delivery)`; that form needs no framework at all. When you must get the bytes out of a framework request yourself, `request.content()` returns the exact raw body once the framework has read it (in a handler it has; in middleware, call `request.load_input().await` first). The consuming escape hatch is `into_http()`, which unwraps the framework request into an `http::Request` whose body replays the exact bytes for a non-multipart delivery:

```rust
let http_request = request.into_http();
let signature = http_request
    .headers()
    .get("x-webhook-signature")
    .and_then(|value| value.to_str().ok())
    .map(str::to_owned);
let payload = laravel::axum::body::to_bytes(http_request.into_body(), 1024 * 1024)
    .await
    .map_err(|_| laravel::abort_with(400, "the webhook body could not be read"))?;
receiver
    .receive(RawDelivery { payload: payload.to_vec(), signature, id: None, event: None })
    .await
    .map_err(|error| laravel::abort_with(error.http_status(), error.public_message()))?;
```

You do not need that path for a normal endpoint: `receive_request` does the same extraction without consuming the request. Stripe and Paddle deliveries belong to [rupirate-cashier](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-cashier/DOCUMENTATION.md#webhooks), which verifies those provider schemes itself.

### Deduplication and Retries

The store lives in `src/receive/stored.rs`. A verified delivery is stored before it is processed, keyed by its delivery id:

| Situation | Answer | Processing |
|---|---|---|
| New delivery, processor succeeds | 200 | Runs once |
| Duplicate of a processed delivery | 200 | Does not run again |
| Duplicate while processing (within the lease) | 200 | Does not run again |
| Processor fails or times out | 500 | Sender retry reprocesses |
| Bad or stale signature | 400 | Nothing stored |
| Payload over the cap | 413 | Nothing stored |
| No secret configured | 500 | Nothing stored |

When the sender sends no id, the deduplication key is derived from the signature itself, so an exact replay still deduplicates. A delivery stuck in processing past its five-minute lease may be reprocessed by a duplicate, so a crashed processor cannot wedge it forever. The receiver accepts delivery ids of 4 to 128 visible ASCII characters, so other senders' short ids keep working; this package's sender requires 8 for its own calls, matching its generated ids.

### Deferred Processing

Set `WEBHOOK_RECEIVE_PROCESS_MODE=deferred` when processing is slow or bursty. The endpoint verifies, stores, and answers 200 at once; your application drains pending deliveries from a queued job or the scheduler:

```rust
let done = receiver.process_pending(100).await;
```

Pending and failed deliveries drain oldest first. The response never waits on processing in this mode, and a sender retry of a stored delivery is a duplicate, not a second copy.

### Storage

The default store is in memory and bounded (`WEBHOOK_RECEIVE_STORE_CAPACITY`, 10000 by default). When it fills, processed deliveries are evicted oldest-first; if everything stored is still unprocessed, new deliveries are refused with a 500 so the sender retries, rather than silently dropping work. Growth is capped by construction.

Prune processed deliveries on a schedule so deduplication memory covers your senders' retry window and no more. The in-memory store is per-process: a restart forgets deduplication, and two servers do not share it.

For durable storage, implement `WebhookStore` over your database and pass it to `WebhookReceiver::store`. The `store` operation must be atomic per delivery id when deliveries arrive concurrently; a unique index on the id is the usual way. The `claim` operation must also be atomic (a conditional update that only succeeds from pending, failed, or lease-expired processing), or two concurrent retries can process the same delivery twice. The in-memory store caps capacity at 100000 deliveries; worst-case memory is roughly the capacity times the payload cap, so size both together.

### Custom Validators and Signers

For a sender with its own scheme, implement `SignatureValidator` and pass it to `WebhookReceiver::validator`. The trait names the header and verifies the delivery, returning a deduplication key on success. Unless your scheme signs the id and event headers and you return `true` from `trusts_delivery_headers`, those headers are ignored and the id and event come from the signed payload, so a captured delivery cannot be rerouted by swapping headers.

One alternative ships in the box. `PayloadOnlyValidator` verifies a hex HMAC-SHA256 of the raw payload in a `signature` header, for senders that sign the payload alone with no timestamp:

```rust
use std::sync::Arc;
use rupirate::webhook::receive::{PayloadOnlyValidator, WebhookReceiver};

let receiver = WebhookReceiver::new(secrets.clone())
    .validator(Arc::new(PayloadOnlyValidator::new(secrets)));
```

**Warning:** A payload-only signature has no timestamp, so a captured delivery can be replayed until deduplication forgets it. Prefer the default validator for senders you control.

For a receiver that expects a different signing scheme, implement the `Signer` trait and pass it to `Webhooks::signer`. The trait decides the header name and value; everything else about delivery stays the same.

To receive from several senders with different secrets, turn the built-in route off (`WEBHOOK_RECEIVE_ROUTE_ENABLED=false`) and mount your own routes, each calling its own receiver with `receive_request` (see [Your Own Endpoint](#your-own-endpoint)).

## Testing

The fake lives in `src/send/sender.rs`. `WebhookFake` records attempts and answers with queued outcomes:

```rust
use std::sync::Arc;
use rupirate::webhook::send::{AttemptOutcome, WebhookCall, WebhookFake, Webhooks};
use rupirate::webhook::SigningSecret;

let fake = Arc::new(WebhookFake::new());
fake.queue([AttemptOutcome::status(500), AttemptOutcome::status(200)]);
let webhooks = Webhooks::new()
    .secret(SigningSecret::new("whsec_test_secret_123456")?)
    .sender(fake.clone());

let report = webhooks.send(call).await?;
assert_eq!(report.attempts, 2);
assert_eq!(fake.sent_count(), 2);
```

With nothing queued, every attempt delivers with 200. Deliveries through the default sender also go through the framework HTTP client, so `client::fake()` intercepts them in application tests. A captured attempt converts straight into a `RawDelivery` (payload plus the signature, id, and event headers), which is how the package's own send-to-receive interop test proves the two directions agree.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `WEBHOOK_SECRET` | _(empty)_ | Shared signing secret: sends sign with it, the endpoint verifies with it |
| `WEBHOOK_PREVIOUS_SECRET` | _(empty)_ | Previous secret, accepted by the receiver during rotation |
| `WEBHOOK_SEND_MAX_ATTEMPTS` | `5` | Attempts per delivery, 1 to 10 |
| `WEBHOOK_SEND_BASE_DELAY_SECONDS` | `10` | First wait between attempts; each next wait doubles |
| `WEBHOOK_SEND_MAX_DELAY_SECONDS` | `900` | Longest wait between attempts |
| `WEBHOOK_SEND_TIMEOUT_SECONDS` | `10` | Per-attempt timeout, 1 to 120 |
| `WEBHOOK_SEND_MAX_PAYLOAD_BYTES` | `262144` | Largest payload sent, in bytes (1 MiB hard cap) |
| `WEBHOOK_SEND_LOG_CAPACITY` | `1000` | Records the in-memory delivery log keeps |
| `WEBHOOK_SEND_ALLOW_HTTP` | `false` | Allow plain HTTP destinations (local development) |
| `WEBHOOK_SEND_ALLOW_PRIVATE` | `false` | Allow private and loopback destinations (never for user-supplied URLs) |
| `WEBHOOK_RECEIVE_TOLERANCE_SECONDS` | `300` | How far a delivery timestamp may be from now |
| `WEBHOOK_RECEIVE_MAX_PAYLOAD_BYTES` | `262144` | Largest payload accepted, in bytes (1 MiB hard cap) |
| `WEBHOOK_RECEIVE_PATH` | `/webhooks` | Path the endpoint is registered on |
| `WEBHOOK_RECEIVE_ROUTE_ENABLED` | `true` | Register the endpoint; off to mount your own route |
| `WEBHOOK_RECEIVE_PROCESS_MODE` | `inline` | `inline` processes before answering; `deferred` stores and answers at once |
| `WEBHOOK_RECEIVE_PROCESS_TIMEOUT_SECONDS` | `25` | How long inline processing may run, 1 to 120 |
| `WEBHOOK_RECEIVE_STORE_CAPACITY` | `10000` | Deliveries the in-memory store keeps |
| `WEBHOOK_RECEIVE_REQUIRE_JSON` | `true` | Require valid JSON payloads |

Every default can also be set in code: on `Webhooks` (`secret`, `secrets`, `retry`, `timeout`, `max_payload_bytes`, `destination_policy`, `signer`, `sender`, `delivery_log`, `log_capacity`) and on `WebhookReceiver` (`validator`, `store`, `store_capacity`, `max_payload_bytes`, `require_json`, `mode`, `process_timeout`).

## API Reference

### Shared

| Type | What it does |
|---|---|
| `SigningSecret::new(secret)` | One signing secret, at least 16 bytes. Redacted in `Debug` output. |
| `SigningSecrets` | A rotation set: `single(secret)`, `with(previous)`, `current()`. |
| `WebhookError` | One error type for both directions: `http_status()`, `public_message()`, `is_retryable()`. |
| `SIGNATURE_HEADER` / `ID_HEADER` / `EVENT_HEADER` | `x-webhook-signature`, `x-webhook-id`, `x-webhook-event`. |
| `DEFAULT_MAX_PAYLOAD_BYTES` / `HARD_MAX_PAYLOAD_BYTES` | 256 KiB by default, a unified 1 MiB hard cap. |
| `WebhookServiceProvider` / `WebhookConfig` | The provider and the `WEBHOOK_*` configuration section (`laravel` feature). |

### Send

| Type | What it does |
|---|---|
| `send::Webhooks` | The send entry point. Builders: `secret`, `secrets`, `retry`, `timeout`, `max_payload_bytes`, `destination_policy`, `signer`, `sender`, `delivery_log`, `log_capacity`. `send(call)` delivers and returns a `DeliveryReport`; `log()` reads the delivery log. |
| `send::WebhookCall` | One delivery: `new(url, payload)`, `raw(url, bytes)`, `event`, `header`, `secret`, `retry`, `timeout`, `destination_policy`, `id`. |
| `send::RetryPolicy` | `max_attempts`, `base_delay`, `max_delay`. `none()` disables retries. |
| `send::DestinationPolicy` | `allow_http()`, `allow_private()`. HTTPS and public destinations only by default. |
| `send::Signer` / `send::HmacSigner` | The signing scheme. Implement `Signer` for a receiver that expects another scheme. |
| `send::Sender` / `send::FrameworkSender` / `send::WebhookFake` | Delivery transport, the framework HTTP sender, and the test fake. |
| `send::DeliveryLog` / `send::InMemoryDeliveryLog` | Attempt records without payloads or secrets. |

### Receive

| Type | What it does |
|---|---|
| `receive::WebhookReceiver` | The receive entry point: `receive(delivery)`, `receive_request(request)`, `process_pending(limit)`, `processors()`. Builders: `validator`, `store`, `store_capacity`, `max_payload_bytes`, `require_json`, `mode`, `process_timeout`. |
| `receive::RawDelivery` | One delivery as bytes: `payload`, `signature`, `id`, `event`. `from_request` builds it from a framework request. |
| `receive::Processors` | Event routing: `on(event, handler)`, `on_any(handler)`, `on_processor(processor)`. |
| `receive::StoredWebhook` | One verified delivery: `json()` parses the payload. |
| `receive::WebhookStore` / `receive::InMemoryWebhookStore` | Delivery storage and deduplication. |
| `receive::SignatureValidator` / `receive::HmacValidator` / `receive::PayloadOnlyValidator` | Verification schemes. The HMAC validator is the default, with rotation and timestamp tolerance. |
| `receive::ProcessMode` | `Inline` processes before answering; `Deferred` stores and answers at once. |
| `receive::Receipt` | What `receive` returns: the delivery `id` and `event`, whether it was a `duplicate`, and whether processing ran and succeeded (`processed`). |

## Migrating from webhook-client / webhook-server

`rupirate-webhook` 0.1.0 replaced `rupirate-webhook-client` 0.1.0 (which received) and `rupirate-webhook-server` 0.1.0 (which sent). The names were inverted against intuition and the two crates duplicated the scheme, secret, error, header, and cap vocabulary; one package with direction features replaces both. That migration was mechanical, but the signing scheme has since moved to the v2 length-prefixed construction (see the migration note in the Introduction): signatures from the old pair, or from `rupirate-webhook` 0.1.x, no longer verify, so upgrade senders and receivers together.

| Before | After |
|---|---|
| `rupirate-webhook-client = "0.1.0"` | `rupirate-webhook = { version = "0.2.0", features = ["laravel"] }` (add `default-features = false, features = ["receive", "laravel"]` for receive-only) |
| `rupirate-webhook-server = "0.1.0"` | `rupirate-webhook = { version = "0.2.0", features = ["laravel"] }` (or `default-features = false, features = ["send", "laravel"]` for send-only) |
| facade `webhook_client` / `webhook_server` features and modules | facade `webhook` feature and `rupirate::webhook::` module |
| `rupirate_webhook_client::X` | `rupirate_webhook::receive::X` (shared types at `rupirate_webhook::`) |
| `rupirate_webhook_server::X` | `rupirate_webhook::send::X` (shared types at `rupirate_webhook::`) |
| `WebhookClientServiceProvider` + `WebhookServerServiceProvider` | one `WebhookServiceProvider` |
| `WebhookClientConfig` / `WebhookServerConfig` | one `WebhookConfig` (`webhooks()` / `receiver()` builders) |
| `WEBHOOK_CLIENT_SECRET` / `WEBHOOK_SERVER_SECRET` | `WEBHOOK_SECRET` (shared) |
| `WEBHOOK_CLIENT_PREVIOUS_SECRET` | `WEBHOOK_PREVIOUS_SECRET` |
| other `WEBHOOK_CLIENT_*` | `WEBHOOK_RECEIVE_*` (same suffixes) |
| other `WEBHOOK_SERVER_*` | `WEBHOOK_SEND_*` (same suffixes) |
| `WebhookError::InvalidDelivery(msg)` | `WebhookError::Invalid(msg)` |
| two different `SigningSecret` / `WebhookError` types | one of each, at the crate root |
| receiver hard cap 5 MiB, sender hard cap 1 MiB | one hard cap, 1 MiB, both directions |
| throttle bucket `webhook-client` | throttle bucket `webhook` |
| `User-Agent: rupirate-webhook-server/<version>` | `User-Agent: rupirate-webhook/<version>` |

Behavior notes:

- Exhaustive matches on `WebhookError` gain the other direction's variants. `http_status()` and `public_message()` cover every variant; `is_retryable()` still means an exhausted send. The `Invalid` display text is now `invalid webhook: ...` for both directions, and secret-validation messages use the sender's specific wording everywhere.
- Framework integration is opt-in. Direct users who want the old behavior exactly enable `laravel` alongside their direction; the facade's `webhook` feature already does. Without `laravel`, `Webhooks::new()` has no default sender and `send` fails closed until `Webhooks::sender` sets one, and `receive_request` / `RawDelivery::from_request` / `FrameworkSender` / `into_laravel_error` are not compiled.
- The receiver now refuses payloads over the unified 1 MiB hard cap even when configured higher, and `WEBHOOK_RECEIVE_MAX_PAYLOAD_BYTES` above 1 MiB is a boot error. The 256 KiB default is unchanged.
- Delivery ids are generated locally (`wh_` plus 24 hex characters, same shape) instead of through the framework's random string generator, so the send side needs no framework for id generation.
- New: `SigningSecrets::current()` and `Webhooks::secrets(...)`, so one rotation set configures both directions; the send side signs with the current secret.

## Limitations

- The default store and delivery log are in memory and per-process: a restart forgets deduplication, and two servers do not share them. Implement `WebhookStore` / `DeliveryLog` over your database when either matters.
- Processors must be idempotent. Deduplication is best-effort across crashes, as with any webhook receiver.
- One endpoint and one secret set per application. For several senders with different secrets, mount your own routes with separate receivers, or use a custom validator.
- A public hostname that resolves to a private address (DNS rebinding) is not caught, because the framework client resolves names itself. Use egress controls if that threat is in scope.
- `send` waits between attempts, so long backoffs belong in a queued job, not a request handler.
- Payloads are JSON, and raw bytes must still be valid JSON. They are sent as `application/json`.
- There are no built-in success or failure events, queued dispatch helper, endpoint registry, or subscription management. `send` returns a report or an error; your application owns which destinations exist and dispatches its own job or event around it.
- Stripe and Paddle deliveries belong to rupirate-cashier, which verifies those provider schemes itself.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-webhook/LICENSE).
