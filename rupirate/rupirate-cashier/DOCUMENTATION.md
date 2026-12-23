# rupirate-cashier

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Choosing a Provider](#choosing-a-provider)
- [Customers](#customers)
- [Subscriptions](#subscriptions)
  - [Creating a Subscription](#creating-a-subscription)
  - [Changing a Subscription](#changing-a-subscription)
  - [Canceling, Pausing, and Resuming](#canceling-pausing-and-resuming)
  - [Subscription Status](#subscription-status)
  - [Gating Access](#gating-access)
- [Checkout](#checkout)
- [Customer Portal](#customer-portal)
- [Invoices](#invoices)
- [Webhooks](#webhooks)
  - [The Built-In Endpoints](#the-built-in-endpoints)
  - [Your Own Endpoint](#your-own-endpoint)
  - [Verifying Without Dispatching](#verifying-without-dispatching)
  - [Deduplication](#deduplication)
- [Events](#events)
- [The Paddle Driver](#the-paddle-driver)
  - [Merchant-of-Record Differences](#merchant-of-record-differences)
  - [The PaddleClient Escape Hatch](#the-paddleclient-escape-hatch)
- [Idempotency Keys](#idempotency-keys)
- [Metadata](#metadata)
- [Audit Logging](#audit-logging)
- [Commands](#commands)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Cashier](#cashier)
  - [Concept Classes](#concept-classes)
  - [Models](#models)
  - [Webhook Functions](#webhook-functions)
  - [PaddleClient](#paddleclient)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-cashier` gives your Laravel Rust app subscriptions and billing on Stripe or Paddle, through one API. You create customers, subscribe them to prices, send them to Checkout or the customer portal, list their invoices, and receive webhooks as framework events. `CASHIER_PROVIDER` selects which provider bills. Your code does not change.

The package is split by concept. `Cashier` is the entry point, and each concern has its own class reached through an accessor: `customers()`, `subscriptions()`, `checkout()`, `portal()`, `invoices()`, and `webhooks()`. The concept classes and the `Billable` trait live in `src/cashier.rs`, the provider drivers live in `src/billing.rs`, the typed clients live in `src/stripe.rs` and `src/paddle.rs`, and the billing objects live in `src/models.rs`.

Five ideas carry the whole package:

- **The provider is the source of truth.** The package keeps no local subscription tables. When you need to know whether a customer is subscribed, you ask the provider, and the answer comes back as a billing object. There is nothing to migrate.
- **A customer is the provider record.** Your user model plugs into it through the `Billable` trait, which names the provider customer id and the contact details the provider needs to create one. Stripe ids (`cus_...`) and Paddle ids (`ctm_...`) are different namespaces, so a record that might bill through either keeps both.
- **A subscription bills a price.** It ties a customer to a price for a number of seats. It carries a status, and the status helpers answer the question your app usually asks: does this customer have access right now?
- **A webhook tells you what changed.** The provider posts to your app when a payment fails or a subscription ends. The package verifies the signature, deduplicates the delivery, and dispatches it as a framework event your listeners handle.
- **Money is in minor units.** Amounts are in the currency's minor unit: cents for USD. An invoice `total` of `2000` is $20.00. Times are Unix seconds.

Stripe is the default provider. Paddle is a merchant of record: it is the legal seller, it calculates, collects, and remits sales tax and VAT, it issues the invoices, and the customer pays Paddle, not you. That model differs from Stripe in a few places, and the package does not hide them: subscriptions start at Checkout, invoices are transactions, trials live on the price, and there is no idempotency-key header. Each section below calls out its provider differences. The typed clients (`StripeClient`, `PaddleClient`) are the escape hatches for provider-specific operations.

This guide uses one example throughout: a SaaS app with a Pro plan. Its user is Ada, with id `42` and email `ada@example.com`. The Pro plan bills monthly ($20 a month) and yearly. On Stripe the prices are `price_pro_monthly` and `price_pro_yearly`. On Paddle they are `pri_...` ids from your Paddle catalog. The examples write the Stripe ids. Swap in your own names, prices, and ids; the flow stays the same.

Examples use the facade paths (`rupirate::cashier::`). If you installed the crate directly, swap the prefix for `rupirate_cashier::` and every example works unchanged.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need). The `cashier` feature compiles Stripe in. The `cashier_paddle` feature adds the Paddle driver:

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["cashier"] }
# For Paddle as well (CASHIER_PROVIDER picks the provider at runtime):
# rupirate = { version = "0.6.0", features = ["cashier_paddle"] }
```

```bash
# Or with cargo:
cargo add rupirate --features cashier
```

Or install the crate directly. Stripe is the default Cargo feature, so a plain install bills through Stripe. Paddle is opt-in, and a Paddle-only build compiles no Stripe code:

```toml
[dependencies]
# Stripe (the default):
rupirate-cashier = "0.6.0"
# Both providers:
# rupirate-cashier = { version = "0.6.0", features = ["paddle"] }
# Paddle only:
# rupirate-cashier = { version = "0.6.0", default-features = false, features = ["paddle"] }
```

At least one provider feature must be enabled. Enabling neither is a compile error that says so.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::cashier::CashierServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(CashierServiceProvider);
});
```

The provider registers the `Cashier` service, the webhook endpoints for the compiled-in providers (`POST /stripe/webhook`, `POST /paddle/webhook`), and the `cashier:info` command. No migration is needed: the package keeps no local subscription tables, and there is no config file to publish. Configuration comes from the environment, as the next section shows.

## Getting Started

Set your provider's keys first. For Stripe:

```bash
STRIPE_SECRET=sk_test_...
STRIPE_WEBHOOK_SECRET=whsec_...
```

For Paddle, select the provider and set its keys. Use the sandbox while building:

```bash
CASHIER_PROVIDER=paddle
PADDLE_API_KEY=pdl_sdbx_apikey_...
PADDLE_WEBHOOK_SECRET=pdl_ntfset_...
PADDLE_SANDBOX=true
```

Your user model implements `Billable` to plug into billing. The trait names the provider customer id and the contact details the provider needs to create one:

```rust
use rupirate::cashier::Billable;

struct User {
    stripe_id: Option<String>,
    paddle_id: Option<String>,
    email: String,
    name: String,
}

impl Billable for User {
    fn stripe_customer_id(&self) -> Option<&str> {
        self.stripe_id.as_deref()
    }

    fn paddle_customer_id(&self) -> Option<&str> {
        self.paddle_id.as_deref()
    }

    fn billable_email(&self) -> Option<&str> {
        Some(&self.email)
    }

    fn billable_name(&self) -> Option<&str> {
        Some(&self.name)
    }
}
```

A Stripe-only record leaves `paddle_customer_id` at its default (`None`), and the reverse works too. Only `stripe_customer_id` and `billable_email` are required; the rest have defaults.

Now the full flow. Resolve the `Cashier` service, create Ada as a customer from her record, and send her to Checkout to subscribe to Pro monthly:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn subscribe_ada(user: &User) -> laravel::Result<String> {
    let cashier = resolve::<Cashier>().await?;

    // Create the provider customer from Ada's record. Save
    // `customer.id` on her record, in the column for the provider
    // that created it, so the matching `*_customer_id()` returns
    // it from then on.
    let customer = cashier.customers().create_for(user).await?;

    // Create a Checkout session for the Pro monthly price.
    let session = cashier
        .checkout()
        .create(
            Some(&customer.id),
            "price_pro_monthly",
            1,
            "https://example.com/success",
            "https://example.com/cancel",
        )
        .await?;

    // Redirect Ada to the hosted Checkout page. She pays there,
    // the provider creates the subscription, and your app learns
    // about it from the webhook (see Events).
    Ok(session.url.unwrap_or_default())
}
```

`create_for` fails when the record has no email, because neither provider takes a customer without one. `session.url` is `Option<String>`: on Stripe it is the hosted Checkout URL, and on Paddle it is the hosted checkout URL once a default payment link is set in the Paddle dashboard.

When Ada later asks for a Pro page, ask Cashier whether she is subscribed:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn can_use_pro(user: &User) -> laravel::Result<bool> {
    let cashier = resolve::<Cashier>().await?;
    cashier.subscriptions().is_subscribed(user).await
}
```

That is the whole loop: customer, Checkout, webhook, gate. The sections below cover each piece in full.

## Choosing a Provider

The selection lives in `src/config.rs` as `BillingProvider`, and the drivers live in `src/billing.rs`. Set `CASHIER_PROVIDER` to `stripe` (the default) or `paddle`, and set that provider's keys, as shown in Getting Started.

Paddle sandbox and live are separate environments with separate base URLs, API keys, customers, and webhook secrets. `PADDLE_SANDBOX=true` calls `sandbox-api.paddle.com`. Without it, calls go to `api.paddle.com`. A sandbox key is rejected by the live API, and the reverse.

Selecting a provider whose Cargo feature is not compiled in, or a name that is neither `stripe` nor `paddle`, makes every billing call fail with a clear error naming the problem. The package never silently bills through the other provider. Check the selection and whether its key is set at runtime:

```rust
use laravel::resolve;
use rupirate::cashier::{BillingProvider, Cashier};

async fn check_provider() -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;

    assert_eq!(cashier.provider(), BillingProvider::Stripe);
    assert!(cashier.configured()); // the selected provider's API key is set
    assert_eq!(cashier.currency(), "usd");
    Ok(())
}
```

The typed clients are the escape hatches. `cashier.client()` returns the `StripeClient` when the provider is Stripe and `None` otherwise. `cashier.paddle_client()` does the same for `PaddleClient`. Provider-specific operations (Paddle pause with a resume date, one-off charges, invoice PDFs, portal deep links) live there, typed and documented in The Paddle Driver below.

## Customers

The customer methods live in `src/cashier.rs` as `Customers`. You create a customer with an email and an optional name, fetch one by id, or update its email and name:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn manage_ada() -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;

    let customer = cashier
        .customers()
        .create("ada@example.com", Some("Ada"))
        .await?;
    let same = cashier.customers().get(&customer.id).await?;
    assert_eq!(same.email.as_deref(), Some("ada@example.com"));

    let updated = cashier
        .customers()
        .update(&customer.id, Some("ada@new.example.com"), None)
        .await?;
    assert_eq!(updated.email.as_deref(), Some("ada@new.example.com"));
    Ok(())
}
```

Pass `None` for a field you do not want to change. `create_for(billable)` creates the customer from a `Billable` record's email and name, as in Getting Started. A call with no API key configured fails with a clear message telling you which variable to set.

On Paddle, a second customer with the same email is rejected. Look the existing customer up instead of creating duplicates. Paddle customer ids are `ctm_...`; Stripe's are `cus_...`. The `Customer` model carries `id`, `email`, `name`, `created` (Unix seconds), and a `metadata` map.

| Method | What it does |
|---|---|
| `customers().create(email, name)` | Create a customer |
| `customers().create_for(billable)` | Create a customer from a `Billable` record; fails when the record has no email |
| `customers().get(customer_id)` | Retrieve a customer by id |
| `customers().update(customer_id, email, name)` | Update a customer's email and/or name |

## Subscriptions

The subscription methods live in `src/cashier.rs` as `Subscriptions`. This section covers creating, changing, canceling, pausing, and resuming a subscription, reading its status, and gating access on it.

### Creating a Subscription

On Stripe, subscribe Ada to the monthly Pro price directly:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn subscribe(customer_id: &str) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;

    // One seat, no trial.
    let subscription = cashier
        .subscriptions()
        .create(customer_id, "price_pro_monthly")
        .await?;
    assert!(subscription.active());
    assert!(subscription.has_price("price_pro_monthly"));

    // Three seats, with a 14-day trial.
    let trial = cashier
        .subscriptions()
        .create_with_trial(customer_id, "price_pro_monthly", 3, 14)
        .await?;
    assert!(trial.on_trial());
    Ok(())
}
```

The `create_with_trial` arguments are the customer id, the price id, the seat count, and the trial length in days. A negative quantity is rejected before any HTTP call is made.

On Paddle both calls fail, with a pointer to the alternative. Paddle is merchant of record and collects the payment method itself, so there is no create-subscription API call: a subscription starts when a checkout transaction for a recurring price is paid (see Checkout), and you read it from the `subscription.created` webhook. Trials live on the Paddle price, not on subscription creation: set the trial on the price in your Paddle catalog, then start the subscription through Checkout.

Fetch a subscription by id when you need it again, on either provider:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn fetch(subscription_id: &str) -> laravel::Result<bool> {
    let cashier = resolve::<Cashier>().await?;
    let subscription = cashier.subscriptions().get(subscription_id).await?;
    Ok(subscription.active())
}
```

| Method | What it does |
|---|---|
| `subscriptions().create(customer_id, price_id)` | Subscribe to a price, one seat, no trial. Stripe only; on Paddle use Checkout |
| `subscriptions().create_with_trial(customer_id, price_id, quantity, trial_days)` | Subscribe with seats and a trial in days. Stripe only; Paddle trials live on the price |
| `subscriptions().get(subscription_id)` | Retrieve a subscription by id |

### Changing a Subscription

Ada upgrades to the yearly plan and adds seats. `swap_price` and `set_quantity` change the subscription's first item and prorate the change by default:

```rust
use laravel::resolve;
use rupirate::cashier::{Cashier, Subscription};

async fn upgrade(subscription: &Subscription) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;

    let swapped = cashier
        .subscriptions()
        .swap_price(subscription, "price_pro_yearly")
        .await?;
    assert!(swapped.has_price("price_pro_yearly"));

    let seated = cashier.subscriptions().set_quantity(&swapped, 5).await?;
    assert_eq!(seated.items.data[0].quantity, 5);
    Ok(())
}
```

For a specific item, or a different proration choice, use `swap_item_price` or `set_item_quantity`. The proration choice lives in `src/models.rs` as `ProrationBehavior`:

```rust
use laravel::resolve;
use rupirate::cashier::{Cashier, ProrationBehavior, Subscription};

async fn change_item(subscription: &Subscription) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;
    let item_id = &subscription.items.data[0].id;

    let swapped = cashier
        .subscriptions()
        .swap_item_price(
            subscription,
            item_id,
            "price_pro_yearly",
            ProrationBehavior::AlwaysInvoice,
        )
        .await?;

    let seated = cashier
        .subscriptions()
        .set_item_quantity(
            &swapped,
            item_id,
            5,
            ProrationBehavior::CreateProrations,
        )
        .await?;
    assert_eq!(seated.items.data[0].quantity, 5);
    Ok(())
}
```

The item id must belong to the subscription, or the call fails before any HTTP call is made. A subscription with no items fails the same way. On Stripe a quantity of `0` removes the item. On Paddle an update names the full item list to keep, so the driver sends every other item unchanged; a quantity of `0` is rejected there, because removing an item on Paddle means leaving it out of the list. Paddle subscription items have no id of their own, so an item's `id` is its price id, and updates name items by price.

| `ProrationBehavior` | Stripe | Paddle (`proration_billing_mode`) |
|---|---|---|
| `CreateProrations` (the default) | Prorate the change | `prorated_immediately` |
| `None` | Do not prorate; the change takes effect at the next invoice | `do_not_bill` |
| `AlwaysInvoice` | Prorate and invoice the difference immediately | `full_immediately` |

Paddle's other two modes (`prorated_next_billing_period`, `full_next_billing_period`) are on the escape hatch as `PaddleProrationMode`, with `PaddleClient::update_subscription_items`. See The Paddle Driver.

### Canceling, Pausing, and Resuming

Cancel Ada's subscription at the end of its period, or right now:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn cancel(subscription_id: &str) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;

    // At period end: Ada keeps access until the period runs out.
    let cancelled = cashier.subscriptions().cancel(subscription_id, true).await?;
    assert!(cancelled.on_grace_period());
    Ok(())
}
```

With `at_period_end` set to `true`, the subscription stays active until the current period ends. That is the grace period, and `on_grace_period()` says so. With `false`, the subscription ends immediately. The same on both providers: on Paddle the period-end cancel is a scheduled change, and the mapped subscription reports `cancel_at_period_end`.

Ada can change her mind while the grace period runs:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn resume(subscription_id: &str) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;
    let resumed = cashier.subscriptions().resume(subscription_id).await?;
    assert!(resumed.active());
    assert!(!resumed.cancel_at_period_end);
    Ok(())
}
```

On Stripe, resume clears `cancel_at_period_end`. On Paddle, resume removes the scheduled cancellation, or resumes a paused subscription; the driver reads the current state to tell the two apart. A subscription that is neither paused nor scheduled to cancel fails with a clear error instead of a pointless API call. A canceled subscription cannot be resumed on either provider.

Pausing is a Paddle operation:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn pause(subscription_id: &str) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;

    // Pause at period end. Pass false to pause immediately.
    let paused = cashier.subscriptions().pause(subscription_id, true).await?;
    assert!(paused.paused());
    Ok(())
}
```

On Stripe, `pause` fails with a pointer to cancel-at-period-end plus resume. The Paddle escape hatch, `PaddleClient::pause_subscription`, also takes a `resume_at` date for an automatic resume, and `activate_subscription` ends a trial early by billing the first period now.

### Subscription Status

The status helpers live in `src/models.rs`, on `Subscription`. The status itself is the provider's, parsed into `SubscriptionStatus`:

```rust
use rupirate::cashier::Subscription;

fn has_access(subscription: &Subscription) -> bool {
    // Active or trialing: Ada has access right now.
    subscription.active()
}
```

| Helper | Meaning |
|---|---|
| `active()` | Active or trialing: the customer has access |
| `on_trial()` | In its trial period |
| `paused()` | Paused (a normal Paddle operation) |
| `cancelled()` | Status is cancelled |
| `on_grace_period()` | Cancelled at period end, but still paid up |
| `ended()` | Ended, or cancelled past its period end |
| `past_due()` | Latest payment failed, provider retrying |
| `incomplete()` | First payment never completed (Stripe) |
| `recurring()` | Active or trialing, same as `active()` |
| `has_price(id)` / `price_ids()` | What the subscription bills |

`on_grace_period()` requires a current status. A subscription whose status is already cancelled is not on a grace period, even when `ended_at` is missing. A status the provider added after this package was written parses as `SubscriptionStatus::Unknown` instead of failing the webhook. None of the helpers treat it as current, so access stays off until the package learns the new status.

### Gating Access

The gating methods live in `src/cashier.rs` on `Subscriptions`. When Ada asks for a Pro page, ask Cashier:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn gate(user: &User) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;

    let subscribed = cashier.subscriptions().is_subscribed(user).await?;
    if subscribed {
        // Ada may use the Pro pages.
    }

    // When the page needs more than a yes or no:
    if let Some(subscription) = cashier.subscriptions().for_billable(user).await? {
        assert!(subscription.active());
        let on_monthly = subscription.has_price("price_pro_monthly");
        let _ = on_monthly;
    }
    Ok(())
}
```

`is_subscribed()` is `false` when Ada has no customer id with the selected provider, or no current subscription. `for_billable()` returns the current subscription itself (active or trialing), or `None`. Both methods list up to 10 of the customer's subscriptions and take the first current one.

## Checkout

The Checkout methods live in `src/cashier.rs` as `Checkout`, and the options live in `src/models.rs` as `CheckoutOptions`. The usual path to a subscription is Checkout: Ada pays on the provider's hosted page, and the provider creates the subscription.

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn checkout(customer_id: &str) -> laravel::Result<String> {
    let cashier = resolve::<Cashier>().await?;

    let session = cashier
        .checkout()
        .create(
            Some(customer_id),
            "price_pro_monthly",
            1,
            "https://example.com/success",
            "https://example.com/cancel",
        )
        .await?;

    // Redirect Ada to the hosted Checkout page.
    Ok(session.url.unwrap_or_default())
}
```

Pass `None` as the customer id to let the provider create the customer at Checkout. `session.url` is `Option<String>`. The session also carries its `id`, the `customer` and `subscription` ids when the provider knows them, its `mode` (`subscription` or `payment`), and a `metadata` map.

For a one-time payment instead of a subscription, use `create_payment`. For promotion codes or an explicit mode, use `create_with_options`:

```rust
use laravel::resolve;
use rupirate::cashier::{Cashier, CheckoutMode, CheckoutOptions};

async fn checkout_with_options(customer_id: &str) -> laravel::Result<String> {
    let cashier = resolve::<Cashier>().await?;

    // One-time payment:
    let payment = cashier
        .checkout()
        .create_payment(
            Some(customer_id),
            "price_setup_fee",
            1,
            "https://example.com/success",
            "https://example.com/cancel",
        )
        .await?;

    // Subscription, with promotion codes allowed (Stripe):
    let session = cashier
        .checkout()
        .create_with_options(
            Some(customer_id),
            "price_pro_monthly",
            1,
            "https://example.com/success",
            "https://example.com/cancel",
            CheckoutOptions {
                mode: CheckoutMode::Subscription,
                allow_promotion_codes: true,
            },
        )
        .await?;

    let _ = payment;
    Ok(session.url.unwrap_or_default())
}
```

The default options are a subscription session without promotion codes. On Stripe, `success_url` and `cancel_url` must be absolute `http(s)` URLs. The package validates them, and the quantity, and fails with a clear message before any HTTP call is made.

On Paddle, Checkout is a transaction. `create` creates one for the price and returns its hosted checkout URL as the session URL. The same flow covers recurring and one-time prices, and whether a subscription results depends on whether the price recurs. Three differences to know:

- The URL is `None` until a default payment link is set under Paddle's checkout settings. Set one before you rely on the URL.
- There is no success or cancel redirect in the server API. `success_url` and `cancel_url` are accepted for API parity and not sent: Paddle has no such fields on a transaction, an abandoned checkout simply stays unpaid, and the post-payment redirect is `settings.successUrl` in Paddle.js on your payment-link page.
- There is no promotion-code toggle. `allow_promotion_codes` is rejected instead of ignored, because Paddle discounts are applied by discount id.

Paddle.js overlay checkout in the browser is the other half of a Paddle integration. This package is server-side: it creates the transaction, and your frontend can open the overlay with the transaction id from `PaddleClient::create_checkout_transaction`. That method also takes `custom_data`, which Paddle copies onto the subscription and later transactions, and an optional `checkout_url` override naming another approved payment-link page (the page that hosts Paddle.js, not a success page). See The Paddle Driver.

| Method | What it does |
|---|---|
| `checkout().create(customer_id, price_id, quantity, success_url, cancel_url)` | Subscription Checkout session |
| `checkout().create_payment(customer_id, price_id, quantity, success_url, cancel_url)` | One-time payment Checkout session |
| `checkout().create_with_options(customer_id, price_id, quantity, success_url, cancel_url, options)` | Checkout session with the caller's mode and promotion-code choice |

## Customer Portal

The portal methods live in `src/cashier.rs` as `Portal`. Ada manages billing herself through the hosted portal, where she can update her payment method and cancel:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn portal(customer_id: &str) -> laravel::Result<String> {
    let cashier = resolve::<Cashier>().await?;

    let session = cashier
        .portal()
        .create(customer_id, "https://example.com/account")
        .await?;

    // Redirect Ada to the hosted customer portal. She returns to
    // the account page when she leaves it.
    Ok(session.url)
}
```

On Paddle there is no return URL: the portal is Paddle-hosted end to end, and the session URL is the authenticated overview link. Portal links are temporary and sensitive on both providers: mint one per click and never store them. Per-subscription deep links (cancel, update payment method, view) are on the Paddle escape hatch, `PaddleClient::create_portal_session`.

## Invoices

The invoice methods live in `src/cashier.rs` as `Invoices`, and the model lives in `src/models.rs`. List Ada's invoices, newest first, or fetch one by id:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn invoices(customer_id: &str) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;

    let invoices = cashier.invoices().list(customer_id, 10).await?;
    for invoice in &invoices {
        // Amounts are minor units: 2000 is $20.00.
        println!("{}: {} {}", invoice.id, invoice.total, invoice.currency);
    }

    if let Some(first) = invoices.first() {
        let same = cashier.invoices().get(&first.id).await?;
        assert_eq!(same.id, first.id);
        let _paid = same.paid();
        let _open = same.open();
    }
    Ok(())
}
```

A list limit of `0` is rejected before any HTTP call is made. The `Invoice` model carries `id`, `customer`, `subscription`, `status`, `number`, `amount_due`, `amount_paid`, `total`, `currency`, `created`, the billing period, `hosted_invoice_url`, `invoice_pdf`, and a `metadata` map. `paid()` and `open()` read the status.

`Invoice::total_major()` divides the total by 100 for display only. Never feed its result into arithmetic, because `f64` cannot represent most decimal amounts exactly. Use the raw `total` for any math. Zero-decimal currencies need the raw `total` too.

On Paddle these are Ada's transactions, mapped into the invoice shape: Paddle issued the invoices as merchant of record, the total includes the tax Paddle calculated, and the status maps onto the unified vocabulary (`paid`, `open`, `void`). The invoice PDF URL is not in the list response. Fetch it per transaction with `PaddleClient::transaction_invoice_url`. The typed transaction itself, with its tax portion and raw object, is `PaddleTransaction`.

## Webhooks

The Stripe verification code lives in `src/webhook.rs`, the Paddle verification code lives in `src/paddle.rs`, the endpoints live in `src/http.rs`, and the dispatch code lives in `src/cashier.rs` on `Webhooks`. The provider posts to your app when something changes. The package verifies the signature, deduplicates the delivery, and dispatches it as a framework event:

```mermaid
sequenceDiagram
    participant Provider as Stripe or Paddle
    participant Route as POST /stripe/webhook or /paddle/webhook
    participant Cashier as cashier.webhooks()
    participant Cache as Default cache store
    participant App as Your listener
    Provider->>Route: Signed delivery (raw body + signature header)
    Route->>Cashier: handle_request / handle_paddle_request
    Cashier->>Cashier: Verify HMAC signature and timestamp
    Cashier->>Cache: Claim event id (5 minute processing lease)
    alt Duplicate delivery
        Cache-->>Cashier: Already claimed or done
        Cashier-->>Provider: 200, nothing dispatched
    else First delivery
        Cashier->>App: Dispatch WebhookReceived / PaddleWebhookReceived
        Cashier->>Cache: Record event id for 7 days
        Cashier-->>Provider: 200 Received
    end
```

### The Built-In Endpoints

The provider registers `POST /stripe/webhook` and `POST /paddle/webhook`, each when its feature is compiled in, with no middleware group, so no CSRF token or session is involved. Point your provider's webhook destination at the matching route and set the endpoint secret in the environment. That is the whole setup.

Both routes are throttled at 120 requests a minute per client network (IPv4 address, IPv6 /64), in their own buckets, so a flood costs one cache counter per request instead of an HMAC and a parse each. Over-limit requests get a 429, which the provider retries.

Stripe signs every webhook with HMAC-SHA256 over the raw timestamp, a dot, and the raw payload bytes, using the endpoint secret. The signature arrives in the `Stripe-Signature` header as `t=<timestamp>,v1=<hex>`. Paddle signs the raw timestamp, a colon, and the raw payload bytes, using the notification destination secret. Its signature arrives in the `Paddle-Signature` header as `ts=<timestamp>;h1=<hex>`, and more than one `h1` may be present during secret rotation; any match verifies. Both verifications reject a missing or stale timestamp and any signature that does not match, and both compare in constant time, so a forged webhook cannot reach your app.

A delivery for the provider your app does not bill through is rejected before any verification: a Stripe webhook to a Paddle app (or the reverse) is a 400, never verified against the wrong secret.

| Failure | Status | What happens |
|---|---|---|
| No webhook secret configured | 500 | The endpoint refuses to verify anything without one |
| Bad signature or stale timestamp | 400 | The webhook is rejected and nothing dispatches |
| Missing signature header or no body | 400 | The webhook is rejected and nothing dispatches |
| Verified payload with no event id | 400 | The deduplication cannot work without an id |
| Delivery for the other provider | 400 | Rejected before verification |

**Warning:** An empty webhook secret fails closed with a 500. Set `STRIPE_WEBHOOK_SECRET` or `PADDLE_WEBHOOK_SECRET` before you point the provider at the endpoint, or every webhook is refused. The package also logs a warning at startup when no secret is set for the selected provider.

Paddle's timestamp tolerance defaults to 5 seconds, matching Paddle's SDKs. Keep your server clock in sync, or raise `PADDLE_WEBHOOK_TOLERANCE`; the deduplication still absorbs replays inside the window. Stripe's defaults to 300 seconds.

### Your Own Endpoint

The request-based helpers live in `src/cashier.rs` on `Webhooks`. When you run your own endpoint instead of the built-in routes, hand the framework request over and the package reads the exact raw body and the signature header itself:

```rust
use laravel::container::Inject;
use laravel::http::{Request, Response};
use rupirate::cashier::Cashier;

pub async fn stripe_webhook(
    cashier: Inject<Cashier>,
    mut request: Request,
) -> laravel::Result<Response> {
    cashier.webhooks().handle_request(&mut request).await?;
    Ok(Response::new("Received"))
}
```

`handle_request` verifies with the configured secret, parses, deduplicates, and dispatches, exactly as the built-in route does. On Paddle the same handler calls `cashier.webhooks().handle_paddle_request(&mut request)`:

```rust
use laravel::container::Inject;
use laravel::http::{Request, Response};
use rupirate::cashier::Cashier;

pub async fn paddle_webhook(
    cashier: Inject<Cashier>,
    mut request: Request,
) -> laravel::Result<Response> {
    cashier.webhooks().handle_paddle_request(&mut request).await?;
    Ok(Response::new("Received"))
}
```

The signature is checked over the exact bytes the provider sent, never over a re-serialized body, so spacing and key order in the payload do not matter. In a handler the framework has already read the body. In middleware the helper reads it first, under the route's body limit. A missing signature header is a 400. A multipart body is refused with a 400: the framework does not keep multipart bodies as raw bytes, and Stripe and Paddle post JSON.

**Note:** Your own route does not get the built-in route's throttle. Add your own rate limiting if the endpoint needs it.

### Verifying Without Dispatching

To verify and parse without deduplication or dispatch, pass the request and your own secret and tolerance. The verify-only forms live in `src/webhook.rs` and `src/paddle.rs`:

```rust
use laravel::http::Request;
use rupirate::cashier::{verify_and_parse_paddle_request, verify_and_parse_request};

pub async fn inspect_stripe(request: &mut Request, secret: &str) -> laravel::Result<String> {
    let event = verify_and_parse_request(request, secret, 300).await?;
    Ok(event.kind().to_string())
}

pub async fn inspect_paddle(request: &mut Request, secret: &str) -> laravel::Result<String> {
    let event = verify_and_parse_paddle_request(request, secret, 5).await?;
    Ok(event.kind().to_string())
}
```

The byte-slice forms stay public for deliveries you already hold as bytes, from a queue or a test. `verify_signature` and `verify_and_parse` (Stripe) and `verify_paddle_signature` and `verify_and_parse_paddle` (Paddle) take `(payload, header, secret, tolerance_secs)`. The full path from bytes is `cashier.webhooks().handle(payload, signature)` for Stripe and `cashier.webhooks().handle_paddle(payload, signature)` for Paddle. The header names are exported as `STRIPE_SIGNATURE_HEADER` (`Stripe-Signature`) and `PADDLE_SIGNATURE_HEADER` (`Paddle-Signature`).

```rust
use rupirate::cashier::verify_and_parse;

fn inspect_bytes(payload: &[u8], signature: &str, secret: &str) -> laravel::Result<String> {
    let event = verify_and_parse(payload, signature, secret, 300)?;
    Ok(event.kind().to_string())
}
```

### Deduplication

The dedup code lives in `src/cashier.rs`, shared by both providers with identical semantics. Providers retry delivery, so the same verified event must not be dispatched twice. The handler claims the event id in the default cache store with a short processing lease (5 minutes), dispatches, then records it for 7 days. A duplicate delivery returns 200 without dispatching. Stripe keys keep their original shape (`cashier:webhook:{id}`). Paddle keys are namespaced (`cashier:webhook:paddle:{id}`), so the two providers' ids can never collide in one store.

A crash during dispatch lets the lease expire, so the provider's retry re-dispatches instead of losing the event. When a listener fails, the claim is released, so the retry re-fires. If the 7-day record cannot be stored after a successful dispatch, the event was still dispatched, so the handler logs a warning and carries on: the lease expires in minutes and a retry then re-dispatches.

**Warning:** The dedup is only as durable as the cache store. It needs a durable shared store: `database` or `redis` (`CACHE_STORE=database` or `CACHE_STORE=redis`).

Two stores must never back it. `memory` (the framework default) is per-process and lost on restart, so a deploy or a second server re-fires every retried webhook. The package logs a warning once per process when the default store is `memory` or `discard`. `discard` stores nothing, so the handler refuses every webhook with a 500 instead of silently dropping it with a 200. `cache:clear` also wipes dedup state: after a flush, any retry inside the 7-day window re-fires.

## Events

A verified webhook dispatches as a framework event. The Stripe event types live in `src/webhook.rs` as `WebhookEvent`, and the Paddle ones live in `src/paddle.rs` as `PaddleWebhookEvent`. Listen for the dispatched event and keep Ada's access in sync:

```rust
use laravel::event::{listener, Event};
use rupirate::cashier::{WebhookEvent, WebhookReceived};

#[listener]
pub async fn handle_stripe_webhook(event: Event<WebhookReceived>) -> laravel::Result<()> {
    match &event.event {
        WebhookEvent::SubscriptionCreated(subscription)
        | WebhookEvent::SubscriptionUpdated(subscription) => {
            // Grant or refresh access for `subscription.customer`
            // while `subscription.active()` is true.
            let _ = subscription.active();
        }
        WebhookEvent::SubscriptionDeleted(subscription) => {
            // Revoke access for `subscription.customer`.
            let _ = &subscription.customer;
        }
        WebhookEvent::InvoicePaymentFailed(invoice) => {
            // Tell `invoice.customer` their payment failed.
            let _ = &invoice.customer;
        }
        _ => {}
    }
    Ok(())
}
```

On Paddle the same listener shape takes `PaddleWebhookReceived`, and the subscription arrives mapped into the same `Subscription` model:

```rust
use laravel::event::{listener, Event};
use rupirate::cashier::{PaddleWebhookEvent, PaddleWebhookReceived};

#[listener]
pub async fn handle_paddle_webhook(
    event: Event<PaddleWebhookReceived>,
) -> laravel::Result<()> {
    match &event.event {
        PaddleWebhookEvent::SubscriptionCreated(subscription)
        | PaddleWebhookEvent::SubscriptionUpdated(subscription) => {
            // Grant or refresh access for `subscription.customer`
            // while `subscription.active()` is true. A scheduled
            // cancellation arrives here with
            // `cancel_at_period_end` set.
            let _ = subscription.active();
        }
        PaddleWebhookEvent::SubscriptionCanceled(subscription) => {
            // Revoke access for `subscription.customer`.
            let _ = &subscription.customer;
        }
        PaddleWebhookEvent::TransactionPaymentFailed(transaction) => {
            // Tell the customer their payment failed.
            let _ = &transaction.customer_id;
        }
        _ => {}
    }
    Ok(())
}
```

The dispatched event carries the provider event id (`event.id`), so listeners can log it, correlate on it, or dedup on it themselves. It is always set for events the built-in routes dispatch. `event.event.kind()` returns the provider's type name, such as `customer.subscription.deleted`.

| Stripe variant | Stripe type |
|---|---|
| `CustomerCreated` / `CustomerUpdated` / `CustomerDeleted` | `customer.created` / `customer.updated` / `customer.deleted` |
| `SubscriptionCreated` / `SubscriptionUpdated` / `SubscriptionDeleted` | `customer.subscription.created` / `customer.subscription.updated` / `customer.subscription.deleted` |
| `InvoicePaid` | `invoice.paid` |
| `InvoicePaymentFailed` | `invoice.payment_failed` |
| `CheckoutSessionCompleted` | `checkout.session.completed` |
| `Unknown { kind, object }` | Any other type, with its type name and raw object |

| Paddle variant | Paddle type |
|---|---|
| `CustomerCreated` / `CustomerUpdated` | `customer.created` / `customer.updated` |
| `SubscriptionCreated` / `SubscriptionTrialing` / `SubscriptionActivated` | `subscription.created` / `subscription.trialing` / `subscription.activated` |
| `SubscriptionUpdated` / `SubscriptionPaused` / `SubscriptionResumed` | `subscription.updated` / `subscription.paused` / `subscription.resumed` |
| `SubscriptionPastDue` / `SubscriptionCanceled` | `subscription.past_due` / `subscription.canceled` |
| `TransactionPaid` / `TransactionCompleted` / `TransactionBilled` | `transaction.paid` / `transaction.completed` / `transaction.billed` |
| `TransactionPaymentFailed` / `TransactionPastDue` | `transaction.payment_failed` / `transaction.past_due` |
| `Unknown { kind, data }` | Any other type, with its type name and raw data |

Anything the package does not model arrives as `Unknown`, so no webhook is dropped silently. On Paddle, grant access from `transaction.completed` or `subscription.created`, and keep it in sync from `subscription.updated`: a scheduled cancellation arrives as an update with `cancel_at_period_end` set, and `subscription.canceled` fires when it takes effect.

## The Paddle Driver

The Paddle driver lives in `src/paddle.rs`, behind the `paddle` Cargo feature (the facade's `cashier_paddle` feature). Enable the feature, set `CASHIER_PROVIDER=paddle` with `PADDLE_API_KEY` and `PADDLE_WEBHOOK_SECRET`, and the concept API bills through Paddle. Responses map into the same `Customer`, `Subscription`, `Invoice`, `CheckoutSession`, and `PortalSession` models: amounts arrive as strings in minor units and become `i64` minor units, times arrive as RFC 3339 and become Unix seconds, and `custom_data` becomes `metadata`.

### Merchant-of-Record Differences

Paddle is the legal seller. It calculates, collects, and remits sales tax and VAT, it issues the invoices, and the customer pays Paddle, not you. Where that model genuinely differs from Stripe, the unified call surfaces the difference instead of faking it:

| Area | Stripe | Paddle |
|---|---|---|
| Starting a subscription | `subscriptions().create(...)` creates it directly | Starts at Checkout only; `create` and `create_with_trial` fail with a pointer to Checkout |
| Trials | Trial length on subscription creation | Trial lives on the price in your Paddle catalog |
| Checkout | Hosted session with success and cancel redirects | A transaction with a hosted checkout URL; no server-side redirects, and the success redirect is Paddle.js configuration |
| Promotion codes | `allow_promotion_codes` at Checkout | Rejected; discounts are applied by discount id |
| Invoices | Stripe invoices with hosted page and PDF URLs | Transactions mapped to invoices; the Paddle-issued PDF comes from `transaction_invoice_url` |
| Pausing | `pause` fails with a pointer to cancel plus resume | `subscriptions().pause(...)` pauses, at period end or immediately |
| Idempotency | `Idempotency-Key` header on mutating calls | No such header; `with_idempotency_key` logs a warning and changes nothing |
| Portal | Session with a return URL | Authenticated overview link, no return URL; deep links on the escape hatch |
| Customer email | Duplicates allowed | A second customer with the same email is rejected |

### The PaddleClient Escape Hatch

Provider-specific operations live on the typed `PaddleClient`, reached through `cashier.paddle_client()` when the provider is Paddle. Pause with an automatic resume date, end a trial early, or undo a scheduled change:

```rust
use laravel::resolve;
use rupirate::cashier::{Cashier, PaddleEffectiveFrom};

async fn paddle_lifecycle(subscription_id: &str) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;
    let paddle = cashier
        .paddle_client()
        .expect("this app bills through Paddle");

    // Pause at period end, resuming automatically on 2027-01-01.
    let paused = paddle
        .pause_subscription(
            subscription_id,
            PaddleEffectiveFrom::NextBillingPeriod,
            Some("2027-01-01T00:00:00Z"),
        )
        .await?;
    let _ = paused;

    // Remove a scheduled pause or cancellation instead:
    let resumed = paddle.remove_scheduled_change(subscription_id).await?;
    assert!(resumed.active());
    Ok(())
}
```

`activate_subscription(subscription_id)` ends a trial now: Paddle bills the first period and starts the billing cycle. `resume_subscription(subscription_id)` resumes a paused subscription. A canceled subscription cannot be resumed; resuming one whose cancel is merely scheduled is `remove_scheduled_change`.

Charge a subscription once, on top of its recurring billing, for add-ons and overages:

```rust
use laravel::resolve;
use rupirate::cashier::{Cashier, PaddleEffectiveFrom, PaddleSubscriptionItem};

async fn charge_addon(subscription_id: &str) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;
    let paddle = cashier
        .paddle_client()
        .expect("this app bills through Paddle");

    let transaction = paddle
        .create_subscription_charge(
            subscription_id,
            &[PaddleSubscriptionItem {
                price_id: "pri_addon".to_string(),
                quantity: 2,
            }],
            PaddleEffectiveFrom::Immediately,
        )
        .await?;
    println!("charged in transaction {}", transaction.id);
    Ok(())
}
```

Replace a subscription's items with the full list to keep, using Paddle's complete proration modes. An item left out of the list is removed:

```rust
use laravel::resolve;
use rupirate::cashier::{Cashier, PaddleProrationMode, PaddleSubscriptionItem};

async fn replace_items(subscription_id: &str) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;
    let paddle = cashier
        .paddle_client()
        .expect("this app bills through Paddle");

    let updated = paddle
        .update_subscription_items(
            subscription_id,
            &[PaddleSubscriptionItem {
                price_id: "pri_pro_yearly".to_string(),
                quantity: 1,
            }],
            PaddleProrationMode::ProratedNextBillingPeriod,
        )
        .await?;
    assert!(updated.has_price("pri_pro_yearly"));
    Ok(())
}
```

Create a checkout transaction directly when you need `custom_data` or a payment-link override. Paddle copies `custom_data` onto the subscription and later transactions, where it arrives as `metadata`. This example uses `serde_json::json!` to build the value:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;
use serde_json::json;

async fn paddle_checkout(customer_id: &str) -> laravel::Result<String> {
    let cashier = resolve::<Cashier>().await?;
    let paddle = cashier
        .paddle_client()
        .expect("this app bills through Paddle");

    let transaction = paddle
        .create_checkout_transaction(
            Some(customer_id),
            "pri_pro_monthly",
            1,
            None, // default payment link from Paddle's checkout settings
            Some(json!({ "user_id": "42" })),
        )
        .await?;

    // Send Ada to the hosted checkout URL, or open Paddle.js
    // overlay checkout in the browser with `transaction.id`.
    Ok(transaction.checkout_url.unwrap_or_default())
}
```

Mint a portal session with per-subscription deep links, and fetch the Paddle-issued invoice PDF for a transaction:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn paddle_portal_and_invoice(
    customer_id: &str,
    subscription_id: &str,
    transaction_id: &str,
) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;
    let paddle = cashier
        .paddle_client()
        .expect("this app bills through Paddle");

    // At most 25 subscription ids, each belonging to the customer.
    // The links are temporary and sensitive: mint per click.
    let session = paddle
        .create_portal_session(customer_id, &[subscription_id])
        .await?;
    println!("portal: {}", session.overview_url);
    for links in &session.subscriptions {
        println!("cancel: {}", links.cancel_url);
        println!("update payment method: {}", links.update_payment_method_url);
        println!("view: {}", links.view_url);
    }

    // The invoice PDF Paddle issued. The link expires after an
    // hour, and Paddle is the seller on the invoice.
    let pdf_url = paddle.transaction_invoice_url(transaction_id).await?;
    println!("invoice PDF: {pdf_url}");
    Ok(())
}
```

The invoice PDF is available for `completed` transactions (and `billed` manually-collected ones), never for zero-value ones. The typed transaction list is `list_transactions(customer_id, limit)` and `get_transaction(transaction_id)`, returning `PaddleTransaction` with its `status`, `grand_total`, `tax`, `invoice_number`, `checkout_url`, `metadata`, and the `raw` object for fields the struct does not model. `transaction.paid()` is true for `paid` and `completed` transactions. A `billed` transaction is an issued invoice, not a payment.

You can also build a Paddle service by hand, for a second Paddle account or a test: `Cashier::paddle(PaddleClient::with_environment(api_key, PaddleEnvironment::Sandbox), config)`. The Stripe equivalent is `Cashier::new(StripeClient::new(secret_key), config)`, and `Cashier::from_config(&config)` builds either from a `CashierConfig`.

## Idempotency Keys

The idempotency code lives in `src/stripe.rs`, on `StripeClient`. Every mutating Stripe call (POST, DELETE) sends an `Idempotency-Key` header, so a lost response can be retried safely: Stripe returns the first call's result instead of running the operation twice. Each call gets a fresh key by default: 16 random bytes as 32 hex characters.

For a safe app-level retry, build a service with a fixed key once per logical operation and retry through it, so every attempt carries the same key:

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

async fn subscribe_once(customer_id: &str) -> laravel::Result<()> {
    let cashier = resolve::<Cashier>().await?;

    let keyed = cashier.with_idempotency_key("order_42_subscribe");
    // Retrying this call through `keyed` reuses the key, so
    // Stripe does not create a second subscription.
    let subscription = keyed
        .subscriptions()
        .create(customer_id, "price_pro_monthly")
        .await?;
    assert!(subscription.active());
    Ok(())
}
```

A fresh key per attempt does not deduplicate app-level retries: the key must be the same across the attempts. `StripeClient::with_idempotency_key` does the same thing at the client level, and the key carries into every concept class built from the keyed service.

Paddle has no idempotency-key header. On Paddle, `with_idempotency_key` returns an unchanged clone and logs a warning: a retried mutating Paddle call can run twice, and the package says so instead of sending a header Paddle would ignore. Design Paddle retries accordingly: read the current state before repeating a change, and lean on webhook deduplication for the effects.

## Metadata

The metadata maps live in `src/models.rs`, on `Customer`, `Subscription`, `Invoice`, and `CheckoutSession`. Each one carries a `metadata` map (`HashMap<String, String>`). It is the standard place to store the local user id, so a webhook listener can correlate an event without another provider call:

```rust
use laravel::event::{listener, Event};
use rupirate::cashier::{WebhookEvent, WebhookReceived};

#[listener]
pub async fn correlate(event: Event<WebhookReceived>) -> laravel::Result<()> {
    if let WebhookEvent::SubscriptionDeleted(subscription) = &event.event {
        // Ada's local id, stored as metadata on the subscription.
        let user_id = subscription.metadata.get("user_id");
        let _ = user_id;
    }
    Ok(())
}
```

Here `user_id` would be `"42"`, Ada's id. On Paddle the map comes from `custom_data`: string values pass through, and any other JSON value is stored as its JSON text, so nothing is silently dropped. `custom_data` set on a checkout transaction is copied by Paddle onto the subscription and later transactions. A missing metadata field parses to an empty map.

**Note:** The concept API reads metadata; it does not write it. Set Paddle `custom_data` through `create_checkout_transaction`, and set Stripe metadata in the Stripe dashboard or through your own API calls.

## Audit Logging

The logging calls live in `src/cashier.rs`, `src/webhook.rs`, and `src/paddle.rs`. The package logs through the `log` facade. Webhook receipt (type and event id), duplicate drops, dispatch failures, verification failures, and provider-confusion rejections are logged. A missing webhook secret is logged as an error, and `Cashier::from_config` logs a warning at startup when no secret is set for the selected provider, so the misconfiguration is visible before the first webhook arrives. Secrets and payloads are never logged, and the clients' `Debug` output redacts their keys.

To see the lines, configure a logger in your app.

## Commands

The command lives in `src/commands.rs`. `cashier:info` reports how Cashier is configured: the selected provider, the currency, whether that provider's API key and webhook secret are set, the webhook tolerance in seconds, the webhook dedup store, and the webhook endpoint. On Paddle it also reports whether the sandbox API is in use. Secrets are never printed, only whether they are set.

| Command | What it does |
|---|---|
| `cashier:info` | Show provider, currency, key and secret presence, webhook tolerance, dedup store, and endpoint |

Run it after changing provider configuration to confirm the app sees what you set.

## Configuration

The config struct lives in `src/config.rs` as `CashierConfig`. It is read from the environment when the provider's config hook runs, and apps override it in `src/config/` like any other section. Every option:

| Env var | Default | Effect |
|---|---|---|
| `CASHIER_PROVIDER` | `stripe` | Which provider bills: `stripe` or `paddle`. Any other value, or a provider whose feature is not compiled in, fails every billing call with a clear error |
| `STRIPE_SECRET` | _(empty)_ | Stripe secret key (`sk_test_...` / `sk_live_...`). Empty means every Stripe call fails, naming the variable |
| `STRIPE_WEBHOOK_SECRET` | _(empty)_ | Stripe webhook endpoint secret (`whsec_...`). Empty means the webhook endpoint refuses every webhook with a 500 |
| `PADDLE_API_KEY` | _(empty)_ | Paddle API key (`pdl_live_apikey_...` / `pdl_sdbx_apikey_...`). A sandbox key only works against the sandbox API, and a live key only against live |
| `PADDLE_WEBHOOK_SECRET` | _(empty)_ | Paddle notification destination secret (`pdl_ntfset_...`). Each destination has its own secret. Empty fails closed, as on Stripe |
| `PADDLE_SANDBOX` | `false` | Call the Paddle sandbox API (`sandbox-api.paddle.com`) instead of live (`api.paddle.com`) |
| `CASHIER_CURRENCY` | `usd` | Default currency, as a three-letter code. Reported by `cashier.currency()` and `cashier:info` |
| `CASHIER_WEBHOOK_TOLERANCE` | `300` | Max Stripe webhook timestamp age, in seconds, before its signature is rejected |
| `PADDLE_WEBHOOK_TOLERANCE` | `5` | Max Paddle webhook timestamp age, in seconds. Raise it only if your server clock cannot stay in sync |

Building a `CashierConfig` by hand, use `..Default::default()` for the fields you do not set. The defaults are the documented defaults above, not empty strings:

```rust
use rupirate::cashier::{Cashier, CashierConfig};

fn stripe_cashier(secret_key: String, webhook_secret: String) -> Cashier {
    Cashier::from_config(&CashierConfig {
        secret_key,
        webhook_secret,
        ..Default::default()
    })
}
```

Every Stripe call sends the pinned API version `2025-08-27.basil` and the secret key as a Bearer token. Stripe's API is form-encoded: nested parameters use bracket keys such as `items[0][price]`. Every Paddle call sends `Paddle-Version: 1` and the API key as a Bearer token, and Paddle's API is JSON with a `{data, meta}` envelope. All ids are percent-encoded in URLs, so an id can never break out of its path segment or inject a query parameter. A failed call surfaces the provider's own error (for example `Stripe (card_error): Your card was declined.`) instead of a bare status code, and never the API key. All calls go through the framework's HTTP client, so `client::fake()` intercepts them in your tests.

## API Reference

### Cashier

`Cashier` is the entry point. It is `Clone`, and each concept class holds a clone, so a concept value can be stored and reused.

| Method | What it does |
|---|---|
| `Cashier::from_config(&config)` | Build from a `CashierConfig`; `CASHIER_PROVIDER` selects the provider |
| `Cashier::new(client, config)` | A Stripe service on a `StripeClient` (Stripe feature) |
| `Cashier::paddle(client, config)` | A Paddle service on a `PaddleClient` (Paddle feature) |
| `customers()` / `subscriptions()` / `checkout()` / `portal()` / `invoices()` / `webhooks()` | The concept classes |
| `provider()` | The selected `BillingProvider` |
| `configured()` | Whether the selected provider's API key is set and its feature is compiled in |
| `currency()` | The configured default currency |
| `client()` | `Option<&StripeClient>`, the Stripe escape hatch |
| `paddle_client()` | `Option<&PaddleClient>`, the Paddle escape hatch |
| `with_idempotency_key(key)` | A service whose mutating Stripe calls carry `key`; a logged no-op on Paddle |

The pre-0.5.0 flat methods (`create_customer`, `subscribe`, `cancel_subscription`, and the rest) remain as deprecated aliases delegating to their concept class, with the replacement named in the deprecation warning. Two are gone instead of deprecated, because their names are now the accessors: `checkout(...)` is `checkout().create(...)` and `invoices(...)` is `invoices().list(...)`. New code uses the concept classes.

### Concept Classes

| Class | Methods |
|---|---|
| `Customers` | `create`, `create_for`, `get`, `update` |
| `Subscriptions` | `create`, `create_with_trial`, `get`, `cancel`, `resume`, `pause`, `swap_price`, `swap_item_price`, `set_quantity`, `set_item_quantity`, `is_subscribed`, `for_billable` |
| `Checkout` | `create`, `create_payment`, `create_with_options` |
| `Portal` | `create` |
| `Invoices` | `list`, `get` |
| `Webhooks` | `handle`, `handle_request` (Stripe feature); `handle_paddle`, `handle_paddle_request` (Paddle feature) |

`Billable` is the trait your user model implements: `stripe_customer_id` and `billable_email` are required; `paddle_customer_id`, `billable_name`, `billing_customer_id`, `has_stripe_id`, and `has_paddle_id` have defaults.

### Models

| Type | Fields and helpers |
|---|---|
| `Customer` | `id`, `email`, `name`, `created`, `metadata` |
| `Subscription` | `id`, `customer`, `status`, `current_period_start`, `current_period_end`, `trial_start`, `trial_end`, `cancel_at_period_end`, `canceled_at`, `ended_at`, `metadata`, `items`; helpers `active`, `on_trial`, `cancelled`, `on_grace_period`, `ended`, `paused`, `past_due`, `incomplete`, `recurring`, `has_price`, `price_ids` |
| `SubscriptionStatus` | `Incomplete`, `IncompleteExpired`, `Trialing`, `Active`, `PastDue`, `Canceled`, `Unpaid`, `Paused`, `Unknown` |
| `SubscriptionItem` | `id`, `price`, `quantity`. On Paddle the item `id` is its price id |
| `Price` | `id`, `unit_amount`, `currency`, `recurring` (`interval`, `interval_count`) |
| `Invoice` | `id`, `customer`, `subscription`, `status`, `number`, `amount_due`, `amount_paid`, `total`, `currency`, `created`, `period_start`, `period_end`, `hosted_invoice_url`, `invoice_pdf`, `metadata`; helpers `paid`, `open`, `total_major` |
| `CheckoutSession` | `id`, `url`, `customer`, `subscription`, `mode`, `metadata` |
| `PortalSession` | `id`, `url`, `customer` |
| `CheckoutOptions` | `mode` (`CheckoutMode::Subscription` or `Payment`), `allow_promotion_codes` |
| `ProrationBehavior` | `CreateProrations` (default), `None`, `AlwaysInvoice` |
| `BillingProvider` | `Stripe` (default), `Paddle`; `as_str`, `parse` |
| `CashierConfig` | One field per env var in Configuration; `billing_provider()` parses the selection or errors |

Amounts are minor units and times are Unix seconds throughout. On Paddle, `Subscription::trial_start` and `trial_end` are `None` (trials live on the price), and a mapped `Invoice` has no `hosted_invoice_url` or `invoice_pdf` (fetch the PDF with `transaction_invoice_url`).

### Webhook Functions

| Function | What it does |
|---|---|
| `verify_signature(payload, header, secret, tolerance_secs)` | Verify a Stripe signature only (Stripe feature) |
| `verify_and_parse(payload, header, secret, tolerance_secs)` | Verify and parse a Stripe webhook into `WebhookEvent` |
| `verify_and_parse_request(&mut request, secret, tolerance_secs)` | The same, reading body and header from the framework request |
| `verify_paddle_signature(payload, header, secret, tolerance_secs)` | Verify a Paddle signature only (Paddle feature) |
| `verify_and_parse_paddle(payload, header, secret, tolerance_secs)` | Verify and parse a Paddle webhook into `PaddleWebhookEvent` |
| `verify_and_parse_paddle_request(&mut request, secret, tolerance_secs)` | The same, from the framework request |
| `WebhookEvent::from_json(&value)` / `PaddleWebhookEvent::from_json(&value)` | Parse an already-verified body |
| `STRIPE_SIGNATURE_HEADER` / `PADDLE_SIGNATURE_HEADER` | The signature header names |

### PaddleClient

All methods are on `PaddleClient` (Paddle feature), reached through `cashier.paddle_client()` or built directly with `PaddleClient::new(api_key)` (live) or `PaddleClient::with_environment(api_key, environment)`.

| Method | What it does |
|---|---|
| `create_customer` / `get_customer` / `update_customer` | Customer create, retrieve, update |
| `get_subscription` / `list_subscriptions` | Retrieve one subscription, or list a customer's, newest first |
| `cancel_subscription(id, at_period_end)` | Cancel at period end or immediately |
| `pause_subscription(id, effective_from, resume_at)` | Pause, optionally resuming automatically at an RFC 3339 time |
| `resume_subscription(id)` | Resume a paused subscription |
| `remove_scheduled_change(id)` | Undo a scheduled pause or cancellation |
| `activate_subscription(id)` | End a trial now and bill the first period |
| `update_subscription_items(id, items, proration)` | Replace the item list, with the full `PaddleProrationMode` |
| `create_subscription_charge(id, items, effective_from)` | One-off charge on top of recurring billing |
| `create_checkout_transaction(customer_id, price_id, quantity, checkout_url, custom_data)` | Checkout transaction with hosted URL |
| `create_checkout_session(...)` | The same, in the unified `CheckoutSession` shape |
| `create_portal_session(customer_id, subscription_ids)` | Portal session with deep links for up to 25 subscriptions |
| `list_transactions` / `get_transaction` | Typed transactions, newest first |
| `transaction_invoice_url(transaction_id)` | The Paddle-issued invoice PDF URL |
| `list_invoices` / `get_invoice` | Transactions in the unified `Invoice` shape |
| `has_key()` / `environment()` | Whether a key is set; which `PaddleEnvironment` calls go to |

`PaddleEffectiveFrom` is `NextBillingPeriod` (the default) or `Immediately`. `PaddleProrationMode` is `ProratedImmediately` (the default), `ProratedNextBillingPeriod`, `FullImmediately`, `FullNextBillingPeriod`, or `DoNotBill`. `PaddleTransaction`, `PaddlePortalSession`, and `PaddlePortalSubscriptionLinks` are the typed return shapes. There is deliberately no `create_subscription` on the client: Paddle creates a subscription when a checkout transaction for a recurring price is paid.

The Stripe escape hatch, `StripeClient`, mirrors the concept API at the client level (`create_customer`, `create_subscription`, `create_checkout_session`, `list_invoices`, and so on), plus `with_idempotency_key` and `has_key`. Reach it through `cashier.client()`.

## Limitations

- Provider behavior is verified against HTTP fakes and mocks shaped like the documented Stripe and Paddle APIs. A live sandbox proof has not been run yet: the sandbox test harness is ready and waiting on sandbox keys, so no live Stripe or Paddle call has confirmed the drivers end to end. Stripe idempotency is verified at the header level only; no live call has confirmed that a retried request returns the first result.
- Webhook deduplication is verified on the `database` cache store and against a real Redis-backed store. Other stores are untested. The dedup needs a durable shared store in production, and `cache:clear` wipes it.
- The provider is the source of truth: there are no local subscription tables, and no offline mode. Without an API key every billing call fails with a clear message.
- `swap_price` and `set_quantity` change the subscription's first item. Use `swap_item_price` or `set_item_quantity` for a specific item. `is_subscribed` and `for_billable` look at the customer's 10 most recent subscriptions.
- Paddle has no idempotency-key header, so a retried mutating Paddle call can run twice. Paddle Checkout needs a default payment link (an approved page hosting Paddle.js) set in the dashboard before the hosted URL is returned, and the success redirect is configured in Paddle.js, not through this package.
- The concept API reads metadata but does not write it, and there is no refund API on either provider. Refunds happen in the provider dashboard and arrive as `Unknown` webhook events (`charge.refunded` on Stripe, `adjustment.created` on Paddle).

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-cashier/LICENSE).
