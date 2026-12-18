# Cashier sandbox testing (Stripe + Paddle)

`tests/sandbox.rs` is a live sandbox proof harness. Every test in it
is `#[ignore]`d: the default suite never runs them, needs no keys,
and makes no network calls. They run only when you supply real
sandbox credentials through the environment and opt in with
`-- --ignored`.

Nothing here has been run against a live sandbox yet. This file is
the exact ask: the keys and ids below, from throwaway sandbox
accounts, are what a live proof needs. Until these tests pass with
real sandbox keys, both drivers are fake-proven only.

Safety gates built into the harness:

- A missing required variable fails the test loudly, naming the
  variable. There is no silent skip, so a green run always means
  the provider answered.
- Live keys are refused. Stripe keys must start with `sk_test_` or
  `rk_test_`; Paddle keys must start with `pdl_sdbx_apikey_`.
- Paddle calls always go to the sandbox API
  (`https://sandbox-api.paddle.com`); the harness forces
  `PADDLE_SANDBOX=true` in the test app.
- Never put real keys in a file in this repo. Export them in your
  shell (or a secret store) for the run only.

## What each test proves

| Test | Proves live | Needs |
|---|---|---|
| `stripe_sandbox_customer_checkout_subscription_cancel` | Customer create/read, Checkout session (subscription; one-time too if the optional price is set), trial subscription create, immediate cancel, invoice list | Stripe test secret + webhook secret + recurring price id |
| `stripe_sandbox_portal` | Billing-portal session | Stripe test secret + webhook secret + test-mode portal configured in the dashboard |
| `stripe_sandbox_webhook_captured_event` | A real captured Stripe event verifies, parses, dispatches once through `POST /stripe/webhook`, deduplicates on retry, and a tampered copy is rejected | Stripe webhook secret + captured payload/signature files |
| `paddle_sandbox_customer_checkout_transaction` | Customer create/read, checkout transaction, invoice (transaction) list, and that `subscriptions().create(...)` refuses on Paddle | Paddle sandbox API key + webhook secret + recurring price id |
| `paddle_sandbox_subscription_pause_resume_cancel` | Pause, resume, cancel at period end, resume (removes scheduled cancel), cancel immediately, on an existing sandbox subscription | Paddle sandbox API key + webhook secret + throwaway subscription id |
| `paddle_sandbox_webhook_captured_event` | A real captured Paddle event verifies, parses, dispatches once through `POST /paddle/webhook`, deduplicates on retry, and a tampered copy is rejected | Paddle webhook secret + captured payload/signature files |

Refunds are not covered because there is nothing to call: this
crate has no refund API on either provider in 0.5.0. To check the
refund path, refund in the provider dashboard (Stripe test mode /
Paddle sandbox) and capture the resulting webhook
(`charge.refunded` on Stripe, `adjustment.created` on Paddle). It
arrives as the `Unknown` event variant, and the captured-event
tests above verify its signature and parsing.

## Environment variables

### Stripe

| Variable | Required | Value |
|---|---|---|
| `STRIPE_SECRET` | yes | Test secret key, `sk_test_...` (or restricted `rk_test_...` with write access to customers, subscriptions, Checkout, invoices, portal) |
| `STRIPE_WEBHOOK_SECRET` | yes | Signing secret `whsec_...` of the endpoint/destination that produced the captured event (see capture flow) |
| `CASHIER_SANDBOX_STRIPE_PRICE_ID` | for the main test | Recurring test-mode price id, `price_...` |
| `CASHIER_SANDBOX_STRIPE_PAYMENT_PRICE_ID` | no | One-time test-mode price id; when set, one-time Checkout is also exercised |
| `CASHIER_SANDBOX_STRIPE_WEBHOOK_PAYLOAD_FILE` | for the webhook test | Path to a file holding the raw body of one real Stripe delivery, byte for byte |
| `CASHIER_SANDBOX_STRIPE_WEBHOOK_SIGNATURE_FILE` | for the webhook test | Path to a file holding that delivery's `Stripe-Signature` header value |

### Paddle

