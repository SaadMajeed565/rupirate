# rupirate-cashier

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Customers](#customers)
- [Subscriptions](#subscriptions)
  - [Changing a subscription](#changing-a-subscription)
  - [Canceling and resuming](#canceling-and-resuming)
- [Subscription status](#subscription-status)
- [Checkout](#checkout)
- [Billing portal and invoices](#billing-portal-and-invoices)
- [Gating access](#gating-access)
- [Webhooks](#webhooks)
  - [Listening for events](#listening-for-events)
  - [Deduplication](#deduplication)
- [Idempotency keys](#idempotency-keys)
- [Metadata](#metadata)
- [Audit logging](#audit-logging)
- [Commands](#commands)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-cashier` gives your app subscriptions and billing on Stripe. You create customers, subscribe them to prices, send them to Checkout or the billing portal, list their invoices, and receive Stripe webhooks as framework events.

The service lives in `src/cashier.rs`, the Stripe client lives in `src/stripe.rs`, and the Stripe objects live in `src/models.rs`. The package has five core ideas:

- Stripe is the source of truth. The package keeps no local subscription tables. When you need to know whether a customer is subscribed, you ask Stripe, and the answer comes back as a Stripe object.
- A customer is the Stripe record. Your user model plugs into it through the `Billable` trait, which names the Stripe customer id and the contact details Stripe needs to create one.
- A subscription bills a price. It ties a customer to a price, such as `price_pro_monthly`, for a number of seats. It carries a status, and the status helpers answer the question your app usually asks: does this customer have access right now?
- A webhook tells you what changed. Stripe posts to your app when a payment fails or a subscription ends, and the package dispatches each verified webhook as a framework event.
- Money is in minor units. Amounts are in the currency's minor unit: cents for USD. An invoice `total` of `2000` is $20.00.

This guide uses one example throughout: a SaaS app with a Pro plan. Its user is Ada, with id `42` and email `ada@example.com`. The Pro plan bills monthly on the Stripe price `price_pro_monthly` ($20 a month) and yearly on `price_pro_yearly`. Swap in your own names, prices, and ids. The flow stays the same.

## Installation

The provider lives in `src/provider.rs`, and the config struct lives in `src/config.rs`.

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["cashier"] }
```

```bash
# Or with cargo:
cargo add rupirate --features cashier
```

Examples use the facade paths (`rupirate::cashier::`). If you installed the crate directly, use `rupirate_cashier::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-cashier = "0.4.1"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-cashier = { path = "../rupirate-cashier" }
```

Register the provider in your application:

```rust
use laravel::Application;
use rupirate::cashier::CashierServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(CashierServiceProvider);
});
```

The provider registers the `Cashier` service, the `POST /stripe/webhook` endpoint, and the `cashier:*` commands. Set `STRIPE_SECRET` (`sk_test_...` / `sk_live_...`) and `STRIPE_WEBHOOK_SECRET` (`whsec_...`) in the environment. No migration is needed: the package keeps no local subscription tables.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

The `Cashier` service and the `Billable` trait live in `src/cashier.rs`. Resolve the service first. Every call below uses it.

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

let cashier = resolve::<Cashier>().await?;
```

Your user model implements `Billable` to plug into Stripe:

```rust
use rupirate::cashier::Billable;

struct User {
    stripe_id: Option<String>,
    email: String,
    name: String,
}

impl Billable for User {
    fn stripe_customer_id(&self) -> Option<&str> { self.stripe_id.as_deref() }
    fn billable_email(&self) -> Option<&str> { Some(&self.email) }
    fn billable_name(&self) -> Option<&str> { Some(&self.name) }
}
```

Create Ada as a Stripe customer from her record:

```rust
let user = User { stripe_id: None, email: "ada@example.com".to_string(), name: "Ada".to_string() };
let customer = cashier.create_customer_for(&user).await?;
```

Save `customer.id` on Ada's record, so `stripe_customer_id()` returns it from then on. `create_customer_for` fails when the record has no email, because Stripe cannot take a customer without one.

## Customers

The customer methods live in `src/cashier.rs`, and the Stripe calls live in `src/stripe.rs`. You create a customer with an email and an optional name, fetch one by id, or update its email and name:

```rust
let customer = cashier.create_customer("ada@example.com", Some("Ada")).await?;
let same = cashier.customer(&customer.id).await?;
let updated = cashier.update_customer(&customer.id, Some("ada@new.com"), None).await?;
```

Pass `None` for a field you do not want to change. A call with no Stripe key configured fails with a clear message telling you to set `STRIPE_SECRET`.

| Method | What it does |
|---|---|
| `create_customer(email, name)` | Create a Stripe customer |
| `create_customer_for(billable)` | Create a Stripe customer from a `Billable` record; fails when the record has no email |
| `customer(customer_id)` | Retrieve a customer by id |
| `update_customer(customer_id, email, name)` | Update a customer's email and/or name |

## Subscriptions

The subscription methods live in `src/cashier.rs`, and the Stripe calls live in `src/stripe.rs`. Subscribe Ada to the monthly Pro price:

```rust
let subscription = cashier.subscribe(&customer.id, "price_pro_monthly").await?;
assert!(subscription.active());
```

`subscribe` creates one seat with no trial. For more seats or a trial, use `subscribe_with_trial`:

```rust
let trial = cashier.subscribe_with_trial(&customer.id, "price_pro_monthly", 3, 14).await?;
assert!(trial.on_trial());
```

The arguments are the customer id, the price id, the seat count, and the trial length in days. A negative quantity is rejected before any HTTP call is made. Fetch a subscription by id when you need it again:

```rust
let again = cashier.subscription(&subscription.id).await?;
```

| Method | What it does |
|---|---|
| `subscribe(customer_id, price_id)` | Subscribe to a price, one seat, no trial |
| `subscribe_with_trial(customer_id, price_id, quantity, trial_days)` | Subscribe with seats and a trial in days |
| `subscription(subscription_id)` | Retrieve a subscription by id |

### Changing a subscription

The change methods live in `src/cashier.rs`, and the proration choice lives in `src/stripe.rs` as `ProrationBehavior`. Ada upgrades to the yearly plan:

```rust
let swapped = cashier.swap_price(&subscription, "price_pro_yearly").await?;
```

`swap_price` and `set_quantity` change the subscription's first item. They prorate the change by default. For a specific item, use `swap_item_price` or `set_item_quantity` with a proration choice:

```rust
let item_id = &subscription.items.data[0].id;
let swapped = cashier.swap_item_price(&subscription, item_id, "price_pro_yearly", ProrationBehavior::AlwaysInvoice).await?;
let seated = cashier.set_item_quantity(&subscription, item_id, 5, ProrationBehavior::CreateProrations).await?;
```

The item id must belong to the subscription, or the call fails before any HTTP call is made. A quantity of `0` removes the item, per Stripe's semantics.

| `ProrationBehavior` | What Stripe does |
|---|---|
| `CreateProrations` (the default) | Prorate the change |
| `None` | Do not prorate; the change takes effect at the next invoice |
| `AlwaysInvoice` | Prorate and invoice the difference immediately |

### Canceling and resuming

Cancel Ada's subscription at the end of its period, or right now:

```rust
let cancelled = cashier.cancel_subscription(&subscription.id, true).await?;
assert!(cancelled.on_grace_period());
```

With `at_period_end` set to `true`, the subscription stays active until the current period ends. That is the grace period, and `on_grace_period()` says so. With `false`, the subscription ends immediately: the call sends a DELETE to Stripe. Ada can change her mind while the grace period runs:

```rust
let resumed = cashier.resume_subscription(&subscription.id).await?;
```

`resume_subscription` clears `cancel_at_period_end`, so the subscription bills again. It only makes sense for a subscription cancelled at period end.

## Subscription status

The status helpers live in `src/models.rs`, on `Subscription`. The status itself is Stripe's, parsed into `SubscriptionStatus`:

```rust
if subscription.active() {
    // Ada has access right now.
}
```

| Helper | Meaning |
|---|---|
| `active()` | Active or trialing: the customer has access |
| `on_trial()` | In its trial period |
| `cancelled()` | Status is cancelled |
| `on_grace_period()` | Cancelled at period end, but still paid up |
| `ended()` | Ended (or cancelled past its period end) |
| `past_due()` | Latest payment failed, Stripe retrying |
| `incomplete()` | First payment never completed |
| `recurring()` | Active or trialing, same as `active()` |
| `has_price(id)` / `price_ids()` | What the subscription bills |

`on_grace_period()` requires a current status. A subscription whose status is already cancelled is not on a grace period, even when `ended_at` is missing. A status Stripe added after this crate was written parses as `SubscriptionStatus::Unknown` instead of failing the webhook. None of the helpers treat it as current, so access stays off until the crate learns the new status.

## Checkout

The Checkout methods live in `src/cashier.rs`, and the options live in `src/stripe.rs` as `CheckoutOptions`. The usual path to a subscription is Checkout: Ada pays on Stripe's hosted page, and Stripe creates the subscription.

```rust
let session = cashier.checkout(
    Some(&customer.id),
    "price_pro_monthly",
    1,
    "https://example.com/success",
    "https://example.com/cancel",
).await?;
// Redirect Ada to `session.url`, the hosted Checkout page.
```

`session.url` is `Option<String>`: it is set when Stripe returns the hosted page URL. For a one-time payment instead of a subscription, use `checkout_payment`:

```rust
let session = cashier.checkout_payment(
    Some(&customer.id),
    "price_once",
    1,
    "https://example.com/success",
    "https://example.com/cancel",
).await?;
```

For promotion codes or an explicit mode, use `checkout_with_options` with a `CheckoutOptions` struct:

```rust
use rupirate::cashier::{CheckoutMode, CheckoutOptions};

let session = cashier.checkout_with_options(
    Some(&customer.id),
    "price_pro_monthly",
    1,
    "https://example.com/success",
    "https://example.com/cancel",
    CheckoutOptions { mode: CheckoutMode::Subscription, allow_promotion_codes: true },
).await?;
```

The default options are a subscription session without promotion codes. `success_url` and `cancel_url` must be absolute `http(s)` URLs: the crate validates them and fails with a clear message before any HTTP call is made, because Stripe rejects anything else.

| Method | What it does |
|---|---|
| `checkout(customer_id, price_id, quantity, success_url, cancel_url)` | Subscription Checkout session |
| `checkout_payment(customer_id, price_id, quantity, success_url, cancel_url)` | One-time payment Checkout session |
| `checkout_with_options(customer_id, price_id, quantity, success_url, cancel_url, options)` | Checkout session with the caller's mode and promotion-code choice |

## Billing portal and invoices

The portal and invoice methods live in `src/cashier.rs`, and the models live in `src/models.rs`. Ada manages billing herself through the portal:

```rust
let portal = cashier.billing_portal(&customer.id, "https://example.com/account").await?;
// Redirect Ada to `portal.url`, the hosted billing portal.
```

List her invoices, newest first, or fetch one by id:

```rust
let invoices = cashier.invoices(&customer.id, 10).await?;
let first = cashier.invoice(&invoices[0].id).await?;
```

`Invoice::paid()` and `Invoice::open()` read the invoice status. `Invoice::total_major()` divides the total by 100 for display only: never feed its result into arithmetic, because `f64` cannot represent most decimal amounts exactly. Use the raw `total` for any math. Zero-decimal currencies need the raw `total` too.

## Gating access

The gating methods live in `src/cashier.rs`. When Ada asks for a Pro page, ask Cashier:

```rust
let subscribed = cashier.subscribed(&user).await?;
if subscribed {
    // Ada may use the Pro pages.
}

let subscription = cashier.subscription_for(&user).await?;
```

`subscribed()` is `false` when Ada has no Stripe customer id, or no current subscription. `subscription_for()` returns the current subscription itself (active or trialing), or `None`. Use it when the page needs more than a yes or no, for example checking `subscription.has_price("price_pro_monthly")`. Both methods list up to 10 of the customer's subscriptions and take the first current one.

## Webhooks

The verification code lives in `src/webhook.rs`, the endpoint lives in `src/http.rs`, and the dispatch code lives in `src/cashier.rs` as `Cashier::handle_webhook`. The provider registers `POST /stripe/webhook` with no middleware group, so no CSRF token or session is involved. Stripe posts there, the package verifies the signature, and the event arrives in your app as a `WebhookReceived` framework event.

The route is throttled at 120 requests a minute per client IP, in its own bucket (`stripe-webhooks`). Over-limit requests get a 429, which Stripe retries.

Stripe signs every webhook with HMAC-SHA256 over the raw timestamp, a dot, and the raw payload bytes, using the endpoint secret. The signature arrives in the `Stripe-Signature` header as `t=<timestamp>,v1=<hex>`. Verification rejects a missing or stale timestamp (older than the configured tolerance) and any signature that does not match, so a forged webhook cannot reach your app. The comparison runs in constant time.

| Failure | Status | What happens |
|---|---|---|
| No webhook secret configured | 500 | The endpoint refuses to verify anything without one |
| Bad signature or stale timestamp | 400 | The webhook is rejected and nothing dispatches |
| Missing `Stripe-Signature` header or no body | 400 | The webhook is rejected and nothing dispatches |
| Verified payload with no event id | 400 | The dedup cannot work without an id |
| Verified payload with no `type` or no `data.object` | 400 | The event cannot be parsed |

> [!WARNING]
> An empty webhook secret fails closed with a 500. Set `STRIPE_WEBHOOK_SECRET` before you point Stripe at the endpoint, or every webhook is refused.

`verify_signature` and `verify_and_parse` are public, for apps that run their own endpoint instead of the built-in route.

### Listening for events

The event types live in `src/webhook.rs` as `WebhookEvent`. Listen for the dispatched event:

```rust
use laravel::event::{listener, Event};
use rupirate::cashier::{WebhookEvent, WebhookReceived};

#[listener]
pub async fn handle_subscription(event: Event<WebhookReceived>) -> laravel::Result<()> {
    if let WebhookEvent::SubscriptionDeleted(subscription) = &event.event {
        // Revoke access for `subscription.customer` ...
    }
    Ok(())
}
```

`SubscriptionCreated` confirms the subscription Checkout made. `SubscriptionDeleted` is the one that revokes access. The dispatched event carries the Stripe event id, so listeners can log it or dedup on it themselves: `event.id` is `Some("evt_...")`.

| Event | Stripe type |
|---|---|
| `CustomerCreated` / `CustomerUpdated` / `CustomerDeleted` | `customer.created` / `customer.updated` / `customer.deleted` |
| `SubscriptionCreated` / `SubscriptionUpdated` / `SubscriptionDeleted` | `customer.subscription.created` / `customer.subscription.updated` / `customer.subscription.deleted` |
| `InvoicePaid` | `invoice.paid` |
| `InvoicePaymentFailed` | `invoice.payment_failed` |
| `CheckoutSessionCompleted` | `checkout.session.completed` |
| `Unknown { kind, object }` | Any other type, with its type name and raw object |

Anything the package does not model arrives as `WebhookEvent::Unknown`, so no webhook is dropped silently.

### Deduplication

The dedup code lives in `src/cashier.rs` in `handle_webhook`. Stripe retries delivery, so the same verified event must not be dispatched twice. The handler claims the event id in the default cache store with a short "processing" lease (5 minutes), dispatches, then records it for 7 days. A duplicate delivery returns 200 without dispatching.

A crash during dispatch lets the lease expire, so Stripe's retry re-dispatches instead of losing the event. When a listener fails, the claim is released, so Stripe's retry re-fires. If the 7-day record cannot be stored after a successful dispatch, the event was still dispatched, so the handler logs a warning and carries on: the lease expires in minutes and a retry then re-dispatches.

> [!WARNING]
> The dedup is only as durable as the cache store. It needs a durable shared store: `database` or `redis` (`CACHE_STORE=database` or `CACHE_STORE=redis`).

Two stores must never back it. `memory` (the framework default) is per-process and lost on restart, so a deploy or a second server re-fires every retried webhook. The crate logs a warning once per process when the default store is `memory` or `discard`. `discard` stores nothing, so the handler refuses every webhook with a 500 instead of silently dropping it with a 200. `cache:clear` also wipes dedup state: after a flush, any Stripe retry inside the 7-day window re-fires.

## Idempotency keys

The idempotency code lives in `src/stripe.rs`, on `StripeClient`. Every mutating Stripe call (POST, DELETE) sends an `Idempotency-Key` header, so a lost response can be retried safely: Stripe returns the first call's result instead of running the operation twice. Each call gets a fresh key by default: 16 random bytes as 32 hex characters.

For a safe app-level retry, build a client with a fixed key once per logical operation and retry through it, so every attempt carries the same key:

```rust
let keyed = cashier.with_idempotency_key("order_42_subscribe");
// Retrying this call reuses the key, so Stripe will not create a
// second subscription.
let subscription = keyed.subscribe(&customer.id, "price_pro_monthly").await?;
```

A fresh key per attempt does not deduplicate app-level retries: the key must be the same across the attempts. `StripeClient::with_idempotency_key` does the same thing at the client level, for calls the `Cashier` service does not wrap.

## Metadata

The metadata maps live in `src/models.rs`, on `Customer`, `Subscription`, `Invoice`, and `CheckoutSession`. Each one carries Stripe's `metadata` map (`HashMap<String, String>`). It is the standard place to store the local user id, so a webhook listener can correlate an event without another Stripe call:

```rust
if let WebhookEvent::SubscriptionDeleted(subscription) = &event.event {
    let user_id = subscription.metadata.get("user_id");
}
```

Here `user_id` would be `"42"`, Ada's id. The app sets it when it creates the customer or the subscription, and the listener reads it back when the webhook arrives. A missing `metadata` field parses to an empty map.

## Audit logging

The logging calls live in `src/cashier.rs` and `src/webhook.rs`. The crate logs through the `log` facade. Webhook receipt (type and event id), duplicate drops, dispatch failures, and verification failures are logged. A missing webhook secret is logged as an error. Secrets and payloads are never logged.

To see the lines, configure a logger in the app. The `Cashier::from_config` constructor also logs a warning at startup when no webhook secret is set, so the misconfiguration is visible before the first webhook arrives.

## Commands

The command lives in `src/commands.rs`. `cashier:info` reports how Cashier is configured. It prints the currency, whether the Stripe key and the webhook secret are set, the webhook tolerance in seconds, the webhook dedup store, and the webhook endpoint. Secrets are never printed, only whether they are set.

| Command | What it does |
|---|---|
| `cashier:info` | Show currency, key and secret presence, webhook tolerance, dedup store, and endpoint |

## Configuration

The config struct lives in `src/config.rs` as `CashierConfig`. It is read from the environment when the provider's config hook runs, and apps override it in `src/config/` like any other section.

| Env var | Default | Description |
|---|---|---|
| `STRIPE_SECRET` | _(empty)_ | Stripe secret key (`sk_test_...` / `sk_live_...`) |
| `STRIPE_WEBHOOK_SECRET` | _(empty)_ | Webhook endpoint secret (`whsec_...`) |
| `CASHIER_CURRENCY` | `usd` | Default currency, as a three-letter code |
| `CASHIER_WEBHOOK_TOLERANCE` | `300` | Max webhook timestamp age, in seconds (Stripe's own default is 300) |

Every Stripe call sends the pinned API version `2025-08-27.basil` and the secret key as a Bearer token. Stripe's API is form-encoded: nested parameters use bracket keys such as `items[0][price]`. All Stripe ids are percent-encoded in URLs, so an id can never break out of its path segment or inject a query parameter. A failed call surfaces Stripe's own error message, with its type, instead of a bare status code (`Stripe (card_error): Your card was declined.`). All Stripe calls go through the framework's HTTP client, so `client::fake()` intercepts them in tests.

## Limitations

- The package has never run against live Stripe. Idempotency is verified at the header level only, in tests. No live Stripe call has confirmed that a retried request returns the first result.
- Webhook deduplication is verified on the `database` cache store only. The `redis` store is untested.
- Stripe is the source of truth: there are no local subscription tables, and no offline mode. Without a Stripe key every API call fails with a clear message.
- The webhook dedup lives in the default cache store, not a database table: it needs a durable shared store, and `cache:clear` wipes it.
- `swap_price` and `set_quantity` change the subscription's first item. Use `swap_item_price` or `set_item_quantity` for a specific item.
- Paddle is not included: this package is the Stripe path. A Paddle gateway would be a second client of the same shape.
- The package has never run in a real app.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-cashier/LICENSE).
