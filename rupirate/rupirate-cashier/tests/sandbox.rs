//! Live sandbox proof harness for Stripe and Paddle.
//!
//! Every test here is `#[ignore]`d: the default suite never runs
//! them, needs no keys, and makes no network calls. They run only
//! when a human supplies real sandbox credentials through the
//! environment and opts in with `-- --ignored` (see
//! `SANDBOX-TESTING.md` in this crate for the exact variables,
//! where to get the keys, and the commands).
//!
//! Safety gates, in order:
//! - A missing required variable fails the test loudly, naming the
//!   variable. An ignored test that silently passes without keys
//!   would be a fake proof, so there is no skip path.
//! - Live keys are refused: Stripe keys must start with `sk_test_`
//!   or `rk_test_`, Paddle keys with `pdl_sdbx_apikey_`. A live key
//!   in the environment can never bill a real customer from here.
//! - Paddle calls always go to the sandbox API
//!   (`PADDLE_SANDBOX=true` is forced in the test app).
//!
//! What this proves, per provider: customer create/read, Checkout
//! session (Stripe) / checkout transaction (Paddle) creation,
//! subscription create + cancel (Stripe, via a trial so no payment
//! method is needed), subscription pause/resume/cancel on an
//! existing Paddle sandbox subscription (Paddle has no
//! create-subscription API; the subscription starts at Checkout),
//! invoice listing, and webhook signature verification + parsing +
//! route dispatch/dedup against a real captured sandbox event.
//!
//! What it does not prove: refunds. This crate has no refund API
//! on either provider (no refund method exists in 0.5.0), so there
//! is nothing to call. Refund in the provider dashboard instead;
//! the resulting `charge.refunded` (Stripe) / `adjustment.created`
//! (Paddle) webhook arrives as the `Unknown` variant and can be
//! captured and verified with the webhook tests below.

use laravel::Application;

use rupirate_cashier::{Cashier, CashierConfig, CashierServiceProvider};

/// Read a required environment variable, or fail naming it.
/// Empty counts as missing.
fn required(name: &str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => value,
        _ => panic!(
            "{name} is not set: sandbox tests need real sandbox credentials \
             (see SANDBOX-TESTING.md); refusing to fake a pass"
        ),
    }
}

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// A unique customer email per run. Paddle rejects a second
/// customer with the same email, so reusing one address would fail
/// every run after the first. Override the base address with
/// `CASHIER_SANDBOX_CUSTOMER_EMAIL` (plus-addressing keeps it
/// unique per run when the base contains `@`).
fn unique_email() -> String {
    let stamp = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    match optional("CASHIER_SANDBOX_CUSTOMER_EMAIL") {
        Some(base) => match base.split_once('@') {
            Some((local, domain)) => format!("{local}+cashier-sandbox-{stamp}@{domain}"),
            None => base,
        },
        None => format!("cashier-sandbox-{stamp}@example.com"),
    }
}

fn success_url() -> String {
    optional("CASHIER_SANDBOX_SUCCESS_URL")
        .unwrap_or_else(|| "https://example.com/cashier-sandbox/success".to_string())
}

fn cancel_url() -> String {
    optional("CASHIER_SANDBOX_CANCEL_URL")
        .unwrap_or_else(|| "https://example.com/cashier-sandbox/cancel".to_string())
}

/// Webhook timestamp tolerance for the captured-event tests, in
/// seconds. A captured payload is stale by the time it is saved to
/// a file, so set `CASHIER_SANDBOX_WEBHOOK_TOLERANCE_SECS` wide
/// enough to cover the capture age (for example `604800` for a
/// week). That proves the signature math and parsing against a
/// real provider event; timestamp freshness itself is covered by
/// the unit tests and by the live route's configured tolerance.
fn webhook_tolerance(default_secs: u64) -> u64 {
    match optional("CASHIER_SANDBOX_WEBHOOK_TOLERANCE_SECS") {
        Some(value) => value.parse().unwrap_or_else(|_| {
            panic!("CASHIER_SANDBOX_WEBHOOK_TOLERANCE_SECS must be seconds, got {value:?}")
        }),
        None => default_secs,
    }
}

