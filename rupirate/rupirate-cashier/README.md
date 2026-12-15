# rupirate-cashier

Subscriptions and billing for Laravel Rust: a fluent wrapper over the Stripe HTTP API, in the shape of Laravel Cashier.

Inspired by Laravel Cashier, rebuilt natively in Rust. It covers customers, subscriptions, Checkout, the billing portal, invoices, and verified Stripe webhooks that dispatch framework events. This package is not affiliated with Laravel or with Stripe.

## Features

- Customers and subscriptions on Stripe, with trials, swaps, quantity changes, cancels, and resumes.
- Checkout sessions for subscriptions and one-time payments, with promotion codes.
- A billing portal session and invoice listing, newest first.
- Gating helpers (`subscribed`, `subscription_for`) and subscription status helpers.
- Verified Stripe webhooks with leased deduplication and fail-closed secrets.
- Idempotency keys on every mutating Stripe call.
- Metadata on customers, subscriptions, invoices, and Checkout sessions.
- Audit logging through the `log` facade, with secrets and payloads never logged.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["cashier"] }
```

```bash
# Or with cargo:
cargo add rupirate --features cashier
```

Examples use the facade paths (`rupirate::cashier::`). If you installed the crate directly, use `rupirate_cashier::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-cashier = "0.4.1"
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

Set `STRIPE_SECRET` and `STRIPE_WEBHOOK_SECRET` in the environment. No migration is needed: the package keeps no local subscription tables, and Stripe is the source of truth.

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

let cashier = resolve::<Cashier>().await?;

let customer = cashier.create_customer("ada@example.com", Some("Ada")).await?;
let subscription = cashier.subscribe(&customer.id, "price_pro_monthly").await?;
assert!(subscription.active());

let session = cashier.checkout(
    Some(&customer.id),
    "price_pro_monthly",
    1,
    "https://example.com/success",
    "https://example.com/cancel",
).await?;
// Redirect Ada to `session.url`, the hosted Checkout page.
```

## Configuration

| Env var | Default | Description |
|---|---|---|
| `STRIPE_SECRET` | _(empty)_ | Stripe secret key (`sk_test_...` / `sk_live_...`) |
| `STRIPE_WEBHOOK_SECRET` | _(empty)_ | Webhook endpoint secret (`whsec_...`) |
| `CASHIER_CURRENCY` | `usd` | Default currency |
| `CASHIER_WEBHOOK_TOLERANCE` | `300` | Max webhook timestamp age, in seconds |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-cashier/DOCUMENTATION.md) for the full guide.

## Limitations

- The package has never run against live Stripe. Idempotency is verified at the header level only, in tests.
- Webhook deduplication is verified on the `database` cache store only. The `redis` store is untested.
- Paddle is not included. This package is the Stripe path only.
- The package has never run in a real app.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-cashier/LICENSE).
