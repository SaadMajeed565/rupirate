# Changelog

## 0.7.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.6.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.5.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.5.0 - 2026-12-15

Paddle joins Stripe inside this package (no separate
`rupirate-cashier-paddle`), and the API is split into concept
classes. Stripe stays the default provider and the default Cargo
feature, so existing installs keep working; Paddle is opt-in.

### Added

- **Paddle provider** behind the `paddle` Cargo feature, selected
  at runtime with `CASHIER_PROVIDER=paddle` (`PADDLE_API_KEY`,
  `PADDLE_WEBHOOK_SECRET`, `PADDLE_SANDBOX`,
  `PADDLE_WEBHOOK_TOLERANCE`). A Paddle-only build
  (`default-features = false, features = ["paddle"]`) compiles no
  Stripe code; enabling neither provider is a compile error.
  Selecting a provider whose feature is not compiled in, or an
  unknown provider name, fails every billing call with a clear
  error instead of silently using the other provider.
- **One billing API over both providers.** The concept classes
  call an internal provider trait; Paddle responses map into the
  same `Customer` / `Subscription` / `Invoice` / `CheckoutSession`
  / `PortalSession` models (amounts from Paddle's string minor
  units, times from RFC 3339, `custom_data` as `metadata`).
- **Merchant-of-record differences surfaced, not faked.**
  Paddle subscriptions start at Checkout, so
  `subscriptions().create(...)` and `create_with_trial(...)` fail
  with a pointer to Checkout / price-level trials. Checkout is a
  transaction with a hosted URL and no server-side success or
  cancel redirect (that is Paddle.js configuration); promotion
  codes are rejected instead of ignored. Invoices are Paddle
  transactions; the Paddle-issued PDF is
  `PaddleClient::transaction_invoice_url`. Pausing is Paddle-only
  (`subscriptions().pause(...)`); on Stripe it fails with a
  pointer to cancel-plus-resume. Paddle has no idempotency-key
  header, so `with_idempotency_key` logs a warning and changes
  nothing on Paddle.
- **Typed Paddle escape hatches** in `src/paddle.rs`:
  `PaddleClient` (customers, subscriptions incl. pause/resume/
  activate/scheduled-change removal, item updates with the full
  `PaddleProrationMode`, one-off charges, checkout transactions
  with `custom_data`, portal sessions with deep links,
  transactions, invoice PDFs), `PaddleTransaction`,
  `PaddlePortalSession`, and `PaddleWebhookEvent` /
  `PaddleWebhookReceived` with `verify_paddle_signature`.
- **Paddle webhooks** at `POST /paddle/webhook`:
  `Paddle-Signature` verification (`ts=...;h1=...`, HMAC-SHA256
  over `{ts}:{payload}`, constant-time, rotation-aware,
  fail-closed empty secret), the exact leased dedup semantics of
  the Stripe handler (namespaced keys), and provider-confusion
  rejection in both directions.
- **Request-based webhook helpers.** `cashier.webhooks().handle_request(&mut request)`
  and `handle_paddle_request(&mut request)` receive a Stripe or Paddle
  webhook straight from the framework request, reading the exact raw
  body and the signature header internally; `verify_and_parse_request`
  and `verify_and_parse_paddle_request` are the verify-only forms, and
  `STRIPE_SIGNATURE_HEADER` / `PADDLE_SIGNATURE_HEADER` name the headers.
  The byte-slice APIs (`handle`, `handle_paddle`, `verify_and_parse`,
  `verify_and_parse_paddle`) keep working unchanged.
- **Concept classes.** `cashier.customers()`,
  `cashier.subscriptions()`, `cashier.checkout()`,
  `cashier.portal()`, `cashier.invoices()`, and
  `cashier.webhooks()` replace the flat `Cashier` methods. The
  flat methods remain as deprecated aliases, except
  `checkout(...)` and `invoices(...)`, whose names are now the
  accessors.