/// Read a captured webhook payload and signature header from the
/// files named by `payload_var` / `signature_var`.
fn captured_event(payload_var: &str, signature_var: &str) -> (Vec<u8>, String) {
    let payload_path = required(payload_var);
    let signature_path = required(signature_var);
    let payload = std::fs::read(&payload_path)
        .unwrap_or_else(|e| panic!("cannot read {payload_var} file {payload_path:?}: {e}"));
    let signature = std::fs::read_to_string(&signature_path)
        .unwrap_or_else(|e| panic!("cannot read {signature_var} file {signature_path:?}: {e}"));
    (payload, signature.trim().to_string())
}

// -- Stripe ---------------------------------------------------------------

#[cfg(feature = "stripe")]
fn stripe_secret() -> String {
    let secret = required("STRIPE_SECRET");
    assert!(
        secret.starts_with("sk_test_") || secret.starts_with("rk_test_"),
        "STRIPE_SECRET must be a Stripe TEST key (sk_test_... or rk_test_...); \
         refusing to run sandbox tests against a live key"
    );
    secret
}

#[cfg(feature = "stripe")]
fn boot_stripe(webhook_tolerance_secs: u64) -> (Application, Cashier) {
    let secret = stripe_secret();
    let webhook_secret = required("STRIPE_WEBHOOK_SECRET");
    let tolerance = webhook_tolerance_secs.to_string();
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("CASHIER_PROVIDER", "stripe"),
            ("STRIPE_SECRET", secret.as_str()),
            ("STRIPE_WEBHOOK_SECRET", webhook_secret.as_str()),
            ("CASHIER_CURRENCY", "usd"),
            ("CASHIER_WEBHOOK_TOLERANCE", tolerance.as_str()),
        ])
        .with_providers(|providers| {
            providers.add(CashierServiceProvider);
        })
        .create();
    let cashier = Cashier::from_config(&CashierConfig {
        provider: "stripe".to_string(),
        secret_key: secret,
        webhook_secret,
        webhook_tolerance: webhook_tolerance_secs,
        ..Default::default()
    });
    (app, cashier)
}

