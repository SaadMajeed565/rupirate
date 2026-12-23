# rupirate-webhook

[![crates.io](https://img.shields.io/crates/v/rupirate-webhook.svg)](https://crates.io/crates/rupirate-webhook)
[![downloads](https://img.shields.io/crates/d/rupirate-webhook.svg)](https://crates.io/crates/rupirate-webhook)
[![license](https://img.shields.io/crates/l/rupirate-webhook.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-webhook/LICENSE)
[![docs.rs](https://docs.rs/rupirate-webhook/badge.svg)](https://docs.rs/rupirate-webhook)

Send and receive signed webhooks with one scheme, one secret type, and one error type. Sending and receiving are two directions of one protocol pair, and this package is that pair: the receiver verifies exactly the scheme the sender signs, the same `SigningSecret` object configures both sides, and an application that does both (the normal SaaS shape) registers one provider and sets one secret. Provider-specific schemes such as Stripe and Paddle stay in rupirate-cashier, which verifies those itself.

> **Migration (signing scheme v2):** the signed message is now the domain separator `rupirate-webhook/v2` followed by the timestamp, delivery id, event, and raw payload, each length-prefixed with its length as a big-endian `u64`, HMAC-SHA256 hex in the same `t=<unix>,v1=<hex>` header. The old dotted `<timestamp>.<id>.<event>.<payload>` construction no longer verifies, so senders and receivers must upgrade together; a mixed fleet will reject each other's deliveries with a generic 400.

## Features

- `send` (default): HMAC-SHA256 signing in the `t=<unix>,v1=<hex>` form over the domain-separated, length-prefixed timestamp, id, event, and payload (senders and receivers must use the same scheme version; the old dotted construction no longer verifies), a fresh signature per attempt with a stable delivery id, bounded retries with exponential backoff and capped `Retry-After`, an SSRF destination policy (HTTPS and public destinations only, redirects never followed), per-call secrets, and a bounded delivery log that never records payloads, secrets, or full URLs.
- `receive` (default): constant-time verification with secret rotation and timestamp tolerance, store-then-process with deduplication on the signed delivery id (or the signature), failed deliveries reprocessing on sender retry, inline or deferred processing, and a bounded in-memory store that never evicts unprocessed work.
- `laravel` (opt-in, never default): one `WebhookServiceProvider`, `WEBHOOK_*` environment configuration, a throttled `POST /webhooks` endpoint with the payload cap enforced while the body is read, request-based receiving, and the framework HTTP sender. Without it the core still works framework-free: send through your own `Sender`, receive through `receive(RawDelivery)`.

Both directions share one payload-cap vocabulary: 256 KiB by default, a unified 1 MiB hard cap.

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

Examples use the facade paths (`rupirate::webhook::`). If you installed the crate directly, use `rupirate_webhook::` instead, with `send::` / `receive::` for direction types and shared types at the root.

Or install the crate directly. Both directions compile by default, with no framework:

```toml
[dependencies]
rupirate-webhook = "0.2.0"
# Laravel Rust integration:
# rupirate-webhook = { version = "0.2.0", features = ["laravel"] }
# One direction only, framework-free:
# rupirate-webhook = { version = "0.2.0", default-features = false, features = ["receive"] }
```

Register the provider:

```rust
use laravel::Application;
use rupirate::webhook::WebhookServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(WebhookServiceProvider);
});
```

## Quick Start

Set the shared signing secret in `.env`:

```text
WEBHOOK_SECRET=replace-with-at-least-16-random-bytes
```

Send by injecting `Webhooks` (from a queued job when the default backoff is in play, because `send` waits between attempts):

```rust
use laravel::container::Inject;
use rupirate::webhook::send::{DeliveryReport, WebhookCall, Webhooks};
use serde_json::json;

async fn order_paid(webhooks: Inject<Webhooks>) -> laravel::Result<DeliveryReport> {
    let report = webhooks
        .send(
            WebhookCall::new("https://hooks.example.com/orders", &json!({ "id": 42 }))?
                .event("order.paid"),
        )
        .await?;
    Ok(report)
}
```

Receive by registering a processor on the injected receiver during application boot, and point senders at `POST /webhooks`:

```rust
use rupirate::webhook::receive::WebhookReceiver;

fn register_processors(receiver: &WebhookReceiver) {
    receiver.processors().on("order.paid", |webhook| async move {
        let payload = webhook.json().unwrap_or_default();
        // Mark the order paid, idempotently.
        let _ = payload;
        Ok(())
    });
}
```

Verified deliveries are stored, then processed. A duplicate answers 200 without processing again. A forged or stale signature answers 400 and stores nothing. A call with no secret anywhere is refused, never sent unsigned, and with no secret configured the endpoint fails closed with a 500.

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

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-webhook/DOCUMENTATION.md) for the full guide: sending, receiving, secret rotation, retries, the destination policy, deferred processing, durable storage, testing, and migrating from `rupirate-webhook-client` / `rupirate-webhook-server`.

## Limitations

- The default store and delivery log are in memory and per-process: a restart forgets deduplication, and two servers do not share them. Implement `WebhookStore` / `DeliveryLog` over your database when either matters.
- Processors must be idempotent. Deduplication is best-effort across crashes, as with any webhook receiver.
- A public hostname that resolves to a private address (DNS rebinding) is not caught, because the framework client resolves names itself. Use egress controls if that threat is in scope.
- Payloads are JSON, and raw bytes must still be valid JSON. They are sent as `application/json`. Stripe and Paddle deliveries belong to rupirate-cashier, which verifies those provider schemes itself.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-webhook/LICENSE).