- `Billable::paddle_customer_id()` / `billing_customer_id(provider)`,
  `Cashier::provider()`, `Cashier::paddle(...)`,
  `Cashier::paddle_client()`, `Subscription::paused()`, and
  `cashier:info` reporting the selected provider.

### Changed (breaking)

- `Cashier::client()` returns `Option<&StripeClient>` (`None`
  when the provider is not Stripe).
- `CashierConfig` gained fields; exhaustive struct literals need
  `..Default::default()` (a `Default` impl was added).
- `ProrationBehavior`, `CheckoutMode`, and `CheckoutOptions`
  moved to `models` (re-exported from `stripe`, so
  `rupirate_cashier::stripe::ProrationBehavior` still works).

### Caveats

- Neither driver has run against its live provider. Paddle is
  verified against HTTP fakes shaped like the documented Paddle
  Billing API; Stripe idempotency remains header-level only.
- Webhook deduplication is verified on the `database` store
  and live against Redis (real route, two deliveries, one
  dispatch, dedup key present; env-gated test in
  `tests/live_redis.rs`). Other stores are untested.

## 0.4.1 - 2026-12-09

- Docs only: fixed the DOCUMENTATION.md and LICENSE links to absolute GitHub URLs so they work from crates.io. No code changes.

## 0.4.0 - 2026-12-09

- Laravel Rust 0.3: sqlx removed, unified database API; `AnyTransaction` renamed to `Transaction`.

## 0.3.3 - 2026-12-08

Docs only: code examples now use the facade paths (`rupirate::cashier::`); direct-install import paths are noted after Installation.

## 0.3.2 - 2026-12-08

Docs only: DOCUMENTATION.md now shows the facade install instructions first, matching the README.

## 0.3.1 - 2026-12-08

Docs only: README now shows the facade install instructions.

## 0.3.0 - 2026-12-07

Laravel Rust 0.2 support: the framework dependency moves from 0.1 to
0.2. No feature changes. Breaking because the framework dependency
crossed a minor version.

## 0.2.2 - 2026-12-05

Docs only, no code changed. README rewritten short to the two-file spec
and DOCUMENTATION.md created as a full Laravel-style guide, with file
references at the start of each section. The install snippets now say
0.2.2.

## 0.2.1 - 2026-12-05

Docs only, no code changed. The README is rewritten as a walkthrough:
one SaaS example carried end to end, five Concepts sections, and six
narrated steps. The `cashier:info` description now includes the
webhook tolerance the command prints, and the walkthrough shows how
to obtain a `Cashier`.

## 0.2.0 - 2026-12-04

The hardening pass: the webhook endpoint fails closed, the dedup has a
processing lease, mutating Stripe calls carry idempotency keys, and the
models carry metadata. Backward-compatible except for the behavior
changes listed under "Changed": a missing webhook secret now refuses
webhooks (it used to accept forged ones), and a verified webhook with
no event id is now a 400.

### Added

- **Fail closed on an empty webhook secret (R-H1).** `verify_signature`
  rejects an empty secret, so `handle_webhook` returns a 500 before
  verifying anything. `Cashier::from_config` logs a warning when no
  secret is set. Regression tests at unit and HTTP level.
- **Leased webhook dedup (R-M2).** The dedup claim is a 5-minute
  "processing" lease, upgraded to the 7-day window after dispatch, so
  a crash during dispatch lets Stripe's retry re-dispatch instead of
  losing the event. A live processing claim is dropped as a duplicate.
- **Discard-driver fail-closed (R-M3).** When the dedup claim cannot
  be stored (the `discard` cache store), the handler returns a 500
  instead of silently dropping the webhook with a 200.
- **Idempotency keys (A-M3).** Every mutating Stripe call (POST,
  DELETE) sends an `Idempotency-Key` header: a fresh random key per
  call, or a fixed key via `StripeClient::with_idempotency_key` /
  `Cashier::with_idempotency_key` for safe app-level retries.