/// Stripe: customer, Checkout session, trial subscription, cancel,
/// invoice list, against the real test-mode API.
///
/// Needs `STRIPE_SECRET` (test key), `STRIPE_WEBHOOK_SECRET`, and
/// `CASHIER_SANDBOX_STRIPE_PRICE_ID` (a recurring test-mode price).
/// Optional: `CASHIER_SANDBOX_STRIPE_PAYMENT_PRICE_ID` (a one-time
/// price) also exercises one-time Checkout.
///
/// Cleanup: the subscription is cancelled inside the test. The
/// customer and the unpaid Checkout session remain in test mode
/// (the crate has no delete-customer call; the session expires on
/// its own). Delete the customer in the Stripe dashboard if you
/// want the test data gone. Ids are printed as they are created,
/// so a mid-test failure still names what to clean up.
#[cfg(feature = "stripe")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "live Stripe sandbox: needs STRIPE_SECRET (sk_test_), STRIPE_WEBHOOK_SECRET, CASHIER_SANDBOX_STRIPE_PRICE_ID; see SANDBOX-TESTING.md"]
async fn stripe_sandbox_customer_checkout_subscription_cancel() {
    let price_id = required("CASHIER_SANDBOX_STRIPE_PRICE_ID");
    let (_app, cashier) = boot_stripe(300);
    assert!(cashier.configured());

    let email = unique_email();
    let customer = cashier
        .customers()
        .create(&email, Some("Cashier Sandbox"))
        .await
        .expect("create Stripe test customer");
    eprintln!("stripe sandbox customer: {} ({email})", customer.id);
    assert!(customer.id.starts_with("cus_"), "got {}", customer.id);

    let fetched = cashier
        .customers()
        .get(&customer.id)
        .await
        .expect("retrieve Stripe test customer");
    assert_eq!(fetched.id, customer.id);
    assert_eq!(fetched.email.as_deref(), Some(email.as_str()));

    let session = cashier
        .checkout()
        .create(
            Some(&customer.id),
            &price_id,
            1,
            &success_url(),
            &cancel_url(),
        )
        .await
        .expect("create Stripe Checkout session");
    eprintln!("stripe sandbox checkout session: {}", session.id);
    assert!(session.id.starts_with("cs_"), "got {}", session.id);
    let url = session.url.expect("Checkout session carries a hosted URL");
    assert!(url.starts_with("https://"), "got {url}");

    if let Some(payment_price_id) = optional("CASHIER_SANDBOX_STRIPE_PAYMENT_PRICE_ID") {
        let payment = cashier
            .checkout()
            .create_payment(
                Some(&customer.id),
                &payment_price_id,
                1,
                &success_url(),
                &cancel_url(),
            )
            .await
            .expect("create Stripe one-time Checkout session");
        eprintln!("stripe sandbox payment checkout session: {}", payment.id);
        assert!(payment.id.starts_with("cs_"), "got {}", payment.id);
        assert_eq!(payment.mode, "payment");
    } else {
        eprintln!("CASHIER_SANDBOX_STRIPE_PAYMENT_PRICE_ID unset: one-time Checkout not exercised");
    }

    // A trial subscription needs no payment method, so the full
    // create -> cancel path runs without paying anything.
    let subscription = cashier
        .subscriptions()
        .create_with_trial(&customer.id, &price_id, 1, 14)
        .await
        .expect("create Stripe trial subscription");
    eprintln!("stripe sandbox subscription: {}", subscription.id);
    assert!(
        subscription.id.starts_with("sub_"),
        "got {}",
        subscription.id
    );
    assert!(subscription.active(), "status {:?}", subscription.status);
    assert!(subscription.has_price(&price_id));

    let cancelled = cashier
        .subscriptions()
        .cancel(&subscription.id, false)
        .await
        .expect("cancel Stripe subscription immediately");
    assert!(cancelled.cancelled(), "status {:?}", cancelled.status);

    let invoices = cashier
        .invoices()
        .list(&customer.id, 10)
        .await
        .expect("list Stripe invoices");
    eprintln!("stripe sandbox invoices for customer: {}", invoices.len());
}

/// Stripe customer portal. Separate test because it needs the
/// billing portal configured in the Stripe dashboard (test mode);
/// without that configuration Stripe rejects the session and this
/// test fails for a dashboard reason, not a code reason.
#[cfg(feature = "stripe")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "live Stripe sandbox: needs STRIPE_SECRET (sk_test_), STRIPE_WEBHOOK_SECRET and the test-mode billing portal configured; see SANDBOX-TESTING.md"]
async fn stripe_sandbox_portal() {
    let (_app, cashier) = boot_stripe(300);
    let customer = cashier
        .customers()
        .create(&unique_email(), Some("Cashier Sandbox Portal"))
        .await
        .expect("create Stripe test customer");
    eprintln!("stripe sandbox portal customer: {}", customer.id);
    let portal = cashier
        .portal()
        .create(&customer.id, &success_url())
        .await
        .expect("create Stripe billing-portal session (is the test-mode portal configured?)");
    assert!(portal.url.starts_with("https://"), "got {}", portal.url);
}

