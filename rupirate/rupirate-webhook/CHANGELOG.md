# Changelog

## 0.3.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- The optional Laravel Rust integration moved to Laravel Rust 0.5.
- **Breaking (signing scheme v2):** the signed message is now the domain separator `rupirate-webhook/v2` followed by the timestamp, delivery id, event, and raw payload, each length-prefixed with its length as a big-endian `u64` (HMAC-SHA256, same `t=<unix>,v1=<hex>` header). The old dotted `<timestamp>.<id>.<event>.<payload>` construction no longer verifies, so senders and receivers must upgrade together.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-webhook` will be documented in this file.

## 0.1.0 - 2026-12-18

- First release. One package for both webhook directions, unifying `rupirate-webhook-server` (which sent) and `rupirate-webhook-client` (which received) behind `send` and `receive` features (both default) with one signing scheme (`t=<unix>,v1=<hex>` over `<timestamp>.<id>.<event>.<payload>`), one `SigningSecret`/`SigningSecrets`, and one `WebhookError`. The wire format is unchanged from the 0.1.0 pair, so mixed-version fleets interoperate.
- Send: `Webhooks`/`WebhookCall` with a fresh signature per attempt and a stable delivery id, bounded retries with exponential backoff and capped `Retry-After`, an SSRF `DestinationPolicy` (HTTPS and public only, redirects never followed), per-call secrets, a bounded redacted delivery log, and `WebhookFake` plus custom `Signer`/`Sender`/`DeliveryLog` traits.
- Receive: `WebhookReceiver` verifies, stores, deduplicates, and processes in that order, with constant-time verification, secret rotation, timestamp tolerance against replay, inline (timeout-bounded) or deferred processing, a bounded in-memory store that never evicts unprocessed work, and custom `WebhookStore`/`SignatureValidator` traits. `PayloadOnlyValidator` covers payload-only senders.
- Framework integration is opt-in behind the `laravel` feature (never default): one `WebhookServiceProvider`, unified `WEBHOOK_*` configuration with a shared `WEBHOOK_SECRET`, the throttled `POST /webhooks` endpoint, request-based receiving (`receive_request`, `RawDelivery::from_request`), and `FrameworkSender`. Without it, core send works through the `Sender` trait (no default sender: sending fails closed until one is set) and core receive through `receive(RawDelivery)`.
- One payload-cap vocabulary for both directions: 256 KiB default, unified 1 MiB hard cap (the old receiver allowed 5 MiB; the old sender already capped at 1 MiB). `WebhookError::InvalidDelivery` folds into `Invalid`. `SigningSecrets::current()` and `Webhooks::secrets(...)` let one rotation set configure both directions. A send-to-receive interop test now proves the two directions agree, including tamper, wrong-secret, and stale-timestamp rejection.
