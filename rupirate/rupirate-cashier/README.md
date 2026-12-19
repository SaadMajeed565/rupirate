# rupirate-cashier

[![crates.io](https://img.shields.io/crates/v/rupirate-cashier.svg)](https://crates.io/crates/rupirate-cashier)
[![downloads](https://img.shields.io/crates/d/rupirate-cashier.svg)](https://crates.io/crates/rupirate-cashier)
[![license](https://img.shields.io/crates/l/rupirate-cashier.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-cashier/LICENSE)
[![docs.rs](https://docs.rs/rupirate-cashier/badge.svg)](https://docs.rs/rupirate-cashier)

Subscriptions and billing for Laravel Rust. One fluent billing API covers customers, subscriptions, Checkout, the customer portal, and invoices on Stripe or Paddle, and verified webhooks arrive in your app as framework events. Stripe is the default provider. Paddle, a merchant of record that handles sales tax and VAT and issues the invoices, sits behind the `paddle` feature in the same package. You select the provider with one environment variable and your billing code does not change.

## Features

- One concept API (`customers()`, `subscriptions()`, `checkout()`, `portal()`, `invoices()`, `webhooks()`) over Stripe or Paddle, selected by `CASHIER_PROVIDER`.
- Customers and subscriptions, with trials, price swaps, quantity changes, cancels, pauses (Paddle), and resumes.
- Checkout sessions for subscriptions and one-time payments, with promotion codes on Stripe.
- Customer portal sessions and invoice listing, newest first.
- Gating helpers (`subscriptions().is_subscribed(...)`) and subscription status helpers (`active()`, `on_trial()`, `on_grace_period()`, and more).
- Verified webhooks for both providers, with leased deduplication, fail-closed secrets, and request-based helpers for your own endpoint.
- Idempotency keys on every mutating Stripe call. Paddle has no such header, and the package says so instead of faking one.
- Typed `StripeClient` and `PaddleClient` escape hatches for provider-specific operations.
- No local subscription tables. The provider is the source of truth, so there is nothing to migrate.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["cashier"] }
# For Paddle as well (Stripe stays compiled in; CASHIER_PROVIDER picks at runtime):
# rupirate = { version = "0.5.1", features = ["cashier_paddle"] }
```

```bash
# Or with cargo:
cargo add rupirate --features cashier
```

Examples use the facade paths (`rupirate::cashier::`). If you installed the crate directly, use `rupirate_cashier::` instead.

Or install the crate directly. Stripe is the default Cargo feature:

```toml
[dependencies]
rupirate-cashier = "0.5.1"
# Both providers:
# rupirate-cashier = { version = "0.5.1", features = ["paddle"] }
# Paddle only, no Stripe code compiled in:
# rupirate-cashier = { version = "0.5.1", default-features = false, features = ["paddle"] }
```

At least one provider feature must be enabled. Enabling neither is a compile error that says so.

Register the provider:

```rust
use laravel::Application;
use rupirate::cashier::CashierServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(CashierServiceProvider);
});
```

The provider registers the `Cashier` service, the webhook endpoints for the compiled-in providers (`POST /stripe/webhook`, `POST /paddle/webhook`), and the `cashier:info` command. No migration is needed: the package keeps no local subscription tables.

For Stripe, set `STRIPE_SECRET` and `STRIPE_WEBHOOK_SECRET`. For Paddle, set `CASHIER_PROVIDER=paddle`, `PADDLE_API_KEY`, and `PADDLE_WEBHOOK_SECRET`, plus `PADDLE_SANDBOX=true` while building.

## Quick Start

Create a customer and send her to Checkout. The same calls bill through Stripe or Paddle, whichever `CASHIER_PROVIDER` selects:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn start_checkout() -> laravel::Result<String> {
    let cashier = resolve::<Cashier>().await?;

    let customer = cashier
        .customers()
        .create("ada@example.com", Some("Ada"))
        .await?;

    let session = cashier
        .checkout()
        .create(
            Some(&customer.id),
            "price_pro_monthly", // a Stripe price id, or a Paddle pri_... id
            1,
            "https://example.com/success",
            "https://example.com/cancel",
        )
        .await?;

    // Redirect Ada to this hosted Checkout page. The subscription
    // arrives by webhook once she pays.
    Ok(session.url.unwrap_or_default())
}
```

**Note:** On Paddle, subscriptions start at Checkout only. `subscriptions().create(...)` fails there with a pointer to Checkout, because Paddle collects the payment method itself as merchant of record. On Stripe it creates the subscription directly.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `CASHIER_PROVIDER` | `stripe` | Which provider bills: `stripe` or `paddle` |
| `STRIPE_SECRET` | _(empty)_ | Stripe secret key (`sk_test_...` / `sk_live_...`) |
| `STRIPE_WEBHOOK_SECRET` | _(empty)_ | Stripe webhook endpoint secret (`whsec_...`) |
| `PADDLE_API_KEY` | _(empty)_ | Paddle API key (`pdl_live_apikey_...` / `pdl_sdbx_apikey_...`) |
| `PADDLE_WEBHOOK_SECRET` | _(empty)_ | Paddle notification destination secret (`pdl_ntfset_...`) |
| `PADDLE_SANDBOX` | `false` | Call the Paddle sandbox API instead of live |
| `CASHIER_CURRENCY` | `usd` | Default currency, as a three-letter code |
| `CASHIER_WEBHOOK_TOLERANCE` | `300` | Max Stripe webhook timestamp age, in seconds |
| `PADDLE_WEBHOOK_TOLERANCE` | `5` | Max Paddle webhook timestamp age, in seconds |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-cashier/DOCUMENTATION.md) for the full guide: customers, subscriptions, Checkout, the portal, invoices, webhooks, events, the Paddle driver, commands, and the configuration and API references.

## Limitations

- Provider behavior is verified against HTTP fakes and mocks shaped like the documented Stripe and Paddle APIs. A live sandbox proof has not been run yet: the sandbox test harness is ready and waiting on sandbox keys, so no live Stripe or Paddle call has confirmed the drivers end to end. Stripe idempotency is verified at the header level only.
- Webhook deduplication needs a durable shared cache store (`database` or `redis`). On the default `memory` store it is per-process and lost on restart, and `cache:clear` wipes dedup state.
- Paddle has no idempotency-key header, so a retried mutating Paddle call can run twice. Paddle Checkout also needs a default payment link set in the Paddle dashboard before the hosted checkout URL is returned.
- There are no local subscription tables and no offline mode. The provider is the source of truth, and without an API key every billing call fails with a clear message.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-cashier/LICENSE).
