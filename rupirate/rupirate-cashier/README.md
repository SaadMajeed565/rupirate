# rupirate-cashier

Subscriptions and billing for Laravel Rust: one fluent billing API over Stripe and Paddle, in the shape of Laravel Cashier.

Inspired by Laravel Cashier, rebuilt natively in Rust. Customers, subscriptions, Checkout, the customer portal, and invoices work the same on either provider, and verified webhooks dispatch framework events. Stripe is the default provider. Paddle, a merchant of record that handles sales tax and VAT and issues the invoices, sits behind the `paddle` feature in the same package. This package is not affiliated with Laravel, Stripe, or Paddle.

## Features

- One concept API (`customers()`, `subscriptions()`, `checkout()`, `portal()`, `invoices()`, `webhooks()`) over Stripe or Paddle, selected by `CASHIER_PROVIDER`.
- Customers and subscriptions, with trials, swaps, quantity changes, cancels, pauses (Paddle), and resumes.
- Checkout sessions for subscriptions and one-time payments; promotion codes on Stripe.
- A customer portal session and invoice listing, newest first.
- Gating helpers (`subscriptions().is_subscribed(...)`) and subscription status helpers.
- Verified webhooks for both providers, with leased deduplication and fail-closed secrets.
- Idempotency keys on every mutating Stripe call. Paddle has no such header, and the crate says so instead of faking one.
- Metadata on customers, subscriptions, invoices, and Checkout sessions; audit logging with secrets and payloads never logged.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["cashier"] }
# For Paddle as well (or instead, at runtime):
# rupirate = { version = "0.4", features = ["cashier_paddle"] }
```

```bash
# Or with cargo:
cargo add rupirate --features cashier
```

Examples use the facade paths (`rupirate::cashier::`). If you installed the crate directly, use `rupirate_cashier::` instead.

```toml
# Or install the crate directly (Stripe is the default feature):
[dependencies]
rupirate-cashier = "0.5.0"
# Paddle only, no Stripe code compiled in:
# rupirate-cashier = { version = "0.5.0", default-features = false, features = ["paddle"] }
# Both providers:
# rupirate-cashier = { version = "0.5.0", features = ["paddle"] }
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-cashier = { path = "../rupirate-cashier" }
```

Register the provider:

```rust
use laravel::Application;
use rupirate::cashier::CashierServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(CashierServiceProvider);
});
```

For Stripe, set `STRIPE_SECRET` and `STRIPE_WEBHOOK_SECRET`. For Paddle, set `CASHIER_PROVIDER=paddle`, `PADDLE_API_KEY`, and `PADDLE_WEBHOOK_SECRET` (plus `PADDLE_SANDBOX=true` while building). No migration is needed: the package keeps no local subscription tables, and the provider is the source of truth.

## Quick Start

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

let cashier = resolve::<Cashier>().await?;

// The same calls bill through Stripe or Paddle, whichever
// CASHIER_PROVIDER selects.
let customer = cashier.customers().create("ada@example.com", Some("Ada")).await?;
let session = cashier.checkout().create(
    Some(&customer.id),
    "price_pro_monthly", // a Stripe price id, or a Paddle pri_... id
    1,
    "https://example.com/success",
    "https://example.com/cancel",
).await?;
// Redirect Ada to `session.url`, the hosted Checkout page. The
// subscription arrives by webhook once she pays.
```

**Note:** On Paddle, subscriptions start at Checkout only: `subscriptions().create(...)` fails with a pointer to Checkout, because Paddle collects the payment method itself as merchant of record. On Stripe it creates the subscription directly.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `CASHIER_PROVIDER` | `stripe` | Which provider bills: `stripe` or `paddle` |
| `STRIPE_SECRET` | _(empty)_ | Stripe secret key (`sk_test_...` / `sk_live_...`) |
| `STRIPE_WEBHOOK_SECRET` | _(empty)_ | Stripe webhook endpoint secret (`whsec_...`) |
| `PADDLE_API_KEY` | _(empty)_ | Paddle API key (`pdl_live_apikey_...` / `pdl_sdbx_apikey_...`) |
| `PADDLE_WEBHOOK_SECRET` | _(empty)_ | Paddle notification destination secret (`pdl_ntfset_...`) |
| `PADDLE_SANDBOX` | `false` | Call the Paddle sandbox API instead of live |
| `CASHIER_CURRENCY` | `usd` | Default currency |
| `CASHIER_WEBHOOK_TOLERANCE` | `300` | Max Stripe webhook timestamp age, in seconds |
| `PADDLE_WEBHOOK_TOLERANCE` | `5` | Max Paddle webhook timestamp age, in seconds |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-cashier/DOCUMENTATION.md) for the full guide.

## Limitations

- The package has never run against live Stripe or live Paddle. Both drivers are verified against HTTP fakes shaped like the documented APIs; Stripe idempotency is verified at the header level only.
- Webhook deduplication is verified on the `database` store and live against Redis (real route, two deliveries, one dispatch, dedup key present; env-gated test in `tests/live_redis.rs`). Other stores are untested.
- Paddle has no idempotency-key header, so a retried mutating Paddle call can run twice.
- The package has never run in a real app.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-cashier/LICENSE).
