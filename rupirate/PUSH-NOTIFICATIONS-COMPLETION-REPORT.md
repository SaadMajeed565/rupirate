# rupirate-push-notifications — Completion Report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed, no commits, per instructions)
**Necessity:** grep `push.notification|fcm|apns|web.push|vapid` over installed
laravel-rust 0.3.0 = 0 hits. Framework channels are mail/SMS/Slack plus the
package `Channel` trait (`laravel-rust-notifications-0.3.0/src/notification.rs`),
whose queued delivery retries unless the error carries a 4xx status other than
408/409/429. This package plugs into that trait; it does not fight it.

## Concept classes / API shape

One package, feature-gated provider drivers (the provider-pattern rule):
`fcm`, `apns`, `webpush`, all on by default, each clean alone and with none.

- `PushServiceProvider` — thin wiring (config discovery, `Push` +
  `Subscriptions` registration, half-configured provider fails boot naming the
  missing setting).
- `PushConfig` — `PUSH_*` env section, no `Debug` (holds credentials).
- `Push` — one send API over configured drivers; `send` + `send_many` with
  per-target outcomes (1000 cap, sequential, documented).
- `PushMessage` + `Priority` — provider-neutral message, validated limits,
  reserved data keys refused, silent/alert combinations checked.
- `PushTarget` (FCM token / APNs token / `WebPushSubscription`), `DeviceToken`
  (redacted `Debug`, fingerprint identity), `PushRoute` for the channel.
- Drivers behind `PushProvider`: `FcmProvider`, `ApnsProvider`,
  `WebPushProvider`; `DeliveryReceipt` per send.
- `Subscriptions` + `SubscriptionStore` trait + `InMemorySubscriptions` —
  per-owner registration (dedupe, 32 cap), delivery with dead-target pruning.
- `PushChannel` — framework channel (`rupirate.push.v1`), `check` hook
  validates before queueing, partial success counts as delivered, retryable
  error wins so the queue retries, owner routes prune through the registry.
- `PushError` — one shape for all providers: prune on `Gone`, retry on
  `Unavailable` (with `Retry-After`), fail closed on `Authentication`;
  statuses mapped for the framework queue rule.
- `PushFake` (transport) + `PushProviderFake` (driver) for tests; `Secret`
  wrapper; `VapidKeys::generate()`.

## Drivers

- **FCM** HTTP v1: service-account OAuth2 (RS256 JWT exchange at Google's
  fixed token endpoint, access token cached to expiry minus 60s, dropped on
  401/403), fixed send endpoint per project, notification + data + Android
  priority/TTL/collapse + APNs badge/sound section, 4096-byte payload cap
  enforced pre-send, `UNREGISTERED` to `Gone`, quota/5xx to `Unavailable`.
- **APNs** token-based: ES256 provider JWT cached inside Apple's 20-60 minute
  window (refresh at 50), production/sandbox as a typed choice, fixed hosts,
  topic/push-type/priority/expiration/collapse headers, background push type
  at priority 5 for silent, 4096-byte cap, 410 to `Gone`, one bounded
  refresh-and-retry on `ExpiredProviderToken`, non-hex tokens refused before
  sending (the FCM-token-in-APNs-list bug). APNs requires HTTP/2 and the
  framework HTTP client does not negotiate it (verified: reqwest features in
  `laravel-rust-client` have no `http2`), so this driver carries its own
  reqwest HTTP/2 transport; FCM and Web Push send through the framework
  client so `client::fake()` intercepts them.
- **Web Push**: VAPID ES256 (aud bound to the subscription origin, 12h exp,
  subject required), RFC 8291 `aes128gcm` payload encryption (ephemeral ECDH,
  HKDF with auth secret, single record), TTL/urgency/topic headers, 3993-byte
  plaintext cap, endpoint SSRF validation on every send plus optional
  allowed-hosts suffix list, redirects never followed.

