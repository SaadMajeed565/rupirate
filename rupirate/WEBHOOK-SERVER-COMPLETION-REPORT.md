# rupirate-webhook-server: Completion Report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed, no commits, per instructions)
**Upstream:** spatie/laravel-webhook-server, PASS #8 in `NEW-PACKAGES-LIST.md`.
Finisher pass: the partial work left by the killed builder was audited line by
line; its earlier report overstated some claims (corrected below) and the
hostile gaps it missed are listed under Hostile coverage.

## Necessity evidence (installed laravel-rust 0.3.0 source)

- Grep for `webhook` across the framework crates finds only Slack/notification
  plumbing, doc examples, and CSRF-exemption examples: no generic outbound
  webhook sender, signer, retry policy, destination policy, or delivery log.
- Framework primitives built on, not duplicated: the HTTP client
  (`laravel::http::client::Client`, redirect policy and transport retry through
  `configure_transport`, `client::fake()` interception), config/provider
  machinery, and `laravel::str::random` for delivery ids.
- Correction to the earlier report: `laravel::crypt::hmac` is not crate-private;
  it is `#[doc(hidden)]` in 0.3, so it is not a public API to build on. Signing
  uses the `hmac`/`sha2` crates directly, the same construction rupirate-cashier
  uses. `url` parses/classifies destinations; `tokio` provides retry sleeps.
- Composition with cashier: cashier verifies Stripe/Paddle provider schemes
  inbound; this package sends generic signed webhooks outbound. No overlap.

## Concept classes / API shape

One concept per type, no god-builder:

- `Webhooks`: entry point, defaults plus `send`.
- `WebhookCall`: one call (destination, JSON payload, event, headers, per-call
  secret/retry/timeout/destination policy/id). Payload serialized once; exact
  bytes signed and sent on every attempt.
- `Signer` trait + `HmacSigner`: `t=<unix>,v1=<hex>` over
  `<timestamp>.<id>.<event>.<payload>`, fresh timestamp per attempt, stable
  `x-webhook-id`. The id and event are inside the signature (finisher change),
  so neither header can be swapped on a captured delivery to defeat receiver
  deduplication or reroute processing. This is the scheme
  rupirate-webhook-client verifies.
- `SigningSecret`: 16 to 512 bytes, redacted `Debug`, empty/weak fails closed.
- `DestinationPolicy` + `Destination`: SSRF boundary (below).
- `RetryPolicy`: at most 10 attempts, exponential backoff, max delay 1 hour,
  `Retry-After` honored only up to the cap; 408/429/5xx and connection failures
  retry, other 4xx and redirects do not.
- `DeliveryLog` trait + `InMemoryDeliveryLog` (bounded, default 1000, hard cap
  100000, prune) + `DeliveryRecord`/`DeliveryReport`: host/status/attempt only.
- `Sender` trait + `FrameworkSender` + `WebhookFake` (recording, capped at
  10000 attempts).
- `WebhookServerConfig` (`WEBHOOK_SERVER_*`) + thin
  `WebhookServerServiceProvider`; invalid config fails boot with a clear
  message. `WebhookError` redacted, `is_retryable()`, `into_laravel_error()`.

## Hostile coverage (finisher fixes marked)

- SSRF: HTTPS + public destinations by default. Private, loopback, link-local
  (incl. 169.254.169.254), CGNAT, benchmarking, and reserved ranges refused,
  including integer/octal/hex IPv4 forms and IPv4-mapped IPv6; **NAT64, 6to4,
  and Teredo embedded-IPv4 forms judged by the embedded address**;
  `localhost`/`*.localhost`/`*.local`/`*.internal`/**`*.home.arpa` and
  single-label intranet names** refused; embedded credentials and fragments
  refused. **Multicast, broadcast, documentation, and reserved addresses stay
  refused even with `allow_private`.** Redirects never followed.
- **Response-body exhaustion:** the framework client buffers a whole
  non-streamed response body, so a hostile receiver could make the sender
  buffer unboundedly within the timeout. `FrameworkSender` now streams and
  drops the body unread, reading only status and `Retry-After`.
- Signing: unsigned calls refused, weak secrets refused, **custom signer
  header name/value validated against collisions and injection**, reserved
  headers cannot be overridden, header values visible ASCII only, duplicate
  headers refused, malformed event names refused.
- Bounds: payload 256 KiB default / 1 MiB hard, **raw payloads must be valid
  JSON**, at most 32 headers, timeout at most 120s, attempts/delays capped
  whatever config says, **config payload/log bounds validated at boot**,
  **log and fake growth hard-capped**.
- Leakage: **redacted `Debug` for `Destination` and `PreparedAttempt`** (the
  partial work leaked the full URL, signature header, and payload there);
  errors and log carry host only; URL redaction on the framework request.
- Known limit, documented: DNS rebinding (public name resolving private) is
  not caught; the framework client resolves names itself with no address
  pinning. Egress controls are the mitigation.

## Tests

14 tests pass (4 package, 10 redteam), clippy `--all-targets -D warnings` clean, `cargo fmt --check` clean. `cargo package --list` verified the include list (src, README, DOCUMENTATION, CHANGELOG, LICENSE); `cargo publish --dry-run` needs index HTTP and could not run offline.

Verification ran in an isolated copy under `~/workspace/.tmpdir/iso-webhook/` with a
shared target dir because the workspace lock was saturated by parallel
builders. The crate is already a workspace member; a workspace-level run still
needs one pass by the coordinator. Cargo.lock was left alone.

## Docs

README + DOCUMENTATION.md per the two-file spec, facade-first install
(`features = ["webhook_server"]`), absolute GitHub blob URL, CHANGELOG 0.1.0,
MIT LICENSE, no em-dashes. Design defaults are mine: signed id/event,
JSON-only payloads, 5 attempts, 10s timeout, public-HTTPS-only destinations,
in-memory log, no built-in queued dispatch or success/failure events (`send`
waits between attempts; call it from a queued job).

## Facade wiring needed (coordinator; facade not edited)

- `rupirate/Cargo.toml`: `rupirate-webhook-server = { version = "0.1", path = "../rupirate-webhook-server", optional = true }`
- feature: `webhook_server = ["dep:rupirate-webhook-server"]`
- `rupirate/src/lib.rs`: `#[cfg(feature = "webhook_server")] pub use rupirate_webhook_server as webhook_server;`
- No default feature; facade `default = []` unchanged.

## Caveats

Own audit, not independent. Never run in a real app or against a live
receiver; deliveries verified through the framework HTTP fake and the
recording `WebhookFake`. In-memory delivery log is per-process; durable
logging is the app's `DeliveryLog` implementation. No endpoint
registry/subscription management: the app owns which destinations exist.