/// Stripe webhook: verify + parse + dispatch a REAL captured
/// sandbox event, and prove a tampered payload is rejected.
///
/// Needs `STRIPE_WEBHOOK_SECRET` plus
/// `CASHIER_SANDBOX_STRIPE_WEBHOOK_PAYLOAD_FILE` and
/// `CASHIER_SANDBOX_STRIPE_WEBHOOK_SIGNATURE_FILE` holding the raw
/// body and the `Stripe-Signature` header of one real delivery
/// (capture flow in SANDBOX-TESTING.md). The event is posted to
/// the built-in route twice: the first delivery dispatches once,
/// the retry is deduplicated.
#[cfg(feature = "stripe")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "live Stripe sandbox webhook: needs STRIPE_WEBHOOK_SECRET and captured payload/signature files; see SANDBOX-TESTING.md"]
async fn stripe_sandbox_webhook_captured_event() {
    use laravel::event;
    use laravel::testing::MakesHttpRequests;
    use rupirate_cashier::{verify_and_parse, WebhookReceived};

    let tolerance = webhook_tolerance(300);
    let (app, _cashier) = boot_stripe(tolerance);
    let webhook_secret = required("STRIPE_WEBHOOK_SECRET");
    let (payload, signature) = captured_event(
        "CASHIER_SANDBOX_STRIPE_WEBHOOK_PAYLOAD_FILE",
        "CASHIER_SANDBOX_STRIPE_WEBHOOK_SIGNATURE_FILE",
    );

    let event = verify_and_parse(&payload, &signature, &webhook_secret, tolerance)
        .expect("real Stripe sandbox event verifies and parses");
    eprintln!("stripe sandbox webhook event kind: {}", event.kind());
    assert!(!event.kind().is_empty());

    // One flipped byte must break the signature.
    let mut tampered = payload.clone();
    if let Some(byte) = tampered.first_mut() {
        *byte ^= 0x01;
    }
    assert!(
        verify_and_parse(&tampered, &signature, &webhook_secret, tolerance).is_err(),
        "tampered payload must not verify"
    );

    let events = event::fake();
    for _ in 0..2 {
        app.post("/stripe/webhook")
            .body(payload.clone())
            .header("content-type", "application/json")
            .header("Stripe-Signature", signature.clone())
            .await
            .assert_ok();
    }
    events.assert_dispatched_times::<WebhookReceived>(1);
}

// -- Paddle ---------------------------------------------------------------

#[cfg(feature = "paddle")]
fn paddle_api_key() -> String {
    let key = required("PADDLE_API_KEY");
    assert!(
        key.starts_with("pdl_sdbx_apikey_"),
        "PADDLE_API_KEY must be a Paddle SANDBOX key (pdl_sdbx_apikey_...); \
         refusing to run sandbox tests against a live key"
    );
    key
}

#[cfg(feature = "paddle")]
fn boot_paddle(webhook_tolerance_secs: u64) -> (Application, Cashier) {
    let api_key = paddle_api_key();
    let webhook_secret = required("PADDLE_WEBHOOK_SECRET");
    let tolerance = webhook_tolerance_secs.to_string();
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("CASHIER_PROVIDER", "paddle"),
            ("PADDLE_API_KEY", api_key.as_str()),
            ("PADDLE_WEBHOOK_SECRET", webhook_secret.as_str()),
            // Forced: sandbox tests never call the live API.
            ("PADDLE_SANDBOX", "true"),
            ("PADDLE_WEBHOOK_TOLERANCE", tolerance.as_str()),
            ("CASHIER_CURRENCY", "usd"),
        ])
        .with_providers(|providers| {
            providers.add(CashierServiceProvider);
        })
        .create();
    let cashier = Cashier::from_config(&CashierConfig {
        provider: "paddle".to_string(),
        paddle_api_key: api_key,
        paddle_webhook_secret: webhook_secret,
        paddle_sandbox: true,
        paddle_webhook_tolerance: webhook_tolerance_secs,
        ..Default::default()
    });
    (app, cashier)
}