- **Metadata (A-M1).** `metadata` (`HashMap<String, String>`) on
  `Customer`, `Subscription`, `Invoice`, and `CheckoutSession`.
  `Cashier::subscribed` / `subscription_for` answer whether a
  `Billable` record has a current subscription, via
  `StripeClient::list_subscriptions`.
- **Unknown subscription status (A-M2).** `SubscriptionStatus::Unknown`
  parses instead of failing the whole webhook; none of the status
  helpers treat it as current.
- **Audit logging (A-L6).** Webhook receipt, duplicate drops, dispatch
  failures, verification failures, and a missing secret are logged
  through the `log` facade. Secrets and payloads are never logged.
- **Webhook event id (A-L5).** `WebhookReceived` carries the Stripe
  event id (`id: Option<String>`), and the handler parses the payload
  once instead of twice.
- **Per-item price and quantity (A-L4).** `swap_item_price` /
  `set_item_quantity` take an item id and a `ProrationBehavior`
  (`CreateProrations`, `None`, `AlwaysInvoice`).
- **Payment-mode Checkout (A-L3).** `checkout_payment`, plus
  `checkout_with_options` with a `CheckoutOptions` (mode and
  promotion codes). `Cashier::update_customer` and `Cashier::invoice`
  wrap the client calls. Checkout URLs must be absolute `http(s)`.
- **Webhook throttle (R-L3).** The route is throttled at 120 requests
  a minute per client IP, in its own bucket.
- **Percent-encoded Stripe ids (R-L4).** Ids in URLs are encoded, so
  one cannot break out of its path segment.
- **Raw-bytes webhook signing (R-L5).** The signature is computed
  over the raw timestamp string and payload bytes.
- **Tests.** 17 to 54 tests (18 lib + 23 package + 10 red-team + 3
  doctests), covering the trial path, `set_quantity`, the 400 paths,
  concurrency, the listener-failure path, the lease, and the
  red-team regressions. The two doctests now compile-check as
  `no_run` instead of being ignored.

### Changed

- A missing webhook secret is a 500 (it used to accept forged
  webhooks with a 200). This is the behavior the README always
  claimed.
- A verified webhook with no event id is a 400 (it used to dispatch
  without dedup).
- `on_grace_period` now requires a current status (active or
  trialing): a subscription whose status is already cancelled is not
  on a grace period, even when `ended_at` is missing.
- The webhook route is throttled (120/minute per IP, own bucket).
- `cashier:info` prints the webhook dedup store.

### Fixed

- Stale README install docs (crates.io first, path without
  `/rupirate/`), the false "missing secret is a 500" claim (now true),
  and the unrecorded dedup changes since 0.1.0.
- Negative quantities are rejected with a clear error instead of
  being sent to Stripe.
- `Invoice::total_major` documents that it is display-only and must
  never feed arithmetic.

## 0.1.0 - 2026-12-02

- `StripeClient`: form-encoded Stripe API calls (customers, subscriptions,
  Checkout sessions, billing-portal sessions, invoices) over the
  framework's HTTP client, pinned API version `2025-08-27.basil`;
  failures surface Stripe's own error message.
- `Cashier` service: `subscribe` / `subscribe_with_trial`, `cancel` /
  `resume`, `swap_price`, `set_quantity`, `checkout`, `billing_portal`,
  `invoices`, `create_customer_for` via the `Billable` trait.
- `Subscription` / `Customer` / `Invoice` / `CheckoutSession` /
  `PortalSession` models with Cashier's status helpers (`active`,
  `on_trial`, `on_grace_period`, `ended`, `past_due`, `incomplete`).
- Webhooks: `POST /stripe/webhook` verifies the `Stripe-Signature`
  header (HMAC-SHA256, timestamp tolerance, constant-time compare),
  parses into a typed `WebhookEvent`, and dispatches `WebhookReceived`
  for the app's listeners; bad signatures are `400`.
- `cashier:info` command.
