# rupirate-cashier

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Choosing a provider](#choosing-a-provider)
- [Customers](#customers)
- [Subscriptions](#subscriptions)
  - [Changing a subscription](#changing-a-subscription)
  - [Canceling, pausing, and resuming](#canceling-pausing-and-resuming)
- [Subscription status](#subscription-status)
- [Checkout](#checkout)
- [Customer portal and invoices](#customer-portal-and-invoices)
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

`rupirate-cashier` gives your app subscriptions and billing on Stripe or Paddle, through one API. You create customers, subscribe them to prices, send them to Checkout or the customer portal, list their invoices, and receive webhooks as framework events. `CASHIER_PROVIDER` selects which provider bills; your code does not change.

The concept classes live in `src/cashier.rs`, the internal provider trait and its drivers live in `src/billing.rs`, the Stripe client lives in `src/stripe.rs`, the Paddle client lives in `src/paddle.rs`, and the billing objects live in `src/models.rs`. The package has five core ideas:

- The provider is the source of truth. The package keeps no local subscription tables. When you need to know whether a customer is subscribed, you ask the provider, and the answer comes back as a billing object.
- A customer is the provider record. Your user model plugs into it through the `Billable` trait, which names the provider customer id and the contact details the provider needs to create one. Stripe ids (`cus_...`) and Paddle ids (`ctm_...`) are different namespaces, so a record keeps both.
- A subscription bills a price. It ties a customer to a price for a number of seats. It carries a status, and the status helpers answer the question your app usually asks: does this customer have access right now?
- A webhook tells you what changed. The provider posts to your app when a payment fails or a subscription ends, and the package dispatches each verified webhook as a framework event.
- Money is in minor units. Amounts are in the currency's minor unit: cents for USD. An invoice `total` of `2000` is $20.00.

Paddle is a merchant of record. It is the legal seller: it calculates, collects, and remits sales tax and VAT, it issues the invoices, and the customer pays Paddle, not you. That model differs from Stripe in a few places, and the package does not hide them: subscriptions start at Checkout, invoices are transactions, trials live on the price, and there is no idempotency-key header. Each section below calls out its provider differences, and the typed clients (`StripeClient`, `PaddleClient`) are the escape hatches for provider-specific operations.

This guide uses one example throughout: a SaaS app with a Pro plan. Its user is Ada, with id `42` and email `ada@example.com`. The Pro plan bills monthly ($20 a month) and yearly. On Stripe the prices are `price_pro_monthly` and `price_pro_yearly`; on Paddle they are `pri_...` ids from your Paddle catalog. The examples write the Stripe ids; swap in your own names, prices, and ids. The flow stays the same.

## Installation

The provider lives in `src/provider.rs`, and the config struct lives in `src/config.rs`.

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["cashier"] }
# For Paddle as well:
# rupirate = { version = "0.4", features = ["cashier_paddle"] }
```

```bash
# Or with cargo:
cargo add rupirate --features cashier
```

Examples use the facade paths (`rupirate::cashier::`). If you installed the crate directly, use `rupirate_cashier::` instead.

Or install the crate directly. Stripe is the default Cargo feature, so existing installs keep working unchanged. Paddle is opt-in, and a Paddle-only build compiles no Stripe code:

```toml
[dependencies]
# Stripe (the default):
rupirate-cashier = "0.5.0"
# Both providers:
# rupirate-cashier = { version = "0.5.0", features = ["paddle"] }
# Paddle only:
# rupirate-cashier = { version = "0.5.0", default-features = false, features = ["paddle"] }
```

At least one provider feature must be enabled; enabling neither is a compile error that says so.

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

The provider registers the `Cashier` service, the webhook endpoints for the compiled-in providers (`POST /stripe/webhook`, `POST /paddle/webhook`), and the `cashier:*` commands. No migration is needed: the package keeps no local subscription tables.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

The `Cashier` service, the concept classes, and the `Billable` trait live in `src/cashier.rs`. Resolve the service first. Every call below uses it, and each concern has its own class reached through an accessor: `customers()`, `subscriptions()`, `checkout()`, `portal()`, `invoices()`, and `webhooks()`.

```rust
use laravel::resolve;
use rupirate::cashier::Cashier;

let cashier = resolve::<Cashier>().await?;
```

Your user model implements `Billable` to plug into billing:

```rust
use rupirate::cashier::Billable;

struct User {
    stripe_id: Option<String>,
    paddle_id: Option<String>,
    email: String,
    name: String,
}

impl Billable for User {
    fn stripe_customer_id(&self) -> Option<&str> { self.stripe_id.as_deref() }
    fn paddle_customer_id(&self) -> Option<&str> { self.paddle_id.as_deref() }
    fn billable_email(&self) -> Option<&str> { Some(&self.email) }
    fn billable_name(&self) -> Option<&str> { Some(&self.name) }
}
```

A Stripe-only record leaves `paddle_customer_id` at its default (`None`), and the reverse works too. Create Ada as a customer from her record:

```rust
let user = User {
    stripe_id: None,
    paddle_id: None,
    email: "ada@example.com".to_string(),
    name: "Ada".to_string(),
};
let customer = cashier.customers().create_for(&user).await?;
```

Save `customer.id` on Ada's record, in the column for the provider that created it, so the matching `*_customer_id()` returns it from then on. `create_for` fails when the record has no email, because neither provider takes a customer without one.

## Choosing a provider

The selection lives in `src/config.rs` as `BillingProvider`, and the drivers live in `src/billing.rs`. Set `CASHIER_PROVIDER` to `stripe` (the default) or `paddle`, and set that provider's keys:

```bash
# Stripe
STRIPE_SECRET=sk_test_...
STRIPE_WEBHOOK_SECRET=whsec_...

# Paddle
CASHIER_PROVIDER=paddle
PADDLE_API_KEY=pdl_sdbx_apikey_...
PADDLE_WEBHOOK_SECRET=pdl_ntfset_...
PADDLE_SANDBOX=true
```

Paddle sandbox and live are separate environments with separate base URLs, API keys, customers, and webhook secrets. `PADDLE_SANDBOX=true` calls `sandbox-api.paddle.com`; without it, calls go to `api.paddle.com`. A sandbox key is rejected by the live API and the reverse.

Selecting a provider whose Cargo feature is not compiled in, or a name that is neither `stripe` nor `paddle`, makes every billing call fail with a clear error. The package never silently bills through the other provider. `cashier.provider()` reports the selection, and `cashier.configured()` reports whether its API key is set.

The typed clients are the escape hatches. `cashier.client()` returns the `StripeClient` when the provider is Stripe and `None` otherwise; `cashier.paddle_client()` does the same for `PaddleClient`. Provider-specific operations (Paddle pause with a resume date, one-off charges, invoice PDFs, portal deep links) live there, typed and documented.

## Customers

The customer methods live in `src/cashier.rs` as `Customers`. You create a customer with an email and an optional name, fetch one by id, or update its email and name:

```rust
let customer = cashier.customers().create("ada@example.com", Some("Ada")).await?;
let same = cashier.customers().get(&customer.id).await?;
let updated = cashier.customers().update(&customer.id, Some("ada@new.com"), None).await?;
```

Pass `None` for a field you do not want to change. A call with no API key configured fails with a clear message telling you which variable to set.

On Paddle, a second customer with the same email is rejected (`customer_already_exists`): look the existing customer up instead of creating duplicates. Paddle customer ids are `ctm_...`; Stripe's are `cus_...`.

| Method | What it does |
|---|---|
| `customers().create(email, name)` | Create a customer |
| `customers().create_for(billable)` | Create a customer from a `Billable` record; fails when the record has no email |
| `customers().get(customer_id)` | Retrieve a customer by id |
| `customers().update(customer_id, email, name)` | Update a customer's email and/or name |

## Subscriptions

The subscription methods live in `src/cashier.rs` as `Subscriptions`. On Stripe, subscribe Ada to the monthly Pro price directly:

```rust
let subscription = cashier.subscriptions().create(&customer.id, "price_pro_monthly").await?;
assert!(subscription.active());
```

`create` makes one seat with no trial. For more seats or a trial, use `create_with_trial`:

```rust
let trial = cashier.subscriptions().create_with_trial(&customer.id, "price_pro_monthly", 3, 14).await?;
assert!(trial.on_trial());
```

The arguments are the customer id, the price id, the seat count, and the trial length in days. A negative quantity is rejected before any HTTP call is made.

On Paddle both calls fail, with a pointer to the alternative. Paddle is merchant of record and collects the payment method itself, so there is no create-subscription API call: a subscription starts when a checkout transaction for a recurring price is paid (see [Checkout](#checkout)), and you read it from the `subscription.created` webhook. Trials live on the Paddle price, not on subscription creation: set the trial on the price in your Paddle catalog.

Fetch a subscription by id when you need it again, on either provider:

```rust
let again = cashier.subscriptions().get(&subscription.id).await?;
```

| Method | What it does |
|---|---|
| `subscriptions().create(customer_id, price_id)` | Subscribe to a price, one seat, no trial. Stripe only; on Paddle use Checkout |
| `subscriptions().create_with_trial(customer_id, price_id, quantity, trial_days)` | Subscribe with seats and a trial in days. Stripe only; Paddle trials live on the price |
| `subscriptions().get(subscription_id)` | Retrieve a subscription by id |

### Changing a subscription

The change methods live in `src/cashier.rs`, and the proration choice lives in `src/models.rs` as `ProrationBehavior`. Ada upgrades to the yearly plan:

```rust
let swapped = cashier.subscriptions().swap_price(&subscription, "price_pro_yearly").await?;
let seated = cashier.subscriptions().set_quantity(&subscription, 5).await?;
```

`swap_price` and `set_quantity` change the subscription's first item. They prorate the change by default. For a specific item, use `swap_item_price` or `set_item_quantity` with a proration choice:

```rust
use rupirate::cashier::ProrationBehavior;

let item_id = &subscription.items.data[0].id;
let swapped = cashier.subscriptions().swap_item_price(&subscription, item_id, "price_pro_yearly", ProrationBehavior::AlwaysInvoice).await?;
let seated = cashier.subscriptions().set_item_quantity(&subscription, item_id, 5, ProrationBehavior::CreateProrations).await?;
```

The item id must belong to the subscription, or the call fails before any HTTP call is made. On Stripe a quantity of `0` removes the item. On Paddle an update names the full item list to keep, so the driver sends every other item unchanged; a quantity of `0` is rejected, because removing an item on Paddle means leaving it out of the list. Paddle subscription items have no id of their own, so an item's `id` is its price id, and updates name items by price.

| `ProrationBehavior` | Stripe | Paddle (`proration_billing_mode`) |
|---|---|---|
| `CreateProrations` (the default) | Prorate the change | `prorated_immediately` |
| `None` | Do not prorate; the change takes effect at the next invoice | `do_not_bill` |
| `AlwaysInvoice` | Prorate and invoice the difference immediately | `full_immediately` |

Paddle's other two modes (`prorated_next_billing_period`, `full_next_billing_period`) are on the escape hatch as `PaddleProrationMode`, with `PaddleClient::update_subscription_items`.

### Canceling, pausing, and resuming

Cancel Ada's subscription at the end of its period, or right now:

```rust
let cancelled = cashier.subscriptions().cancel(&subscription.id, true).await?;
assert!(cancelled.on_grace_period());
```

With `at_period_end` set to `true`, the subscription stays active until the current period ends. That is the grace period, and `on_grace_period()` says so. With `false`, the subscription ends immediately. The same on both providers: on Paddle the period-end cancel is a scheduled change, and the mapped subscription reports `cancel_at_period_end`.

Ada can change her mind while the grace period runs:

```rust
let resumed = cashier.subscriptions().resume(&subscription.id).await?;
```

On Stripe, resume clears `cancel_at_period_end`. On Paddle, resume removes the scheduled cancellation, or resumes a paused subscription; the driver reads the current state to tell the two apart. A subscription that is neither paused nor scheduled to cancel fails with a clear error instead of a pointless API call. A canceled subscription cannot be resumed on either provider.

Pausing is a Paddle operation:

```rust
let paused = cashier.subscriptions().pause(&subscription.id, true).await?;
assert!(paused.paused());
```

On Stripe, `pause` fails with a pointer to cancel-at-period-end plus resume. The Paddle escape hatch, `PaddleClient::pause_subscription`, also takes a `resume_at` date for an automatic resume, and `activate_subscription` ends a trial early by billing the first period now.

## Subscription status

The status helpers live in `src/models.rs`, on `Subscription`. The status itself is the provider's, parsed into `SubscriptionStatus`:

```rust
if subscription.active() {
    // Ada has access right now.
}
```

| Helper | Meaning |
|---|---|
| `active()` | Active or trialing: the customer has access |
| `on_trial()` | In its trial period |
| `paused()` | Paused (a normal Paddle operation) |
| `cancelled()` | Status is cancelled |
| `on_grace_period()` | Cancelled at period end, but still paid up |
| `ended()` | Ended (or cancelled past its period end) |
| `past_due()` | Latest payment failed, provider retrying |
| `incomplete()` | First payment never completed (Stripe) |
| `recurring()` | Active or trialing, same as `active()` |
| `has_price(id)` / `price_ids()` | What the subscription bills |

`on_grace_period()` requires a current status. A subscription whose status is already cancelled is not on a grace period, even when `ended_at` is missing. A status the provider added after this crate was written parses as `SubscriptionStatus::Unknown` instead of failing the webhook. None of the helpers treat it as current, so access stays off until the crate learns the new status.

## Checkout

The Checkout methods live in `src/cashier.rs` as `Checkout`, and the options live in `src/models.rs` as `CheckoutOptions`. The usual path to a subscription is Checkout: Ada pays on the provider's hosted page, and the provider creates the subscription.

```rust
let session = cashier.checkout().create(
    Some(&customer.id),
    "price_pro_monthly",
    1,
    "https://example.com/success",
    "https://example.com/cancel",
).await?;
// Redirect Ada to `session.url`, the hosted Checkout page.
```

`session.url` is `Option<String>`. For a one-time payment instead of a subscription, use `create_payment`. For promotion codes or an explicit mode, use `create_with_options`:

```rust
use rupirate::cashier::{CheckoutMode, CheckoutOptions};

let session = cashier.checkout().create_with_options(
    Some(&customer.id),
    "price_pro_monthly",
    1,
    "https://example.com/success",
    "https://example.com/cancel",
    CheckoutOptions { mode: CheckoutMode::Subscription, allow_promotion_codes: true },
).await?;
```

The default options are a subscription session without promotion codes. On Stripe, `success_url` and `cancel_url` must be absolute `http(s)` URLs: the crate validates them and fails with a clear message before any HTTP call is made.

On Paddle, Checkout is a transaction. `create` creates one for the price and returns its hosted checkout URL as the session URL; the same flow covers recurring and one-time prices, and whether a subscription results depends on whether the price recurs. Three differences to know:

- The URL is `None` until a default payment link is set under Paddle's checkout settings. Set one before you rely on the URL.
- There is no success or cancel redirect in the server API. `success_url` and `cancel_url` are accepted for API parity and not sent: Paddle has no such fields on a transaction, an abandoned checkout simply stays unpaid, and the post-payment redirect is `settings.successUrl` in Paddle.js on your payment-link page.
- There is no promotion-code toggle. `allow_promotion_codes` is rejected instead of ignored, because Paddle discounts are applied by discount id.

Paddle.js overlay checkout in the browser is the other half of a Paddle integration. This package is server-side: it creates the transaction, and your frontend can open the overlay with the transaction id from `PaddleClient::create_checkout_transaction`, which also takes `custom_data` that Paddle copies onto the subscription and later transactions, and an optional `checkout_url` override naming another approved payment-link page (the page that hosts Paddle.js, not a success page).

| Method | What it does |
|---|---|
| `checkout().create(customer_id, price_id, quantity, success_url, cancel_url)` | Subscription Checkout session |
| `checkout().create_payment(customer_id, price_id, quantity, success_url, cancel_url)` | One-time payment Checkout session |
| `checkout().create_with_options(customer_id, price_id, quantity, success_url, cancel_url, options)` | Checkout session with the caller's mode and promotion-code choice |

## Customer portal and invoices

The portal and invoice methods live in `src/cashier.rs` as `Portal` and `Invoices`, and the models live in `src/models.rs`. Ada manages billing herself through the portal:

```rust
let portal = cashier.portal().create(&customer.id, "https://example.com/account").await?;
// Redirect Ada to `portal.url`, the hosted customer portal.
```

On Paddle there is no return URL: the portal is Paddle-hosted end to end, and the session URL is the authenticated overview link. The links are temporary and sensitive: mint one per click and never store them. Per-subscription deep links (cancel, update payment method, view) are on the escape hatch, `PaddleClient::create_portal_session`.

List her invoices, newest first, or fetch one by id:

```rust
let invoices = cashier.invoices().list(&customer.id, 10).await?;
let first = cashier.invoices().get(&invoices[0].id).await?;
```

On Paddle these are Ada's transactions, mapped into the invoice shape: Paddle issued the invoices as merchant of record, the total includes the tax Paddle calculated, and the status maps onto the unified vocabulary (`paid`, `open`, `void`). The invoice PDF URL is not in the list response; fetch it per transaction with `PaddleClient::transaction_invoice_url`. The typed transaction itself, with its tax portion and raw object, is `PaddleTransaction`.

`Invoice::paid()` and `Invoice::open()` read the invoice status. `Invoice::total_major()` divides the total by 100 for display only: never feed its result into arithmetic, because `f64` cannot represent most decimal amounts exactly. Use the raw `total` for any math. Zero-decimal currencies need the raw `total` too.

## Gating access

The gating methods live in `src/cashier.rs` on `Subscriptions`. When Ada asks for a Pro page, ask Cashier:

```rust
let subscribed = cashier.subscriptions().is_subscribed(&user).await?;
if subscribed {
    // Ada may use the Pro pages.
}

let subscription = cashier.subscriptions().for_billable(&user).await?;
```

`is_subscribed()` is `false` when Ada has no customer id with the selected provider, or no current subscription. `for_billable()` returns the current subscription itself (active or trialing), or `None`. Use it when the page needs more than a yes or no, for example checking `subscription.has_price("price_pro_monthly")`. Both methods list up to 10 of the customer's subscriptions and take the first current one.

## Webhooks

The Stripe verification code lives in `src/webhook.rs`, the Paddle verification code lives in `src/paddle.rs`, the endpoints live in `src/http.rs`, and the dispatch code lives in `src/cashier.rs` on `Webhooks`. The provider registers `POST /stripe/webhook` and `POST /paddle/webhook` (each when its feature is compiled in) with no middleware group, so no CSRF token or session is involved. The provider posts there, the package verifies the signature, and the event arrives in your app as a framework event.

Both routes are throttled at 120 requests a minute per client IP, in their own buckets. Over-limit requests get a 429, which the provider retries.

Stripe signs every webhook with HMAC-SHA256 over the raw timestamp, a dot, and the raw payload bytes, using the endpoint secret. The signature arrives in the `Stripe-Signature` header as `t=<timestamp>,v1=<hex>`. Paddle signs the raw timestamp, a colon, and the raw payload bytes, using the notification destination secret. Its signature arrives in the `Paddle-Signature` header as `ts=<timestamp>;h1=<hex>`, and more than one `h1` may be present during secret rotation; any match verifies. Both verifications reject a missing or stale timestamp and any signature that does not match, and both compare in constant time, so a forged webhook cannot reach your app.

A delivery for the provider your app does not bill through is rejected before any verification: a Stripe webhook to a Paddle app (or the reverse) is a 400, never verified against the wrong secret.

| Failure | Status | What happens |
|---|---|---|
| No webhook secret configured | 500 | The endpoint refuses to verify anything without one |
| Bad signature or stale timestamp | 400 | The webhook is rejected and nothing dispatches |
| Missing signature header or no body | 400 | The webhook is rejected and nothing dispatches |
| Verified payload with no event id | 400 | The dedup cannot work without an id |
| Delivery for the other provider | 400 | Rejected before verification |

> [!WARNING]
> An empty webhook secret fails closed with a 500. Set `STRIPE_WEBHOOK_SECRET` or `PADDLE_WEBHOOK_SECRET` before you point the provider at the endpoint, or every webhook is refused.

Paddle's timestamp tolerance defaults to 5 seconds, matching Paddle's SDKs. Keep your server clock in sync, or raise `PADDLE_WEBHOOK_TOLERANCE`; the deduplication still absorbs replays inside the window. Stripe's defaults to 300 seconds.

### Your own endpoint

The request-based helpers live in `src/cashier.rs` on `Webhooks`, with the verify-only forms in `src/webhook.rs` and `src/paddle.rs`. When you run your own endpoint instead of the built-in routes, hand the framework request over and the package reads the exact raw body and the signature header itself:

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

`handle_request` verifies with the configured secret, parses, deduplicates, and dispatches, exactly as the built-in route does. On Paddle the same handler calls `cashier.webhooks().handle_paddle_request(&mut request)`. The signature is checked over the exact bytes the provider sent, never over a re-serialized body, so spacing and key order in the payload do not matter. In a handler the framework has already read the body; in middleware the helper reads it first, under the route's body limit. A missing signature header is a 400. A multipart body is refused with a 400: the framework does not keep multipart bodies as raw bytes, and Stripe and Paddle post JSON. Because the framework reads the body before a handler runs, a body over the route limit or malformed for its content type is refused by the framework before verification; the bytes that reach verification are still the exact bytes sent.

To verify and parse without dispatching, pass the request and your own secret: `verify_and_parse_request(&mut request, secret, 300)` for Stripe, `verify_and_parse_paddle_request(&mut request, secret, 5)` for Paddle.

The byte-slice forms stay public for deliveries you already hold as bytes, from a queue or a test: `verify_signature` / `verify_and_parse` (Stripe) and `verify_paddle_signature` / `verify_and_parse_paddle` (Paddle) take `(payload, header, secret, tolerance_secs)`, and `cashier.webhooks().handle(payload, signature)` / `handle_paddle(payload, signature)` run the full path from bytes. When you must get the bytes out of a framework request yourself, `request.content()` returns the exact raw body once the framework has read it (in a handler it has; in middleware, call `request.load_input().await` first), and `request.header("Stripe-Signature")` returns the header. The consuming escape hatch is `into_http()`, which unwraps the framework request into an `http::Request` whose body replays the exact bytes for a non-multipart delivery:

```rust
let http_request = request.into_http();
let signature = http_request
    .headers()
    .get("stripe-signature")
    .and_then(|value| value.to_str().ok())
    .unwrap_or_default()
    .to_owned();
let payload = laravel::axum::body::to_bytes(http_request.into_body(), 2 * 1024 * 1024)
    .await
    .map_err(|_| laravel::abort_with(400, "the webhook body could not be read"))?;
cashier.webhooks().handle(&payload, &signature).await?;
```

You do not need that path for a normal endpoint: `handle_request` does the same extraction without consuming the request.

### Listening for events

The Stripe event types live in `src/webhook.rs` as `WebhookEvent`, and the Paddle ones live in `src/paddle.rs` as `PaddleWebhookEvent`. Listen for the dispatched event:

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

On Paddle the same listener shape takes `PaddleWebhookReceived`, and the subscription arrives mapped into the same `Subscription` model:

```rust
use laravel::event::{listener, Event};
use rupirate::cashier::{PaddleWebhookEvent, PaddleWebhookReceived};

#[listener]
pub async fn handle_paddle_subscription(event: Event<PaddleWebhookReceived>) -> laravel::Result<()> {
    if let PaddleWebhookEvent::SubscriptionCanceled(subscription) = &event.event {
        // Revoke access for `subscription.customer` ...
    }
    Ok(())
}
```

The dispatched event carries the provider event id, so listeners can log it or dedup on it themselves.

| Stripe event | Stripe type |
|---|---|
| `CustomerCreated` / `CustomerUpdated` / `CustomerDeleted` | `customer.created` / `customer.updated` / `customer.deleted` |
| `SubscriptionCreated` / `SubscriptionUpdated` / `SubscriptionDeleted` | `customer.subscription.created` / `customer.subscription.updated` / `customer.subscription.deleted` |
| `InvoicePaid` | `invoice.paid` |
| `InvoicePaymentFailed` | `invoice.payment_failed` |
| `CheckoutSessionCompleted` | `checkout.session.completed` |
| `Unknown { kind, object }` | Any other type, with its type name and raw object |

| Paddle event | Paddle type |
|---|---|
| `CustomerCreated` / `CustomerUpdated` | `customer.created` / `customer.updated` |
| `SubscriptionCreated` / `SubscriptionTrialing` / `SubscriptionActivated` | `subscription.created` / `subscription.trialing` / `subscription.activated` |
| `SubscriptionUpdated` / `SubscriptionPaused` / `SubscriptionResumed` | `subscription.updated` / `subscription.paused` / `subscription.resumed` |
| `SubscriptionPastDue` / `SubscriptionCanceled` | `subscription.past_due` / `subscription.canceled` |
| `TransactionPaid` / `TransactionCompleted` / `TransactionBilled` | `transaction.paid` / `transaction.completed` / `transaction.billed` |
| `TransactionPaymentFailed` / `TransactionPastDue` | `transaction.payment_failed` / `transaction.past_due` |
| `Unknown { kind, data }` | Any other type, with its type name and raw data |

Anything the package does not model arrives as `Unknown`, so no webhook is dropped silently. On Paddle, grant access from `transaction.completed` or `subscription.created`, and keep it in sync from `subscription.updated`: a scheduled cancellation arrives as an update with `cancel_at_period_end` set, and `subscription.canceled` fires when it takes effect.

### Deduplication

The dedup code lives in `src/cashier.rs`, shared by both providers with identical semantics. Providers retry delivery, so the same verified event must not be dispatched twice. The handler claims the event id in the default cache store with a short "processing" lease (5 minutes), dispatches, then records it for 7 days. A duplicate delivery returns 200 without dispatching. Stripe keys keep their original shape (`cashier:webhook:{id}`); Paddle keys are namespaced (`cashier:webhook:paddle:{id}`), so the two providers' ids can never collide in one store.

A crash during dispatch lets the lease expire, so the provider's retry re-dispatches instead of losing the event. When a listener fails, the claim is released, so the retry re-fires. If the 7-day record cannot be stored after a successful dispatch, the event was still dispatched, so the handler logs a warning and carries on: the lease expires in minutes and a retry then re-dispatches.

> [!WARNING]
> The dedup is only as durable as the cache store. It needs a durable shared store: `database` or `redis` (`CACHE_STORE=database` or `CACHE_STORE=redis`).

Two stores must never back it. `memory` (the framework default) is per-process and lost on restart, so a deploy or a second server re-fires every retried webhook. The crate logs a warning once per process when the default store is `memory` or `discard`. `discard` stores nothing, so the handler refuses every webhook with a 500 instead of silently dropping it with a 200. `cache:clear` also wipes dedup state: after a flush, any retry inside the 7-day window re-fires.

## Idempotency keys

The idempotency code lives in `src/stripe.rs`, on `StripeClient`. Every mutating Stripe call (POST, DELETE) sends an `Idempotency-Key` header, so a lost response can be retried safely: Stripe returns the first call's result instead of running the operation twice. Each call gets a fresh key by default: 16 random bytes as 32 hex characters.

For a safe app-level retry, build a service with a fixed key once per logical operation and retry through it, so every attempt carries the same key:

```rust
let keyed = cashier.with_idempotency_key("order_42_subscribe");
// Retrying this call reuses the key, so Stripe will not create a
// second subscription.
let subscription = keyed.subscriptions().create(&customer.id, "price_pro_monthly").await?;
```

A fresh key per attempt does not deduplicate app-level retries: the key must be the same across the attempts. `StripeClient::with_idempotency_key` does the same thing at the client level.

Paddle has no idempotency-key header. On Paddle, `with_idempotency_key` returns an unchanged clone and logs a warning: a retried mutating Paddle call can run twice, and the package says so instead of sending a header Paddle would ignore. Design Paddle retries accordingly: read the current state before repeating a change, and lean on webhook deduplication for the effects.

## Metadata

The metadata maps live in `src/models.rs`, on `Customer`, `Subscription`, `Invoice`, and `CheckoutSession`. Each one carries a `metadata` map (`HashMap<String, String>`). It is the standard place to store the local user id, so a webhook listener can correlate an event without another provider call:

```rust
if let WebhookEvent::SubscriptionDeleted(subscription) = &event.event {
    let user_id = subscription.metadata.get("user_id");
}
```

Here `user_id` would be `"42"`, Ada's id. On Paddle the map comes from `custom_data`: string values pass through, and any other JSON value is stored as its JSON text, so nothing is silently dropped. `custom_data` set on a checkout transaction is copied by Paddle onto the subscription and later transactions. A missing metadata field parses to an empty map.

## Audit logging

The logging calls live in `src/cashier.rs`, `src/webhook.rs`, and `src/paddle.rs`. The crate logs through the `log` facade. Webhook receipt (type and event id), duplicate drops, dispatch failures, verification failures, and provider-confusion rejections are logged. A missing webhook secret is logged as an error. Secrets and payloads are never logged.

To see the lines, configure a logger in the app. The `Cashier::from_config` constructor also logs a warning at startup when no webhook secret is set for the selected provider, so the misconfiguration is visible before the first webhook arrives.

## Commands

The command lives in `src/commands.rs`. `cashier:info` reports how Cashier is configured: the selected provider, the currency, whether that provider's API key and webhook secret are set, the webhook tolerance in seconds, the webhook dedup store, and the webhook endpoint. On Paddle it also reports whether the sandbox API is in use. Secrets are never printed, only whether they are set.

| Command | What it does |
|---|---|
| `cashier:info` | Show provider, currency, key and secret presence, webhook tolerance, dedup store, and endpoint |

## Configuration

The config struct lives in `src/config.rs` as `CashierConfig`. It is read from the environment when the provider's config hook runs, and apps override it in `src/config/` like any other section. Building one by hand, use `..Default::default()` for the fields you do not set: the struct gained fields in 0.5.0.

| Env var | Default | Description |
|---|---|---|
| `CASHIER_PROVIDER` | `stripe` | Which provider bills: `stripe` or `paddle` |
| `STRIPE_SECRET` | _(empty)_ | Stripe secret key (`sk_test_...` / `sk_live_...`) |
| `STRIPE_WEBHOOK_SECRET` | _(empty)_ | Stripe webhook endpoint secret (`whsec_...`) |
| `PADDLE_API_KEY` | _(empty)_ | Paddle API key (`pdl_live_apikey_...` / `pdl_sdbx_apikey_...`) |
| `PADDLE_WEBHOOK_SECRET` | _(empty)_ | Paddle notification destination secret (`pdl_ntfset_...`) |
| `PADDLE_SANDBOX` | `false` | Call the Paddle sandbox API instead of live |
| `CASHIER_CURRENCY` | `usd` | Default currency, as a three-letter code |
| `CASHIER_WEBHOOK_TOLERANCE` | `300` | Max Stripe webhook timestamp age, in seconds (Stripe's own default is 300) |
| `PADDLE_WEBHOOK_TOLERANCE` | `5` | Max Paddle webhook timestamp age, in seconds (Paddle's SDK default is 5) |

Every Stripe call sends the pinned API version `2025-08-27.basil` and the secret key as a Bearer token. Stripe's API is form-encoded: nested parameters use bracket keys such as `items[0][price]`. Every Paddle call sends `Paddle-Version: 1` and the API key as a Bearer token, and Paddle's API is JSON with a `{data, meta}` envelope. All ids are percent-encoded in URLs, so an id can never break out of its path segment or inject a query parameter. A failed call surfaces the provider's own error (`Stripe (card_error): Your card was declined.`, `Paddle (customer_already_exists): ...`) instead of a bare status code, and never the API key. All calls go through the framework's HTTP client, so `client::fake()` intercepts them in tests.

## Limitations

- The package has never run against live Stripe or live Paddle. Both drivers are verified against HTTP fakes shaped like the documented APIs. Stripe idempotency is verified at the header level only; no live call has confirmed that a retried request returns the first result.
- Webhook deduplication is verified on the `database` store and live against Redis (real route, two deliveries, one dispatch, dedup key present; env-gated test in `tests/live_redis.rs`). Other stores are untested.
- The provider is the source of truth: there are no local subscription tables, and no offline mode. Without an API key every call fails with a clear message.
- The webhook dedup lives in the default cache store, not a database table: it needs a durable shared store, and `cache:clear` wipes it.
- `swap_price` and `set_quantity` change the subscription's first item. Use `swap_item_price` or `set_item_quantity` for a specific item.
- Paddle has no idempotency-key header, so a retried mutating Paddle call can run twice. Paddle checkout needs a default payment link (an approved page hosting Paddle.js) set in the dashboard, and the success redirect is configured in Paddle.js, not through this package.
- The package has never run in a real app.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-cashier/LICENSE).