| Variable | Required | Value |
|---|---|---|
| `PADDLE_API_KEY` | yes | Sandbox API key, `pdl_sdbx_apikey_...` |
| `PADDLE_WEBHOOK_SECRET` | yes | Notification destination secret, `pdl_ntfset_...`, of the destination that produced the captured event |
| `CASHIER_SANDBOX_PADDLE_PRICE_ID` | for the checkout test | Recurring sandbox price id, `pri_...` |
| `CASHIER_SANDBOX_PADDLE_SUBSCRIPTION_ID` | for the lifecycle test | Active throwaway sandbox subscription id, `sub_...`; the test cancels it |
| `CASHIER_SANDBOX_PADDLE_WEBHOOK_PAYLOAD_FILE` | for the webhook test | Path to a file holding the raw body of one real Paddle delivery, byte for byte |
| `CASHIER_SANDBOX_PADDLE_WEBHOOK_SIGNATURE_FILE` | for the webhook test | Path to a file holding that delivery's `Paddle-Signature` header value |

### Shared, optional

| Variable | Default | Value |
|---|---|---|
| `CASHIER_SANDBOX_CUSTOMER_EMAIL` | generated `@example.com` address | Base email for created customers; the harness plus-addresses it per run because Paddle rejects duplicate customer emails |
| `CASHIER_SANDBOX_SUCCESS_URL` | `https://example.com/cashier-sandbox/success` | Checkout success / portal return URL |
| `CASHIER_SANDBOX_CANCEL_URL` | `https://example.com/cashier-sandbox/cancel` | Checkout cancel URL (unused on Paddle) |
| `CASHIER_SANDBOX_WEBHOOK_TOLERANCE_SECS` | 300 | Timestamp tolerance for captured webhook files. A captured payload is stale by the time it is saved, so set this wide enough to cover the capture age, for example `604800` (a week). This proves signature math + parsing against a real event; timestamp freshness is unit-tested and enforced by the live route's own tolerance |

## Where to get the Stripe values

1. Open the Stripe dashboard and switch to a sandbox / test mode
   (the account picker or the test-mode toggle). Everything below
   must be done in test mode; live-mode objects cannot be used
   with test keys.
2. Developers, then API keys: copy the secret key (`sk_test_...`)
   into `STRIPE_SECRET`.
3. Product catalog: create a product with a recurring price (for
   example USD 20/month) and copy the price id (`price_...`) into
   `CASHIER_SANDBOX_STRIPE_PRICE_ID`. Optionally create a one-time
   price for `CASHIER_SANDBOX_STRIPE_PAYMENT_PRICE_ID`.
4. For the portal test: Settings, then Billing, then Customer
   portal, in test mode: save/activate a portal configuration.
   Without it Stripe rejects portal sessions.
5. Webhook capture (below) gives `STRIPE_WEBHOOK_SECRET` and the
   two capture files.

## Where to get the Paddle values

Paddle sandbox is a separate account from live, with its own
dashboard (`sandbox-vendors.paddle.com`), keys, customers, and
notification destinations. Sign up there if you have no sandbox
account yet.

1. Developer tools, then Authentication, then API keys: create a
   key with write access to customers, transactions, and
   subscriptions. Copy it (`pdl_sdbx_apikey_...`, shown once)
   into `PADDLE_API_KEY`. Note its expiry date.
2. Catalog: create a product with a recurring price and copy the
   price id (`pri_...`) into `CASHIER_SANDBOX_PADDLE_PRICE_ID`.
3. Checkout settings: set a default payment link (an approved
   page hosting Paddle.js) if you want checkout transactions to
   carry a hosted checkout URL. Without it the transaction is
   still created and the test reports the missing URL instead of
   failing.
4. Webhook capture (below) gives `PADDLE_WEBHOOK_SECRET` and the
   two capture files.
5. For the lifecycle test you need an existing active sandbox
   subscription, because Paddle subscriptions start at Checkout,
   not through the API: open a checkout URL for the recurring
   price (from the checkout test's printed transaction, or the
   dashboard), pay with the Paddle test card
   `4242 4242 4242 4242`, any future expiry, any CVC, then copy
   the subscription id (`sub_...`) from the sandbox dashboard
   (Subscriptions) or the `subscription.created` webhook into
   `CASHIER_SANDBOX_PADDLE_SUBSCRIPTION_ID`. Use a throwaway: the
   test pauses, resumes, and finally cancels it.

## Capturing a real webhook event

The webhook tests verify a real provider-signed delivery, so the
payload and signature must come from the provider, not from
signing a fixture yourself. Either flow works; the secret must
belong to the same endpoint/destination that sent the capture.

Stripe, capture-inbox flow:

1. Create a capture inbox you control (for example a webhook.site
   unique URL, or any request-bin style inbox).
2. Stripe dashboard, test mode, Developers, then Webhooks: add an
   endpoint pointing at the capture URL. Select at least
   `customer.created` (add `customer.subscription.created`,
   `invoice.paid`, `checkout.session.completed` if you want a
   richer event). Reveal the signing secret into
   `STRIPE_WEBHOOK_SECRET`.
3. Generate an event: run the main Stripe sandbox test (it
   creates a customer), or use the dashboard's "Send test event",
   or the Stripe CLI (`stripe trigger customer.created`).
4. In the capture inbox, save the raw request body exactly as
   received (no reformatting, no added newline) to the payload
   file, and the `Stripe-Signature` header value to the signature
   file.

Stripe CLI note: `stripe listen --forward-to ...` prints its own
`whsec_...` secret, different from any dashboard endpoint secret.
That flow proves a live local route end to end, which needs a
running app; for this harness's captured-file tests, the
dashboard-endpoint capture above is the direct route. Do not mix
the two secrets.

Paddle, capture-inbox flow:

1. Create a capture inbox you control, as above.
2. Paddle sandbox dashboard, Developer tools, then Notifications:
   create a destination pointing at the capture URL. Select at
   least `customer.created` (add `subscription.created`,
   `transaction.completed` if you want a richer event). Copy the
   destination secret (`pdl_ntfset_...`) into
   `PADDLE_WEBHOOK_SECRET`.
3. Generate an event: run the Paddle checkout sandbox test (it
   creates a customer), or use the dashboard notification
   simulator / "send test event" for that destination. Simulated
   events are signed with the destination secret, so verification
   is real even though the payload is synthetic; a
   `customer.created` from the API test is a fully real event.
4. Save the raw body and the `Paddle-Signature` header value to
   the two files, byte for byte.

Then set `CASHIER_SANDBOX_WEBHOOK_TOLERANCE_SECS` wide enough to
cover the time since capture (for example `604800`).

## Run commands

From the workspace root, with the variables exported in your
shell. Run tests one at a time (`--test-threads=1`): each boots
its own test app.

```bash
export PATH="$HOME/.cargo/bin:$HOME/.laravel/bin:$PATH"
export TMPDIR=/home/hatch/workspace/.tmpdir
cd ~/workspace/rupirate

# Stripe (default features are Stripe-only)
STRIPE_SECRET=... STRIPE_WEBHOOK_SECRET=... \
CASHIER_SANDBOX_STRIPE_PRICE_ID=price_... \
cargo test -p rupirate-cashier --test sandbox \
  stripe_sandbox_customer_checkout_subscription_cancel \
  -- --ignored --nocapture --test-threads=1

# Paddle (needs the paddle feature compiled in)
PADDLE_API_KEY=... PADDLE_WEBHOOK_SECRET=... \
CASHIER_SANDBOX_PADDLE_PRICE_ID=pri_... \
cargo test -p rupirate-cashier --features paddle --test sandbox \
  paddle_sandbox_customer_checkout_transaction \
  -- --ignored --nocapture --test-threads=1
```

Replace the test name with any row of the table above. The
webhook tests additionally need their two capture-file variables
and, for an older capture, `CASHIER_SANDBOX_WEBHOOK_TOLERANCE_SECS`.

Expected outcomes: each test prints the ids it created
(`cus_...`, `cs_...`, `sub_...`, `ctm_...`, `txn_...`, webhook
event kind) and passes. A failure names the provider error (for
example a wrong-mode key, an unconfigured portal, or a price id
from the wrong environment) rather than passing quietly.

## Cleanup

- Stripe: the trial subscription is cancelled inside the test.
  The customer, the unpaid Checkout session (expires on its own),
  and any portal customer remain in test mode. The crate has no
  delete-customer call; delete them in the dashboard if you want
  the test data gone. Printed ids name exactly what was created,
  including on a mid-test failure.
- Paddle: the unpaid checkout transaction never becomes a
  subscription. The customer remains in the sandbox; sandbox data
  is disposable. The lifecycle subscription ends cancelled, by
  design.
- Capture inboxes and webhook endpoints/destinations: delete the
  capture endpoint/destination when done, so sandbox events stop
  flowing to a third-party inbox. Rotate/revoke the sandbox keys
  if they were shared anywhere.