Credentials never leak: provider bodies are reduced to documented reason
codes, `safe_reason` strips everything else, tokens/keys/endpoints are
redacted in `Debug`, error text carries no secret, token, or payload (tested
with an echoing provider body). Payload-size limits, token validation, retry
bounds (one APNs refresh; no transport retries; queue owns retry policy), and
PII guidance are documented in README and DOCUMENTATION.

Adapted/blocked: no FCM topic/condition sends, no APNs Live Activities/VoIP,
no provider-side scheduling; subscription store is in-memory by default with a
four-method trait for a database store (no migrations forced on the app); raw
32-byte VAPID scalars are refused honestly (ring requires the public key in
PKCS#8; deriving it would mean hand-rolled EC math, which this package does
not do) with `VapidKeys::generate()` and PEM/DER as the supported shapes.

New dependencies: `ring` (ES256, ECDH, HKDF, AES-GCM; already in the tree via
rustls), `rsa` with `pkcs1v15` + `sha2` 0.11 (FCM RS256; rsa already used by
passport), `reqwest` 0.12 with `http2` (APNs only; reqwest already used by
backup/crawler/passport), `base64`, `serde`, `serde_json`. All feature-gated
except the small always-on set.

## Tests

21 tests, all passing, offline against recording fakes with generated keys
(RSA service-account key, EC `.p8`/VAPID keys, real subscription points):
1 unit (fingerprint vector), 8 package (FCM token exchange once + cached
across two sends with payload/header assertions, APNs topic/priority/payload,
APNs expired-token refresh, Web Push VAPID claims + aes128gcm body structure
and length + plaintext absence, subscription deliver-and-prune, VAPID
generate/round-trip, raw-scalar refusal, browser subscription JSON), 12
redteam (endpoint SSRF list incl. metadata address and credential URLs,
allowed-hosts refusal with zero sends, malformed tokens without echo, APNs
non-hex refusal, reserved/oversized message validation, payload cap pre-send,
secret/payload non-echo in provider errors, Gone/Unavailable mapping with
Retry-After, half-configured provider naming the setting, VAPID key mismatch,
unconfigured provider error, credential-free `Debug`).

Clippy `--all-targets -D warnings` clean, and clean for each single-feature
and no-feature build. `cargo fmt --check` clean. `cargo publish --dry-run`
passes (22 files, 64.7KiB compressed).

Verification ran in an isolated copy under `/tmp` with `CARGO_TARGET_DIR`
pointing at the shared workspace target, for the same lock/tmpfs reasons as
the ffmpeg report. The crate is a workspace member (added to `members`); a
workspace-level `cargo test -p rupirate-push-notifications` still needs one
run by the coordinator, and Cargo.lock was left alone.

## Docs

README (121 lines) + DOCUMENTATION.md per two-file spec, facade-first install
(`features = ["push-notifications"]`), facade-path examples
(`rupirate::push_notifications::`), absolute GitHub blob URLs, CHANGELOG
0.1.0, MIT LICENSE, 0 em-dashes. Design defaults are mine: sequential sends,
1000-target cap, 32 targets per owner, 10s provider timeout, partial success
counts as delivered, in-memory store default.

## Facade wiring needed (coordinator)

- `rupirate/Cargo.toml`: `rupirate-push-notifications = { version = "0.1", path = "../rupirate-push-notifications", optional = true }`
- feature: `push-notifications = ["dep:rupirate-push-notifications"]`
- `rupirate/src/lib.rs`: `#[cfg(feature = "push-notifications")] pub use rupirate_push_notifications as push_notifications;`

## Caveats

No live provider accounts were available: FCM, APNs, and Web Push are proven
against offline fakes with generated keys, not against Google, Apple, or a
browser push service. Needs from the user for live proof: an FCM service
account, an APNs `.p8` key with key/team/bundle ids and a device token, and a
browser subscription. Web Push encryption is verified structurally (header,
record layout, length, plaintext absence) and by RFC 8291 construction, not by
decrypting with a browser. Never run in a real application. Audit and
hardening were my own, not independent. Nothing published, pushed, or
committed.