/// Paddle: customer, checkout transaction, invoice (transaction)
/// listing, against the real sandbox API.
///
/// Needs `PADDLE_API_KEY` (sandbox key), `PADDLE_WEBHOOK_SECRET`,
/// and `CASHIER_SANDBOX_PADDLE_PRICE_ID` (a recurring sandbox
/// price, `pri_...`). The checkout URL is present only when a
/// default payment link is set in the Paddle sandbox checkout
/// settings; the transaction itself is created either way, and
/// this test says which happened instead of failing on a
/// dashboard setting.
///
/// Cleanup: the unpaid transaction stays in the sandbox and never
/// becomes a subscription. The customer remains (the crate has no
/// delete-customer call); sandbox data is disposable.
#[cfg(feature = "paddle")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "live Paddle sandbox: needs PADDLE_API_KEY (pdl_sdbx_), PADDLE_WEBHOOK_SECRET, CASHIER_SANDBOX_PADDLE_PRICE_ID; see SANDBOX-TESTING.md"]
async fn paddle_sandbox_customer_checkout_transaction() {
    let price_id = required("CASHIER_SANDBOX_PADDLE_PRICE_ID");
    let (_app, cashier) = boot_paddle(300);
    assert!(cashier.configured());

    let email = unique_email();
    let customer = cashier
        .customers()
        .create(&email, Some("Cashier Sandbox"))
        .await
        .expect("create Paddle sandbox customer");
    eprintln!("paddle sandbox customer: {} ({email})", customer.id);
    assert!(customer.id.starts_with("ctm_"), "got {}", customer.id);

    let fetched = cashier
        .customers()
        .get(&customer.id)
        .await
        .expect("retrieve Paddle sandbox customer");
    assert_eq!(fetched.id, customer.id);

    // Paddle has no create-subscription API: the unified call must
    // fail with the Checkout pointer, live as well as in fakes.
    let refused = cashier
        .subscriptions()
        .create(&customer.id, &price_id)
        .await;
    assert!(refused.is_err(), "Paddle subscription create must refuse");

    let session = cashier
        .checkout()
        .create(
            Some(&customer.id),
            &price_id,
            1,
            &success_url(),
            &cancel_url(),
        )
        .await
        .expect("create Paddle checkout transaction");
    eprintln!("paddle sandbox checkout transaction: {}", session.id);
    assert!(session.id.starts_with("txn_"), "got {}", session.id);
    match &session.url {
        Some(url) => assert!(url.starts_with("https://"), "got {url}"),
        None => eprintln!(
            "paddle checkout URL is None: no default payment link set in the \
             sandbox checkout settings (transaction still created)"
        ),
    }

    let invoices = cashier
        .invoices()
        .list(&customer.id, 10)
        .await
        .expect("list Paddle invoices (transactions)");
    eprintln!("paddle sandbox invoices for customer: {}", invoices.len());
    assert!(
        invoices.iter().any(|invoice| invoice.id == session.id),
        "the checkout transaction appears in the invoice list"
    );
}

