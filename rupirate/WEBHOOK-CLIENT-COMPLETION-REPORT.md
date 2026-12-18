# rupirate-webhook-client: Completion Report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed, no commits, per instructions)
**Upstream:** spatie/laravel-webhook-client, PASS #9 in `NEW-PACKAGES-LIST.md`.
Kept separate from webhook-server per upstream: opposite directions, different
concept classes. Finisher pass: the partial work was audited line by line; its
earlier report overstated some claims (corrected below) and the hostile gaps
it missed are listed under Hostile coverage.

## Necessity evidence (installed laravel-rust 0.3.0 source)

- Same grep as the server package: no inbound webhook verification, storage,
  or deduplication layer in the framework; only Slack/docs/CSRF examples.
- Cashier verifies Stripe's and Paddle's provider schemes specifically
  (`POST /stripe/webhook`, `POST /paddle/webhook`, leased cache dedup,
  fail-closed secrets). This package is the generic receiver and does not
  duplicate those; its docs point Stripe/Paddle senders at cashier.
- Framework primitives built on: routing without a middleware group,
  `Throttle` and **`LimitBody`** middleware, `Request::content()` raw body,
  config/provider machinery. Correction to the earlier report:
  `laravel::crypt::hmac` is `#[doc(hidden)]`, not crate-private; verification
  uses `hmac`/`sha2` with constant-time `verify_slice`, as cashier does.

## Concept classes / API shape

- `WebhookReceiver`: entry point. Fixed order: payload cap, signature, JSON,
  store, process. Inline (bounded timeout) or deferred (`process_pending`).
- `SignatureValidator` trait with `DeliveryContext` + `HmacValidator`
  (rupirate scheme, rotation, tolerance) + `PayloadOnlyValidator` (spatie
  payload-only shape, replay risk documented). Validators declare
  `trusts_delivery_headers()`; only schemes that sign the id/event headers
  get them trusted (finisher change, below).
- `SigningSecret`/`SigningSecrets`: redacted `Debug`, current plus previous
  for rotation (at most 4), empty fails closed.
- `WebhookStore` trait (store/get/**atomic claim**/update/drainable) +
  `InMemoryWebhookStore` (bounded, hard cap 100000, never evicts unprocessed,
  prune) + `StoredWebhook`/`WebhookStatus`/`StoreOutcome`.
- `Processors` registry (per-event + fallback, at most 1024, register through
  `&self` on the injected receiver) + `WebhookProcessor` trait; closures
  supported.
- `RawDelivery`/`Receipt`/`ProcessMode`; `WebhookError` with `http_status()`
  and generic `public_message()`.
- `WebhookClientConfig` (`WEBHOOK_CLIENT_*`) + thin
  `WebhookClientServiceProvider`: registers the receiver and a throttled
  `POST /webhooks` (configurable path, can be disabled for custom routes).

Interop: verifies exactly what rupirate-webhook-server signs
(`t=<unix>,v1=<hex>` over `<timestamp>.<id>.<event>.<payload>`), proven by
matching scheme tests on both sides.

## Hostile coverage (finisher fixes marked)

- **Unsigned-header spoofing (the big one):** the partial work trusted the
  `x-webhook-id` and `x-webhook-event` headers, which the old scheme did not
  sign. A captured delivery could be replayed inside the tolerance window
  with a fresh id to defeat deduplication, or a different event to reroute
  processing. The scheme now signs id and event, and validators that do not
  sign them (`PayloadOnlyValidator`, custom validators by default) have those
  headers ignored: id/event come from the signed payload or the signature.
- Signature: missing/empty/garbage, wrong secret, stale/future timestamps,
  payload tampering, duplicate `t`, unknown parts, non-hex, whitespace games
  all return the same `InvalidSignature` 400, nothing stored or processed.
  Strict parser (one timestamp, 1 to 4 candidates, length cap), **raw
  timestamp text verified**, **every secret/candidate checked with no early
  exit** so timing does not reveal which secret matched during rotation,
  overflow-safe tolerance comparison.
- Empty secret fails closed with 500; weak secrets refused with a clear boot
  error. Secrets, payload, and signature absent from `Debug` (**`RawDelivery`
  and `StoredWebhook` redacted**).
- Payload cap 413; **the route sets the framework `LimitBody` to the
  configured cap, so oversized bodies are refused while read, not after
  buffering** (the framework default is 2 MiB, which also silently capped the
  old 5 MiB hard limit). Malformed JSON 400; empty payload refused.
- Replay/idempotency: duplicate id dropped after processing; replay without
  an id deduplicates on the signature; failed deliveries reprocess on retry;
  **processing is claimed atomically, so concurrent retries cannot process
  twice**; lease expiry allows reprocessing after a crash, including through
  the deferred drain.
- **Timeout abort:** a timed-out processor was previously detached and kept
  running, so it could apply side effects after being marked failed and then
  be retried into applying them again. It is now aborted.
- **No-processor deliveries stay pending** instead of being silently marked
  processed, so registering a processor later and draining still runs them.
- Malformed id/event refused; processor error text truncated/control-stripped
  before storage and never returned; endpoint answers generic messages only.
- Store growth bounded; full-of-unprocessed refuses with 500 instead of
  dropping work; processed eviction oldest-first; pruning; **capacity and
  payload-cap config validated at boot**; processor registry bounded.
- Provider no longer leaks the route path string (`Box::leak` removed).

## Tests

18 tests pass (4 package, 14 redteam), clippy `--all-targets -D warnings` clean, `cargo fmt --check` clean. `cargo package --list` verified the include list (src, README, DOCUMENTATION, CHANGELOG, LICENSE); `cargo publish --dry-run` needs index HTTP and could not run offline. Note: after the green run, a clippy-only fix (doc indentation, `as_chunks` hex decode) was applied and clippy/fmt re-verified; a full test relink then hit the VM disk quota (linker bus error) from parallel program builds, so the coordinator workspace run should confirm. The changed hex decode was verified standalone.

Verification ran in an isolated copy under `~/workspace/.tmpdir/iso-webhook/` with a
shared target dir because the workspace lock was saturated by parallel
builders. The crate is already a workspace member; a workspace-level run still
needs one pass by the coordinator. Cargo.lock was left alone.

## Docs

README + DOCUMENTATION.md per the two-file spec, facade-first install
(`features = ["webhook_client"]`), absolute GitHub blob URL, CHANGELOG 0.1.0,
MIT LICENSE, no em-dashes. Design defaults are mine: signed id/event, 300s
tolerance, 120/minute throttle, inline-by-default processing, in-memory store.

## Facade wiring needed (coordinator; facade not edited)

- `rupirate/Cargo.toml`: `rupirate-webhook-client = { version = "0.1", path = "../rupirate-webhook-client", optional = true }`
- feature: `webhook_client = ["dep:rupirate-webhook-client"]`
- `rupirate/src/lib.rs`: `#[cfg(feature = "webhook_client")] pub use rupirate_webhook_client as webhook_client;`
- No default feature; facade `default = []` unchanged.

## Caveats

Own audit, not independent. Never run in a real app; endpoint verified through
the framework test harness with signed raw bodies, processors are test
closures. Default store is in-memory/per-process: restart forgets
deduplication, servers do not share it; durable storage is the app's
`WebhookStore` implementation (store and claim must be atomic per id).
Processors must be idempotent. One endpoint/secret set per app; multiple
senders mount custom routes with separate receivers. Worst-case in-memory
store memory is roughly capacity times payload cap; size both together.
