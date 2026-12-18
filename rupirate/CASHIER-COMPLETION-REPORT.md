# Cashier completion report: concept classes + Paddle provider (0.5.0)

- **Crate:** `~/workspace/rupirate/rupirate-cashier/` (`rupirate-cashier` 0.5.0, prepared, not published)
- **Date:** 2026-12-15
- **Scope:** finish the interrupted work: the DX refactor (concept
  classes), Paddle as a feature-gated provider inside the same crate
  behind one billing API, hostile tests, docs, changelog. Nothing
  published, nothing pushed, no git commit.
- **State found:** the DX refactor and most of the Paddle driver were
  already in the tree (14 modified files plus new `src/billing.rs`,
  `src/paddle.rs`, `src/support.rs`, `tests/paddle.rs`,
  `tests/live_redis.rs`), but the suite had never compiled: a manual
  `impl Default for CashierConfig` conflicted with the `Section`
  derive's `Default`, and one unused import. Both fixed; the derive
  supplies `Default` from the documented env defaults, now pinned by
  a unit test.
- **Bug found and fixed while finishing:** the Paddle checkout
  transaction sent `checkout: { success_url }`, a field Paddle's
  transaction API does not have (the success redirect is
  `settings.successUrl` in Paddle.js; the writable field is
  `checkout.url`, the payment-link page). The unified
  `success_url`/`cancel_url` are now documented as unused on Paddle,
  and the escape hatch takes an optional `checkout_url` override
  sent as `checkout.url`.

## API before and after

Before 0.5.0 every method sat flat on `Cashier` (21 methods).
Now `Cashier` is the entry point (configuration, provider client,
idempotency) and each concern has its own class:
`cashier.customers()`, `cashier.subscriptions()`,
`cashier.checkout()`, `cashier.portal()`, `cashier.invoices()`,
`cashier.webhooks()`. The flat methods remain as deprecated aliases
naming their replacement, except `checkout(...)` and
`invoices(...)`, whose names are now the accessors
(`checkout().create(...)`, `invoices().list(...)`).

Breaking changes in 0.5.0: `Cashier::client()` returns
`Option<&StripeClient>`; `CashierConfig` gained fields (exhaustive
literals need `..Default::default()`); the two removed flat methods
above. `ProrationBehavior`/`CheckoutMode`/`CheckoutOptions` moved to
`models`, re-exported from `stripe`.

## Paddle parity vs Stripe

One API, selected by `CASHIER_PROVIDER` (`stripe` default,
`paddle`); Cargo features `stripe` (default) and `paddle` gate what
compiles in, and enabling neither is a compile error. Selecting a
provider whose feature is not compiled in, or an unknown name,
fails every billing call with a clear error.

Parity: customers (create/get/update), subscription
get/cancel/resume/swap/quantity, checkout, portal, invoices,
webhooks (verify, leased dedup, fail-closed empty secret, discard
store refusal, provider-confusion rejection both directions),
metadata (`custom_data` on Paddle), gating helpers, audit logging
without secrets or payloads.

Adapted (merchant-of-record differences, surfaced not faked):
subscriptions start at Checkout, so `subscriptions().create(...)`
and `create_with_trial(...)` fail on Paddle with a pointer to
Checkout / price-level trials; checkout is a transaction with a
hosted URL, no server-side success/cancel redirect, no
promotion-code toggle (rejected, not ignored); invoices are
transactions mapped into the unified shape, PDF via
`PaddleClient::transaction_invoice_url`; pause is Paddle-only (on
Stripe it fails with a pointer to cancel-plus-resume); proration
maps onto `proration_billing_mode` with the full mode set on the
typed escape hatch; portal returns the authenticated overview
link, deep links on the escape hatch; item updates send the full
item list, quantity 0 rejected.

Blocked by the provider, stated honestly: Paddle has no
idempotency-key header, so `with_idempotency_key` logs a warning
and changes nothing on Paddle; a retried mutating Paddle call can
run twice.

Typed escape hatches: `PaddleClient` (customers, subscriptions
incl. pause/resume/activate/scheduled-change removal, item updates,
one-off charges, checkout transactions with `custom_data` and
`checkout_url`, portal sessions with deep links, transactions,
invoice PDFs), `PaddleTransaction`, `PaddlePortalSession`,
`PaddleWebhookEvent`/`PaddleWebhookReceived`,
`verify_paddle_signature`. Stripe keeps `StripeClient` and its
idempotency keys on every mutating call.

## Verification

Verified 2026-12-15 (offline, HTTP fakes): both features 90
passed / 0 failed (29 unit, 1 live-redis env-gated, 23 package,
24 paddle, 10 redteam, 3 doctests); stripe-only 59 passed;
paddle-only 44 passed; neither feature fails with the intended
compile error ("needs at least one billing provider"). Clippy
zero warnings in all three compilable combinations, fmt clean,
facade compiles with `cashier` and with `cashier-paddle`.
`cargo publish --dry-run` did not complete (registry access plus
compile timeout under shared-machine contention); packaging
metadata follows the established pattern and must be dry-run
again before shipping.

Hostile coverage: forged webhooks (wrong secret, empty-secret
forgery, tampered payload, stale and future timestamps,
Stripe-shaped header at the Paddle endpoint), replay inside the
tolerance window absorbed by dedup, concurrent deliveries dispatch
once, discard cache store refuses with 500, verified payload with
no event id rejected, provider confusion in both directions
(rejected before verification), secret leakage (client `Debug`
redaction and error messages and `cashier:info` output checked
against canary secrets for both providers), unknown
subscription statuses parse as `Unknown` and are never current,
unknown item swap rejected before HTTP, negative/zero quantities
and zero list limits rejected before HTTP, ids percent-encoded so
they cannot break out of a path segment.

Webhook dedup on live Redis was proven 2026-12-15 (real route, two
deliveries, one dispatch, dedup key present in Redis; evidence
`~/workspace/.liveproof/LIVE-PROOFS-2026-12-15.md`, env-gated test
`tests/live_redis.rs`), so the Redis-untested caveat is dropped
from README, DOCUMENTATION, and CHANGELOG. The Redis binary is no
longer on this VM, so the proof was not re-run by the finisher.

## Caveats

- Neither driver has run against its live provider. Both are
  verified against HTTP fakes shaped like the documented APIs;
  Stripe idempotency is verified at the header level only. The
  Paddle request/response shapes were spot-checked against
  Paddle's public developer docs (portal sessions, transaction
  invoice PDF, checkout payment link, subscription lifecycle).
- The package has never run in a real app. The audit was the
  package's own, not independent.
- Dedup needs a durable shared cache store (`database` or
  `redis`); `memory` re-fires after restart, `discard` refuses,
  `cache:clear` wipes dedup state.
- The facade constraint was already updated in the tree
  (`rupirate-cashier = { version = "0.5", default-features = false,
  features = ["stripe"] }` plus a `cashier-paddle` facade feature);
  the finisher changed no facade files. Facade docs still list
  cashier as 0.4.1; that belongs to the facade release pass.