/// Paddle subscription lifecycle on an EXISTING sandbox
/// subscription: pause, resume, cancel at period end, resume
/// (removes the scheduled cancel), cancel immediately.
///
/// Needs `CASHIER_SANDBOX_PADDLE_SUBSCRIPTION_ID`: an active
/// (not trialing) throwaway sandbox subscription, created by
/// paying a sandbox checkout with a Paddle test card, because
/// Paddle subscriptions cannot be created through the API. This
/// test ends the subscription; do not point it at one you need.
#[cfg(feature = "paddle")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "live Paddle sandbox: needs PADDLE_API_KEY (pdl_sdbx_), PADDLE_WEBHOOK_SECRET, CASHIER_SANDBOX_PADDLE_SUBSCRIPTION_ID (throwaway, will be cancelled); see SANDBOX-TESTING.md"]
async fn paddle_sandbox_subscription_pause_resume_cancel() {
    let subscription_id = required("CASHIER_SANDBOX_PADDLE_SUBSCRIPTION_ID");
    let (_app, cashier) = boot_paddle(300);

    let subscription = cashier
        .subscriptions()
        .get(&subscription_id)
        .await
        .expect("retrieve Paddle sandbox subscription");
    eprintln!(
        "paddle sandbox subscription {} status {:?}",
        subscription.id, subscription.status
    );
    assert!(
        subscription.active(),
        "need an active/trialing throwaway subscription, got {:?}",
        subscription.status
    );

    let paused = cashier
        .subscriptions()
        .pause(&subscription_id, false)
        .await
        .expect("pause Paddle subscription immediately");
    assert!(paused.paused(), "status {:?}", paused.status);

    let resumed = cashier
        .subscriptions()
        .resume(&subscription_id)
        .await
        .expect("resume paused Paddle subscription");
    assert!(resumed.active(), "status {:?}", resumed.status);

    let scheduled = cashier
        .subscriptions()
        .cancel(&subscription_id, true)
        .await
        .expect("schedule Paddle cancel at period end");
    assert!(scheduled.cancel_at_period_end);

    let unscheduled = cashier
        .subscriptions()
        .resume(&subscription_id)
        .await
        .expect("resume removes the scheduled cancel");
    assert!(!unscheduled.cancel_at_period_end);

    let cancelled = cashier
        .subscriptions()
        .cancel(&subscription_id, false)
        .await
        .expect("cancel Paddle subscription immediately");
    assert!(cancelled.cancelled(), "status {:?}", cancelled.status);
}

/// Paddle webhook: verify + parse + dispatch a REAL captured
/// sandbox event, and prove a tampered payload is rejected.
///
/// Needs `PADDLE_WEBHOOK_SECRET` plus
/// `CASHIER_SANDBOX_PADDLE_WEBHOOK_PAYLOAD_FILE` and
/// `CASHIER_SANDBOX_PADDLE_WEBHOOK_SIGNATURE_FILE` holding the raw
/// body and the `Paddle-Signature` header of one real delivery
/// (capture flow in SANDBOX-TESTING.md). Posted twice to the
/// built-in route: first delivery dispatches, retry dedupes.
#[cfg(feature = "paddle")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "live Paddle sandbox webhook: needs PADDLE_WEBHOOK_SECRET and captured payload/signature files; see SANDBOX-TESTING.md"]
async fn paddle_sandbox_webhook_captured_event() {
    use laravel::event;
    use laravel::testing::MakesHttpRequests;
    use rupirate_cashier::{verify_and_parse_paddle, PaddleWebhookReceived};

    // Captured files are stale against Paddle's 5-second default,
    // so the harness default is wider; see webhook_tolerance().
    let tolerance = webhook_tolerance(300);
    let (app, _cashier) = boot_paddle(tolerance);
    let webhook_secret = required("PADDLE_WEBHOOK_SECRET");
    let (payload, signature) = captured_event(
        "CASHIER_SANDBOX_PADDLE_WEBHOOK_PAYLOAD_FILE",
        "CASHIER_SANDBOX_PADDLE_WEBHOOK_SIGNATURE_FILE",
    );

    let event = verify_and_parse_paddle(&payload, &signature, &webhook_secret, tolerance)
        .expect("real Paddle sandbox event verifies and parses");
    eprintln!("paddle sandbox webhook event kind: {}", event.kind());
    assert!(!event.kind().is_empty());

    let mut tampered = payload.clone();
    if let Some(byte) = tampered.first_mut() {
        *byte ^= 0x01;
    }
    assert!(
        verify_and_parse_paddle(&tampered, &signature, &webhook_secret, tolerance).is_err(),
        "tampered payload must not verify"
    );

    let events = event::fake();
    for _ in 0..2 {
        app.post("/paddle/webhook")
            .body(payload.clone())
            .header("content-type", "application/json")
            .header("Paddle-Signature", signature.clone())
            .await
            .assert_ok();
    }
    events.assert_dispatched_times::<PaddleWebhookReceived>(1);
}
