//! The `Cashier` service: the entry point apps use. It wraps one
//! billing provider (Stripe by default, Paddle when selected) with
//! the package's configuration. The work is split by concept, one
//! class per concern, reached through accessors on `Cashier`:
//! [`Customers`], [`Subscriptions`], [`Checkout`], [`Portal`],
//! [`Invoices`], and [`Webhooks`]. The concept classes call an
//! internal provider trait, so the same app code bills through
//! either provider; where Paddle's merchant-of-record model
//! genuinely differs, the method docs say so and the typed
//! [`PaddleClient`](crate::paddle::PaddleClient) is the escape
//! hatch. Before 0.5.0 every method sat flat on `Cashier`; those
//! methods remain as deprecated aliases delegating to their
//! concept class.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use laravel::cache;
use laravel::time::ExactDuration;
use serde_json::Value as Json;

use crate::billing::BillingDriver;
use crate::config::{BillingProvider, CashierConfig};
use crate::models::{CheckoutOptions, ProrationBehavior};
use crate::models::{CheckoutSession, Customer, Invoice, PortalSession, Subscription};
#[cfg(feature = "paddle")]
use crate::paddle::{
    verify_paddle_signature, PaddleClient, PaddleWebhookEvent, PaddleWebhookReceived,
};
#[cfg(feature = "stripe")]
use crate::stripe::StripeClient;
#[cfg(feature = "stripe")]
use crate::webhook::{verify_signature, WebhookEvent, WebhookReceived};

/// How long a webhook stays claimed as "processing" while its listeners
/// run. A crash inside that window lets the provider's retry re-dispatch
/// the event once the lease expires, instead of losing it for 7 days.
const PROCESSING_LEASE: Duration = Duration::from_secs(5 * 60);

/// How long a dispatched webhook's id is remembered, so the
/// provider's retries (about 3 days for Stripe, about 2 for Paddle)
/// do not dispatch it twice.
const DEDUP_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Whether the "your cache store is not durable" warning has been
/// logged already this process. It is logged once, not on every
/// webhook, so a development app on the default store is not spammed.
static DEDUP_STORE_WARNED: AtomicBool = AtomicBool::new(false);

/// The compiled-in driver behind a [`Cashier`], or why there is
/// none. `Unavailable` is how a misconfiguration (a provider whose
/// feature is not compiled in, or a bad `CASHIER_PROVIDER` value)
/// fails: every billing call returns the stored error instead of
/// silently billing through the other provider.
#[derive(Clone)]
enum Driver {
    #[cfg(feature = "stripe")]
    Stripe(crate::billing::StripeDriver),
    #[cfg(feature = "paddle")]
    Paddle(crate::billing::PaddleDriver),
    Unavailable {
        provider: Option<BillingProvider>,
        message: String,
    },
}

impl Driver {
    fn unavailable(provider: Option<BillingProvider>, message: String) -> Self {
        log::error!("cashier: {message}");
        Self::Unavailable { provider, message }
    }

    fn provider(&self) -> Option<BillingProvider> {
        match self {
            #[cfg(feature = "stripe")]
            Self::Stripe(driver) => Some(driver.provider()),
            #[cfg(feature = "paddle")]
            Self::Paddle(driver) => Some(driver.provider()),
            Self::Unavailable { provider, .. } => *provider,
        }
    }

    fn is(&self, provider: BillingProvider) -> bool {
        match self {
            #[cfg(feature = "stripe")]
            Self::Stripe(_) => provider == BillingProvider::Stripe,
            #[cfg(feature = "paddle")]
            Self::Paddle(_) => provider == BillingProvider::Paddle,
            Self::Unavailable { .. } => false,
        }
    }

    fn unavailable_message(&self) -> Option<&str> {
        match self {
            Self::Unavailable { message, .. } => Some(message),
            _ => None,
        }
    }

    fn configured(&self) -> bool {
        match self {
            #[cfg(feature = "stripe")]
            Self::Stripe(driver) => driver.configured(),
            #[cfg(feature = "paddle")]
            Self::Paddle(driver) => driver.configured(),
            Self::Unavailable { .. } => false,
        }
    }
}

/// Call one [`BillingDriver`] method on whichever driver is
/// compiled in and selected, or return the stored
/// misconfiguration error.
macro_rules! dispatch {
    ($cashier:expr, $method:ident($($arg:expr),* $(,)?)) => {
        match &$cashier.driver {
            #[cfg(feature = "stripe")]
            Driver::Stripe(driver) => driver.$method($($arg),*).await,
            #[cfg(feature = "paddle")]
            Driver::Paddle(driver) => driver.$method($($arg),*).await,
            Driver::Unavailable { message, .. } => Err(laravel::Error::msg(message.clone())),
        }
    };
}

/// Billing for one application: customers, subscriptions, Checkout, the
/// customer portal, invoices, and webhooks, on one provider.
///
/// `Cashier` itself is the entry point (configuration, the provider
/// client, idempotency). Each concern has its own class:
/// `cashier.customers()`, `cashier.subscriptions()`,
/// `cashier.checkout()`, `cashier.portal()`, `cashier.invoices()`,
/// and `cashier.webhooks()`.
#[derive(Clone)]
pub struct Cashier {
    driver: Driver,
    config: CashierConfig,
}

impl Cashier {
    /// A Stripe `Cashier` on `client` with `config`.
    #[cfg(feature = "stripe")]
    pub fn new(client: StripeClient, config: CashierConfig) -> Self {
        Self {
            driver: Driver::Stripe(crate::billing::StripeDriver { client }),
            config,
        }
    }

    /// A Paddle `Cashier` on `client` with `config`.
    #[cfg(feature = "paddle")]
    pub fn paddle(client: PaddleClient, config: CashierConfig) -> Self {
        Self {
            driver: Driver::Paddle(crate::billing::PaddleDriver { client }),
            config,
        }
    }

    /// A `Cashier` from the package's config. `CASHIER_PROVIDER`
    /// selects the provider (`stripe` by default, `paddle` for
    /// Paddle); selecting a provider whose Cargo feature is not
    /// compiled in, or a name that is neither, makes every billing
    /// call fail with a clear error rather than silently using the
    /// other provider.
    pub fn from_config(config: &CashierConfig) -> Self {
        let driver = match config.billing_provider() {
            Ok(BillingProvider::Stripe) => {
                if config.webhook_secret.is_empty() {
                    log::warn!(
                        "cashier: no webhook secret is configured (STRIPE_WEBHOOK_SECRET is empty); the webhook endpoint will refuse every webhook with a 500 until one is set"
                    );
                }
                #[cfg(feature = "stripe")]
                let driver = Driver::Stripe(crate::billing::StripeDriver {
                    client: StripeClient::new(config.secret_key.clone()),
                });
                #[cfg(not(feature = "stripe"))]
                let driver = Driver::unavailable(
                    Some(BillingProvider::Stripe),
                    "CASHIER_PROVIDER is `stripe` but the `stripe` feature is not compiled in; enable it or set CASHIER_PROVIDER=paddle".to_string(),
                );
                driver
            }
            Ok(BillingProvider::Paddle) => {
                if config.paddle_webhook_secret.is_empty() {
                    log::warn!(
                        "cashier: no Paddle webhook secret is configured (PADDLE_WEBHOOK_SECRET is empty); the webhook endpoint will refuse every webhook with a 500 until one is set"
                    );
                }
                #[cfg(feature = "paddle")]
                let driver = {
                    let environment = if config.paddle_sandbox {
                        crate::paddle::PaddleEnvironment::Sandbox
                    } else {
                        crate::paddle::PaddleEnvironment::Live
                    };
                    Driver::Paddle(crate::billing::PaddleDriver {
                        client: PaddleClient::with_environment(
                            config.paddle_api_key.clone(),
                            environment,
                        ),
                    })
                };
                #[cfg(not(feature = "paddle"))]
                let driver = Driver::unavailable(
                    Some(BillingProvider::Paddle),
                    "CASHIER_PROVIDER is `paddle` but the `paddle` feature is not compiled in; enable the `paddle` feature or set CASHIER_PROVIDER=stripe".to_string(),
                );
                driver
            }
            Err(error) => Driver::unavailable(None, error.to_string()),
        };
        Self {
            driver,
            config: config.clone(),
        }
    }

    /// A `Cashier` whose mutating calls all carry `key` as their
    /// `Idempotency-Key` header, instead of a fresh key per call.
    /// Build one per logical operation and retry through it: Stripe
    /// then returns the first attempt's result instead of running
    /// the operation twice.
    ///
    /// Paddle has no idempotency-key header, so on Paddle this
    /// returns an unchanged clone and logs a warning: a retried
    /// Paddle call can run twice, and pretending otherwise would
    /// be worse than saying so.
    pub fn with_idempotency_key(&self, key: impl Into<String>) -> Self {
        let driver = match &self.driver {
            #[cfg(feature = "stripe")]
            Driver::Stripe(driver) => Driver::Stripe(crate::billing::StripeDriver {
                client: driver.client.clone().with_idempotency_key(key),
            }),
            #[cfg(feature = "paddle")]
            Driver::Paddle(driver) => {
                let _ = key.into();
                log::warn!(
                    "cashier: Paddle has no idempotency-key header, so with_idempotency_key has no effect on Paddle; a retried mutating call can run twice"
                );
                Driver::Paddle(driver.clone())
            }
            Driver::Unavailable { provider, message } => Driver::Unavailable {
                provider: *provider,
                message: message.clone(),
            },
        };
        Self {
            driver,
            config: self.config.clone(),
        }
    }

    /// Which provider this `Cashier` bills through. For a
    /// misconfigured `Cashier` whose provider name did not parse,
    /// this is the default, Stripe; check [`Cashier::configured`]
    /// and the logs for the actual error.
    pub fn provider(&self) -> BillingProvider {
        self.driver.provider().unwrap_or_default()
    }

    /// The underlying Stripe client, for calls this service doesn't
    /// wrap. `None` when the provider is not Stripe. (Before 0.5.0
    /// this returned `&StripeClient` directly; with two providers
    /// the honest shape is an `Option`.)
    #[cfg(feature = "stripe")]
    pub fn client(&self) -> Option<&StripeClient> {
        match &self.driver {
            Driver::Stripe(driver) => Some(&driver.client),
            _ => None,
        }
    }

    /// The underlying Paddle client, the escape hatch for
    /// Paddle-specific operations (pause with a resume date,
    /// one-off charges, invoice PDFs, portal deep links). `None`
    /// when the provider is not Paddle.
    #[cfg(feature = "paddle")]
    pub fn paddle_client(&self) -> Option<&PaddleClient> {
        match &self.driver {
            Driver::Paddle(driver) => Some(&driver.client),
            _ => None,
        }
    }

    /// The default currency, such as `usd`.
    pub fn currency(&self) -> &str {
        &self.config.currency
    }

    /// Whether the selected provider's API key is configured at
    /// all, and the provider itself is compiled in.
    pub fn configured(&self) -> bool {
        self.driver.configured()
    }

    /// Customers: create, retrieve, update.
    pub fn customers(&self) -> Customers {
        Customers {
            cashier: self.clone(),
        }
    }

    /// Subscriptions: create, change, cancel, pause, resume, and
    /// the gating checks for a billable record.
    pub fn subscriptions(&self) -> Subscriptions {
        Subscriptions {
            cashier: self.clone(),
        }
    }

    /// Checkout sessions for subscriptions and one-time payments.
    pub fn checkout(&self) -> Checkout {
        Checkout {
            cashier: self.clone(),
        }
    }

    /// Customer-portal sessions.
    pub fn portal(&self) -> Portal {
        Portal {
            cashier: self.clone(),
        }
    }

    /// Invoices: list and retrieve.
    pub fn invoices(&self) -> Invoices {
        Invoices {
            cashier: self.clone(),
        }
    }

    /// Webhooks: verify, deduplicate, and dispatch.
    pub fn webhooks(&self) -> Webhooks {
        Webhooks {
            cashier: self.clone(),
        }
    }

    // -- Customers ---------------------------------------------------------

    pub(crate) async fn create_customer_impl(
        &self,
        email: &str,
        name: Option<&str>,
    ) -> laravel::Result<Customer> {
        dispatch!(self, create_customer(email, name))
    }

    pub(crate) async fn create_customer_for_impl(
        &self,
        billable: &impl Billable,
    ) -> laravel::Result<Customer> {
        let Some(email) = billable.billable_email() else {
            return Err(laravel::Error::msg(
                "the billable record has no email, so the provider can't take it as a customer",
            ));
        };
        dispatch!(self, create_customer(email, billable.billable_name()))
    }

    pub(crate) async fn customer_impl(&self, customer_id: &str) -> laravel::Result<Customer> {
        dispatch!(self, get_customer(customer_id))
    }

    pub(crate) async fn update_customer_impl(
        &self,
        customer_id: &str,
        email: Option<&str>,
        name: Option<&str>,
    ) -> laravel::Result<Customer> {
        dispatch!(self, update_customer(customer_id, email, name))
    }

    pub(crate) async fn subscribed_impl(&self, billable: &impl Billable) -> laravel::Result<bool> {
        Ok(self.subscription_for_impl(billable).await?.is_some())
    }

    pub(crate) async fn subscription_for_impl(
        &self,
        billable: &impl Billable,
    ) -> laravel::Result<Option<Subscription>> {
        let Some(customer_id) = billable.billing_customer_id(self.provider()) else {
            return Ok(None);
        };
        let subscriptions: Vec<Subscription> =
            dispatch!(self, list_subscriptions(customer_id, 10))?;
        Ok(subscriptions
            .into_iter()
            .find(|subscription| subscription.active()))
    }

    // -- Subscriptions -----------------------------------------------------

    pub(crate) async fn subscribe_impl(
        &self,
        customer_id: &str,
        price_id: &str,
    ) -> laravel::Result<Subscription> {
        dispatch!(self, create_subscription(customer_id, price_id, 1, None))
    }

    pub(crate) async fn subscribe_with_trial_impl(
        &self,
        customer_id: &str,
        price_id: &str,
        quantity: i64,
        trial_days: u32,
    ) -> laravel::Result<Subscription> {
        dispatch!(
            self,
            create_subscription(customer_id, price_id, quantity, Some(trial_days))
        )
    }

    pub(crate) async fn subscription_impl(
        &self,
        subscription_id: &str,
    ) -> laravel::Result<Subscription> {
        dispatch!(self, get_subscription(subscription_id))
    }

    pub(crate) async fn cancel_subscription_impl(
        &self,
        subscription_id: &str,
        at_period_end: bool,
    ) -> laravel::Result<Subscription> {
        dispatch!(self, cancel_subscription(subscription_id, at_period_end))
    }

    pub(crate) async fn resume_subscription_impl(
        &self,
        subscription_id: &str,
    ) -> laravel::Result<Subscription> {
        dispatch!(self, resume_subscription(subscription_id, None))
    }

    pub(crate) async fn pause_subscription_impl(
        &self,
        subscription_id: &str,
        at_period_end: bool,
    ) -> laravel::Result<Subscription> {
        dispatch!(self, pause_subscription(subscription_id, at_period_end))
    }

    pub(crate) async fn swap_price_impl(
        &self,
        subscription: &Subscription,
        price_id: &str,
    ) -> laravel::Result<Subscription> {
        dispatch!(
            self,
            swap_price(
                subscription,
                None,
                price_id,
                ProrationBehavior::CreateProrations
            )
        )
    }

    pub(crate) async fn swap_item_price_impl(
        &self,
        subscription: &Subscription,
        item_id: &str,
        price_id: &str,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription> {
        dispatch!(
            self,
            swap_price(subscription, Some(item_id), price_id, proration)
        )
    }

    pub(crate) async fn set_quantity_impl(
        &self,
        subscription: &Subscription,
        quantity: i64,
    ) -> laravel::Result<Subscription> {
        dispatch!(
            self,
            set_quantity(
                subscription,
                None,
                quantity,
                ProrationBehavior::CreateProrations
            )
        )
    }

    pub(crate) async fn set_item_quantity_impl(
        &self,
        subscription: &Subscription,
        item_id: &str,
        quantity: i64,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription> {
        dispatch!(
            self,
            set_quantity(subscription, Some(item_id), quantity, proration)
        )
    }

    // -- Checkout and the customer portal ----------------------------------

    pub(crate) async fn checkout_impl(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
    ) -> laravel::Result<CheckoutSession> {
        dispatch!(
            self,
            create_checkout(
                customer_id,
                price_id,
                quantity,
                success_url,
                cancel_url,
                CheckoutOptions::default()
            )
        )
    }

    pub(crate) async fn checkout_payment_impl(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
    ) -> laravel::Result<CheckoutSession> {
        dispatch!(
            self,
            create_checkout(
                customer_id,
                price_id,
                quantity,
                success_url,
                cancel_url,
                CheckoutOptions {
                    mode: crate::models::CheckoutMode::Payment,
                    ..Default::default()
                }
            )
        )
    }

    pub(crate) async fn checkout_with_options_impl(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
        options: CheckoutOptions,
    ) -> laravel::Result<CheckoutSession> {
        dispatch!(
            self,
            create_checkout(
                customer_id,
                price_id,
                quantity,
                success_url,
                cancel_url,
                options
            )
        )
    }

    pub(crate) async fn billing_portal_impl(
        &self,
        customer_id: &str,
        return_url: &str,
    ) -> laravel::Result<PortalSession> {
        dispatch!(self, create_portal(customer_id, return_url))
    }

    // -- Invoices ----------------------------------------------------------

    pub(crate) async fn invoices_impl(
        &self,
        customer_id: &str,
        limit: u64,
    ) -> laravel::Result<Vec<Invoice>> {
        dispatch!(self, list_invoices(customer_id, limit))
    }

    pub(crate) async fn invoice_impl(&self, invoice_id: &str) -> laravel::Result<Invoice> {
        dispatch!(self, get_invoice(invoice_id))
    }

    // -- Webhooks ----------------------------------------------------------

    /// Verify a Stripe webhook's signature, parse it, deduplicate
    /// it, and dispatch it as a [`WebhookReceived`] framework
    /// event. This is what the built-in `POST /stripe/webhook`
    /// route calls. The dedup semantics are shared with Paddle;
    /// see [`Webhooks::handle`].
    #[cfg(feature = "stripe")]
    pub(crate) async fn handle_webhook_impl(
        &self,
        payload: &[u8],
        signature: &str,
    ) -> laravel::Result<WebhookEvent> {
        if !self.driver.is(BillingProvider::Stripe) {
            // Provider confusion: a Stripe-shaped delivery to a
            // Paddle app (or the reverse) is rejected before any
            // verification, never verified against the wrong
            // secret. A misconfigured service (uncompiled or
            // unknown provider) reports its own error instead.
            if let Some(message) = self.driver.unavailable_message() {
                return Err(laravel::Error::msg(message.to_owned()));
            }
            log::warn!(
                "cashier: a Stripe webhook arrived but the provider is {}; rejecting it",
                self.provider()
            );
            return Err(laravel::abort_with(
                400,
                "this app bills through Paddle, not Stripe",
            ));
        }
        verify_signature(
            payload,
            signature,
            &self.config.webhook_secret,
            self.config.webhook_tolerance,
        )?;
        let value: Json = serde_json::from_slice(payload)?;
        // Test/live confusion: a test-mode event must never
        // grant anything in a live app (or the reverse), even
        // when the wrong endpoint secret was configured.
        let livemode = value.get("livemode").and_then(Json::as_bool);
        let key = &self.config.secret_key;
        // Restricted keys (`rk_`) carry the same live/test split
        // as secret keys. A missing `livemode` matches neither
        // side and is refused for both: a test-mode event must
        // not slip into a live app (or the reverse) by omitting
        // the field.
        let live_key = key.starts_with("sk_live_") || key.starts_with("rk_live_");
        let test_key = key.starts_with("sk_test_") || key.starts_with("rk_test_");
        if (live_key && livemode != Some(true)) || (test_key && livemode != Some(false)) {
            log::warn!("cashier: webhook livemode does not match the secret key, rejecting it");
            return Err(laravel::abort_with(
                400,
                "the webhook's livemode does not match this app's Stripe key",
            ));
        }
        let Some(event_id) = value
            .get("id")
            .and_then(Json::as_str)
            .filter(|id| valid_event_id(id))
        else {
            log::warn!("cashier: verified webhook has no event id, rejecting it");
            return Err(laravel::abort_with(400, "a Stripe webhook needs an `id`"));
        };
        let event_id = event_id.to_owned();
        let event = WebhookEvent::from_json(&value)?;
        log::info!(
            "cashier: webhook received: {} (id {})",
            event.kind(),
            event_id
        );
        // The Stripe dedup key keeps its pre-Paddle shape exactly,
        // so an upgrade does not re-fire in-flight retries.
        let key = format!("cashier:webhook:{event_id}");
        let dispatched = event.clone();
        let dispatched_id = event_id.clone();
        dedup_and_dispatch(&key, &event_id, "Stripe", move || async move {
            laravel::event::dispatch(WebhookReceived {
                event: dispatched,
                id: Some(dispatched_id),
            })
            .await
        })
        .await?;
        Ok(event)
    }

    /// Verify a Paddle webhook's signature, parse it, deduplicate
    /// it, and dispatch it as a [`PaddleWebhookReceived`] framework
    /// event. This is what the built-in `POST /paddle/webhook`
    /// route calls, with the same dedup semantics as Stripe.
    #[cfg(feature = "paddle")]
    pub(crate) async fn handle_paddle_webhook_impl(
        &self,
        payload: &[u8],
        signature: &str,
    ) -> laravel::Result<PaddleWebhookEvent> {
        if !self.driver.is(BillingProvider::Paddle) {
            if let Some(message) = self.driver.unavailable_message() {
                return Err(laravel::Error::msg(message.to_owned()));
            }
            log::warn!(
                "cashier: a Paddle webhook arrived but the provider is {}; rejecting it",
                self.provider()
            );
            return Err(laravel::abort_with(
                400,
                "this app bills through Stripe, not Paddle",
            ));
        }
        verify_paddle_signature(
            payload,
            signature,
            &self.config.paddle_webhook_secret,
            self.config.paddle_webhook_tolerance,
        )?;
        let value: Json = serde_json::from_slice(payload)?;
        let Some(event_id) = value
            .get("event_id")
            .and_then(Json::as_str)
            .filter(|id| valid_event_id(id))
        else {
            log::warn!("cashier: verified Paddle webhook has no event id, rejecting it");
            return Err(laravel::abort_with(
                400,
                "a Paddle webhook needs an `event_id`",
            ));
        };
        let event_id = event_id.to_owned();
        let event = PaddleWebhookEvent::from_json(&value)?;
        log::info!(
            "cashier: Paddle webhook received: {} (id {})",
            event.kind(),
            event_id
        );
        // Namespaced away from Stripe's keys: the two providers'
        // event ids can never collide in one store.
        let key = format!("cashier:webhook:paddle:{event_id}");
        let dispatched = event.clone();
        let dispatched_id = event_id.clone();
        dedup_and_dispatch(&key, &event_id, "Paddle", move || async move {
            laravel::event::dispatch(PaddleWebhookReceived {
                event: dispatched,
                id: Some(dispatched_id),
            })
            .await
        })
        .await?;
        Ok(event)
    }
}

/// An event id that may enter a cache key and a log line:
/// bounded, no controls, no `:` (which would let one provider's
/// id collide with the other's dedup namespace).
fn valid_event_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 255
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// The shared webhook deduplication, identical for both providers.
///
/// The handler claims the event id in the default cache store with
/// a short "processing" lease (5 minutes), dispatches, then records
/// it for 7 days. A crash during dispatch lets the lease expire, so
/// the provider's retry re-dispatches instead of losing the event.
/// A duplicate delivery returns without dispatching. The dedup is
/// only as durable as the cache store: it needs a durable shared
/// store (`database` or `redis`). On the default `memory` store it
/// is per-process and lost on restart, and on `discard` it cannot
/// store anything, so the handler fails closed with a 500 instead
/// of silently dropping the webhook. `cache:clear` also wipes dedup
/// state, so a retry inside the 7-day window re-fires after a
/// flush.
async fn dedup_and_dispatch<F, Fut>(
    key: &str,
    event_id: &str,
    provider_name: &str,
    dispatch: F,
) -> laravel::Result<()>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = laravel::Result<()>>,
{
    warn_about_nondurable_dedup_store();
    let lease = ExactDuration::from(PROCESSING_LEASE);
    // Claim with an owner token, not a fixed marker: on a database
    // cache store, Laravel Rust 0.5 retries a lost-connection
    // write once, so our own claim insert can commit and the
    // retry then report `add == false`. Reading the value back
    // distinguishes "I claimed it" (my token) from a real
    // duplicate — otherwise the event would be swallowed as a
    // duplicate and never dispatched.
    let owner = {
        use rand::RngCore as _;
        let mut bytes = [0u8; 16];
        rand::rng().fill_bytes(&mut bytes);
        format!(
            "processing:{}",
            bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
        )
    };
    if !cache::add(key, owner.as_str(), lease).await? {
        let existing: Option<String> = cache::get(key).await?;
        if existing.as_deref() == Some(owner.as_str()) {
            // Our claim landed; fall through to dispatch.
        } else if existing.is_none() {
            log::error!(
                "cashier: the default cache store did not keep the webhook dedup key for {event_id}; refusing the webhook instead of dropping it silently (configure a durable shared cache store: database or redis)"
            );
            return Err(laravel::Error::msg(
                "the webhook dedup store is not durable: configure a durable shared cache store (database or redis), never memory or discard",
            ));
        } else {
            log::info!("cashier: duplicate webhook {event_id}, dropping it");
            return Ok(());
        }
    }

    if let Err(error) = dispatch().await {
        // The listener failed: forget the claim so the provider's
        // retry re-fires, instead of marking a failed delivery as
        // done.
        let _ = cache::forget(key).await;
        log::warn!(
            "cashier: webhook {event_id} dispatch failed, the dedup claim was released so {provider_name}'s retry re-fires: {error}"
        );
        return Err(error);
    }
    // The event dispatched: upgrade the short processing lease to
    // the full 7-day dedup window. If the store cannot be written,
    // the event was still dispatched, so log it and carry on: the
    // lease expires in minutes and a retry then re-dispatches.
    if let Err(error) = cache::put(key, "done", ExactDuration::from(DEDUP_TTL)).await {
        log::warn!(
            "cashier: webhook {event_id} dispatched but the dedup key could not be stored for 7 days: {error}"
        );
    }
    Ok(())
}

/// Warn once per process when the default cache store cannot back the
/// webhook dedup durably. The store's name is usually its driver
/// (`memory`, `database`, `redis`, `discard`); an app that named a
/// durable store something else still gets the documentation, and a
/// `discard` store fails closed per webhook anyway.
fn warn_about_nondurable_dedup_store() {
    if DEDUP_STORE_WARNED.swap(true, Ordering::Relaxed) {
        return;
    }
    let name = cache::manager().default_store_name().to_owned();
    if name == "memory" || name == "discard" {
        log::warn!(
            "cashier: webhook dedup uses the default cache store ({name}), which does not persist across restarts or processes; use a durable shared store (database or redis) in production, or provider retries will re-fire webhooks"
        );
    }
}

// -- Concept classes -------------------------------------------------------
//
// One class per concern, reached through the accessors on `Cashier`.
// Each holds a clone of the service (client + config), so a concept
// value can be stored and reused, and `with_idempotency_key` on the
// service carries into every concept built from it.

/// Customers. Reach it through [`Cashier::customers`].
pub struct Customers {
    cashier: Cashier,
}

impl Customers {
    /// Create a customer with an email and a name. On Paddle, a
    /// second customer with the same email is rejected.
    pub async fn create(&self, email: &str, name: Option<&str>) -> laravel::Result<Customer> {
        self.cashier.create_customer_impl(email, name).await
    }

    /// Create a customer for a billable record, from its email
    /// and name. Fails when the record has no email.
    pub async fn create_for(&self, billable: &impl Billable) -> laravel::Result<Customer> {
        self.cashier.create_customer_for_impl(billable).await
    }

    /// Retrieve a customer by id.
    pub async fn get(&self, customer_id: &str) -> laravel::Result<Customer> {
        self.cashier.customer_impl(customer_id).await
    }

    /// Update a customer's email and/or name.
    pub async fn update(
        &self,
        customer_id: &str,
        email: Option<&str>,
        name: Option<&str>,
    ) -> laravel::Result<Customer> {
        self.cashier
            .update_customer_impl(customer_id, email, name)
            .await
    }
}

/// Subscriptions and the gating checks. Reach it through
/// [`Cashier::subscriptions`].
pub struct Subscriptions {
    cashier: Cashier,
}

impl Subscriptions {
    /// Subscribe `customer_id` to `price_id`, one seat, no trial.
    ///
    /// On Paddle this fails: Paddle is merchant of record and
    /// collects the payment method itself, so a subscription
    /// starts at Checkout. Use `checkout().create(...)` with a
    /// recurring price and read the subscription from the
    /// `subscription.created` webhook.
    pub async fn create(&self, customer_id: &str, price_id: &str) -> laravel::Result<Subscription> {
        self.cashier.subscribe_impl(customer_id, price_id).await
    }

    /// Subscribe `customer_id` to `price_id`, `quantity` seats, with
    /// a trial of `trial_days` days. On Paddle this fails: trials
    /// live on the Paddle price, not on subscription creation.
    pub async fn create_with_trial(
        &self,
        customer_id: &str,
        price_id: &str,
        quantity: i64,
        trial_days: u32,
    ) -> laravel::Result<Subscription> {
        self.cashier
            .subscribe_with_trial_impl(customer_id, price_id, quantity, trial_days)
            .await
    }

    /// Retrieve a subscription by id.
    pub async fn get(&self, subscription_id: &str) -> laravel::Result<Subscription> {
        self.cashier.subscription_impl(subscription_id).await
    }

    /// Cancel a subscription. With `at_period_end`, it stays active
    /// until the current period ends (a grace period); otherwise it
    /// ends now. The same on both providers.
    pub async fn cancel(
        &self,
        subscription_id: &str,
        at_period_end: bool,
    ) -> laravel::Result<Subscription> {
        self.cashier
            .cancel_subscription_impl(subscription_id, at_period_end)
            .await
    }

    /// Resume a subscription so it bills again: one cancelled at
    /// period end (both providers), or a paused one (Paddle).
    pub async fn resume(&self, subscription_id: &str) -> laravel::Result<Subscription> {
        self.cashier.resume_subscription_impl(subscription_id).await
    }

    /// Pause a subscription, at period end or immediately.
    /// Paddle only: on Stripe this fails with a pointer to
    /// cancel-at-period-end plus resume.
    pub async fn pause(
        &self,
        subscription_id: &str,
        at_period_end: bool,
    ) -> laravel::Result<Subscription> {
        self.cashier
            .pause_subscription_impl(subscription_id, at_period_end)
            .await
    }

    /// Swap a subscription to another price, prorating the change.
    pub async fn swap_price(
        &self,
        subscription: &Subscription,
        price_id: &str,
    ) -> laravel::Result<Subscription> {
        self.cashier.swap_price_impl(subscription, price_id).await
    }

    /// Swap one item of a subscription to another price, with the
    /// caller's proration choice.
    pub async fn swap_item_price(
        &self,
        subscription: &Subscription,
        item_id: &str,
        price_id: &str,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription> {
        self.cashier
            .swap_item_price_impl(subscription, item_id, price_id, proration)
            .await
    }

    /// Change how many seats a subscription bills.
    pub async fn set_quantity(
        &self,
        subscription: &Subscription,
        quantity: i64,
    ) -> laravel::Result<Subscription> {
        self.cashier.set_quantity_impl(subscription, quantity).await
    }

    /// Change one item's quantity, with the caller's proration choice.
    pub async fn set_item_quantity(
        &self,
        subscription: &Subscription,
        item_id: &str,
        quantity: i64,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription> {
        self.cashier
            .set_item_quantity_impl(subscription, item_id, quantity, proration)
            .await
    }

    /// Whether the billable record has a current subscription
    /// (active or trialing) with the provider.
    pub async fn is_subscribed(&self, billable: &impl Billable) -> laravel::Result<bool> {
        self.cashier.subscribed_impl(billable).await
    }

    /// The billable record's current subscription (active or
    /// trialing), when it has one.
    pub async fn for_billable(
        &self,
        billable: &impl Billable,
    ) -> laravel::Result<Option<Subscription>> {
        self.cashier.subscription_for_impl(billable).await
    }
}

/// Checkout sessions. Reach it through [`Cashier::checkout`].
pub struct Checkout {
    cashier: Cashier,
}

impl Checkout {
    /// Create a Checkout session for a subscription to `price_id`.
    /// Returns the session; send the customer to its `url`.
    ///
    /// On Paddle the session is a transaction with a hosted
    /// checkout URL (composed from the default payment link in
    /// Paddle's checkout settings), and both `success_url` and
    /// `cancel_url` are unused: Paddle's transaction API has no
    /// redirect fields, an abandoned checkout simply stays
    /// unpaid, and the success redirect is `settings.successUrl`
    /// in Paddle.js on your payment-link page.
    pub async fn create(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
    ) -> laravel::Result<CheckoutSession> {
        self.cashier
            .checkout_impl(customer_id, price_id, quantity, success_url, cancel_url)
            .await
    }

    /// Create a Checkout session for a one-time payment of `price_id`.
    pub async fn create_payment(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
    ) -> laravel::Result<CheckoutSession> {
        self.cashier
            .checkout_payment_impl(customer_id, price_id, quantity, success_url, cancel_url)
            .await
    }

    /// Create a Checkout session with the caller's mode and
    /// promotion-code choice. Promotion codes are Stripe-only; on
    /// Paddle the option is rejected instead of ignored.
    pub async fn create_with_options(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
        options: CheckoutOptions,
    ) -> laravel::Result<CheckoutSession> {
        self.cashier
            .checkout_with_options_impl(
                customer_id,
                price_id,
                quantity,
                success_url,
                cancel_url,
                options,
            )
            .await
    }
}

/// Customer-portal sessions. Reach it through [`Cashier::portal`].
pub struct Portal {
    cashier: Cashier,
}

impl Portal {
    /// Create a customer-portal session for `customer_id`,
    /// returning the customer to `return_url` when they leave the
    /// portal. On Paddle there is no return URL (the portal is
    /// Paddle-hosted end to end) and the session URL is the
    /// authenticated overview link; deep links are on the Paddle
    /// client escape hatch.
    pub async fn create(
        &self,
        customer_id: &str,
        return_url: &str,
    ) -> laravel::Result<PortalSession> {
        self.cashier
            .billing_portal_impl(customer_id, return_url)
            .await
    }
}

/// Invoices. Reach it through [`Cashier::invoices`].
pub struct Invoices {
    cashier: Cashier,
}

impl Invoices {
    /// List a customer's invoices, newest first. On Paddle these
    /// are the customer's transactions, mapped: Paddle issued the
    /// invoices, and the PDF URL is fetched per transaction
    /// through the Paddle client.
    pub async fn list(&self, customer_id: &str, limit: u64) -> laravel::Result<Vec<Invoice>> {
        self.cashier.invoices_impl(customer_id, limit).await
    }

    /// Retrieve one invoice by id.
    pub async fn get(&self, invoice_id: &str) -> laravel::Result<Invoice> {
        self.cashier.invoice_impl(invoice_id).await
    }
}

/// Webhooks. Reach it through [`Cashier::webhooks`].
pub struct Webhooks {
    cashier: Cashier,
}

impl Webhooks {
    /// Verify a Stripe webhook's signature, parse it, deduplicate
    /// it in the default cache store, and dispatch it as a
    /// [`WebhookReceived`] framework event. This is what the
    /// built-in `POST /stripe/webhook` route calls.
    ///
    /// A missing webhook secret is a 500: the endpoint refuses to
    /// verify anything without one. A verified payload with no
    /// event id is a 400. A Stripe delivery to an app billing
    /// through Paddle is a 400, never verified against the wrong
    /// secret. The dedup needs a durable shared cache store
    /// (`database` or `redis`); see the deduplication section of
    /// DOCUMENTATION.md.
    #[cfg(feature = "stripe")]
    pub async fn handle(&self, payload: &[u8], signature: &str) -> laravel::Result<WebhookEvent> {
        self.cashier.handle_webhook_impl(payload, signature).await
    }

    /// Receive a Stripe webhook straight from the framework
    /// request: the request-based path for your own endpoint.
    ///
    /// The exact raw body bytes and the `Stripe-Signature` header
    /// are read from `request` for you, then the delivery goes
    /// through [`Webhooks::handle`] with the configured secret:
    /// verify, parse, deduplicate, dispatch. The signature is
    /// checked over the bytes Stripe sent, never over a
    /// re-serialized body. In a handler the framework has
    /// already read the body; in middleware this reads it first,
    /// under the route's body limit. A multipart body has no raw
    /// bytes to verify and is refused with a 400, as is a missing
    /// signature header.
    #[cfg(feature = "stripe")]
    pub async fn handle_request(
        &self,
        request: &mut laravel::http::Request,
    ) -> laravel::Result<WebhookEvent> {
        crate::http::load_webhook_body(request).await?;
        let payload = request
            .content()
            .ok_or_else(|| laravel::abort_with(400, "the webhook has no body"))?;
        let signature = request
            .header(crate::webhook::STRIPE_SIGNATURE_HEADER)
            .ok_or_else(|| {
                laravel::abort_with(400, "the webhook has no Stripe-Signature header")
            })?;
        self.handle(payload, signature).await
    }

    /// Verify a Paddle webhook's signature, parse it, deduplicate
    /// it in the default cache store, and dispatch it as a
    /// [`PaddleWebhookReceived`] framework event. This is what the
    /// built-in `POST /paddle/webhook` route calls, with exactly
    /// the dedup semantics of the Stripe handler (leased claim,
    /// fail-closed discard store, durable store required).
    ///
    /// A missing webhook secret is a 500. A verified payload with
    /// no `event_id` is a 400. A Paddle delivery to an app billing
    /// through Stripe is a 400, never verified against the wrong
    /// secret.
    #[cfg(feature = "paddle")]
    pub async fn handle_paddle(
        &self,
        payload: &[u8],
        signature: &str,
    ) -> laravel::Result<PaddleWebhookEvent> {
        self.cashier
            .handle_paddle_webhook_impl(payload, signature)
            .await
    }

    /// Receive a Paddle webhook straight from the framework
    /// request: the request-based path for your own endpoint.
    ///
    /// The exact raw body bytes and the `Paddle-Signature` header
    /// are read from `request` for you, then the delivery goes
    /// through [`Webhooks::handle_paddle`] with the configured
    /// secret: verify, parse, deduplicate, dispatch. The
    /// signature is checked over the bytes Paddle sent, never
    /// over a re-serialized body. In a handler the framework has
    /// already read the body; in middleware this reads it first,
    /// under the route's body limit. A multipart body has no raw
    /// bytes to verify and is refused with a 400, as is a missing
    /// signature header.
    #[cfg(feature = "paddle")]
    pub async fn handle_paddle_request(
        &self,
        request: &mut laravel::http::Request,
    ) -> laravel::Result<PaddleWebhookEvent> {
        crate::http::load_webhook_body(request).await?;
        let payload = request
            .content()
            .ok_or_else(|| laravel::abort_with(400, "the webhook has no body"))?;
        let signature = request
            .header(crate::paddle::PADDLE_SIGNATURE_HEADER)
            .ok_or_else(|| {
                laravel::abort_with(400, "the webhook has no Paddle-Signature header")
            })?;
        self.handle_paddle(payload, signature).await
    }
}

// -- Deprecated pre-0.5.0 flat aliases --------------------------------------
//
// Every method below sat flat on `Cashier` before 0.5.0. They remain
// as deprecated aliases delegating to their concept class, with the
// replacement named in the deprecation warning. Two flat methods are
// gone instead of deprecated, because their names are now the
// concept accessors: `checkout(...)` is `checkout().create(...)`
// and `invoices(...)` is `invoices().list(...)`.

#[allow(deprecated)]
impl Cashier {
    /// Create a customer with an email and a name. On Paddle, a
    /// second customer with the same email is rejected.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.customers().create(email, name)`"
    )]
    pub async fn create_customer(
        &self,
        email: &str,
        name: Option<&str>,
    ) -> laravel::Result<Customer> {
        self.customers().create(email, name).await
    }

    /// Create a Stripe customer for a billable record.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.customers().create_for(billable)`"
    )]
    pub async fn create_customer_for(&self, billable: &impl Billable) -> laravel::Result<Customer> {
        self.customers().create_for(billable).await
    }

    /// Retrieve a customer by id.
    #[deprecated(since = "0.5.0", note = "use `cashier.customers().get(customer_id)`")]
    pub async fn customer(&self, customer_id: &str) -> laravel::Result<Customer> {
        self.customers().get(customer_id).await
    }

    /// Update a customer's email and/or name.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.customers().update(customer_id, email, name)`"
    )]
    pub async fn update_customer(
        &self,
        customer_id: &str,
        email: Option<&str>,
        name: Option<&str>,
    ) -> laravel::Result<Customer> {
        self.customers().update(customer_id, email, name).await
    }

    /// Whether the billable record has a current subscription.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.subscriptions().is_subscribed(billable)`"
    )]
    pub async fn subscribed(&self, billable: &impl Billable) -> laravel::Result<bool> {
        self.subscriptions().is_subscribed(billable).await
    }

    /// The billable record's current subscription, when it has one.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.subscriptions().for_billable(billable)`"
    )]
    pub async fn subscription_for(
        &self,
        billable: &impl Billable,
    ) -> laravel::Result<Option<Subscription>> {
        self.subscriptions().for_billable(billable).await
    }

    /// Subscribe `customer_id` to `price_id`, one seat, no trial.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.subscriptions().create(customer_id, price_id)`"
    )]
    pub async fn subscribe(
        &self,
        customer_id: &str,
        price_id: &str,
    ) -> laravel::Result<Subscription> {
        self.subscriptions().create(customer_id, price_id).await
    }

    /// Subscribe with seats and a trial.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.subscriptions().create_with_trial(customer_id, price_id, quantity, trial_days)`"
    )]
    pub async fn subscribe_with_trial(
        &self,
        customer_id: &str,
        price_id: &str,
        quantity: i64,
        trial_days: u32,
    ) -> laravel::Result<Subscription> {
        self.subscriptions()
            .create_with_trial(customer_id, price_id, quantity, trial_days)
            .await
    }

    /// Retrieve a subscription by id.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.subscriptions().get(subscription_id)`"
    )]
    pub async fn subscription(&self, subscription_id: &str) -> laravel::Result<Subscription> {
        self.subscriptions().get(subscription_id).await
    }

    /// Cancel a subscription.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.subscriptions().cancel(subscription_id, at_period_end)`"
    )]
    pub async fn cancel_subscription(
        &self,
        subscription_id: &str,
        at_period_end: bool,
    ) -> laravel::Result<Subscription> {
        self.subscriptions()
            .cancel(subscription_id, at_period_end)
            .await
    }

    /// Resume a subscription cancelled at period end.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.subscriptions().resume(subscription_id)`"
    )]
    pub async fn resume_subscription(
        &self,
        subscription_id: &str,
    ) -> laravel::Result<Subscription> {
        self.subscriptions().resume(subscription_id).await
    }

    /// Swap a subscription to another price.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.subscriptions().swap_price(subscription, price_id)`"
    )]
    pub async fn swap_price(
        &self,
        subscription: &Subscription,
        price_id: &str,
    ) -> laravel::Result<Subscription> {
        self.subscriptions()
            .swap_price(subscription, price_id)
            .await
    }

    /// Swap one item of a subscription to another price.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.subscriptions().swap_item_price(subscription, item_id, price_id, proration)`"
    )]
    pub async fn swap_item_price(
        &self,
        subscription: &Subscription,
        item_id: &str,
        price_id: &str,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription> {
        self.subscriptions()
            .swap_item_price(subscription, item_id, price_id, proration)
            .await
    }

    /// Change how many seats a subscription bills.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.subscriptions().set_quantity(subscription, quantity)`"
    )]
    pub async fn set_quantity(
        &self,
        subscription: &Subscription,
        quantity: i64,
    ) -> laravel::Result<Subscription> {
        self.subscriptions()
            .set_quantity(subscription, quantity)
            .await
    }

    /// Change one item's quantity.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.subscriptions().set_item_quantity(subscription, item_id, quantity, proration)`"
    )]
    pub async fn set_item_quantity(
        &self,
        subscription: &Subscription,
        item_id: &str,
        quantity: i64,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription> {
        self.subscriptions()
            .set_item_quantity(subscription, item_id, quantity, proration)
            .await
    }

    /// Create a Checkout session for a one-time payment.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.checkout().create_payment(customer_id, price_id, quantity, success_url, cancel_url)`"
    )]
    pub async fn checkout_payment(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
    ) -> laravel::Result<CheckoutSession> {
        self.checkout()
            .create_payment(customer_id, price_id, quantity, success_url, cancel_url)
            .await
    }

    /// Create a Checkout session with options.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.checkout().create_with_options(customer_id, price_id, quantity, success_url, cancel_url, options)`"
    )]
    pub async fn checkout_with_options(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
        options: CheckoutOptions,
    ) -> laravel::Result<CheckoutSession> {
        self.checkout()
            .create_with_options(
                customer_id,
                price_id,
                quantity,
                success_url,
                cancel_url,
                options,
            )
            .await
    }

    /// Create a billing-portal session.
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.portal().create(customer_id, return_url)`"
    )]
    pub async fn billing_portal(
        &self,
        customer_id: &str,
        return_url: &str,
    ) -> laravel::Result<PortalSession> {
        self.portal().create(customer_id, return_url).await
    }

    /// Retrieve one invoice by id.
    #[deprecated(since = "0.5.0", note = "use `cashier.invoices().get(invoice_id)`")]
    pub async fn invoice(&self, invoice_id: &str) -> laravel::Result<Invoice> {
        self.invoices().get(invoice_id).await
    }

    /// Verify, deduplicate, and dispatch a Stripe webhook.
    #[cfg(feature = "stripe")]
    #[deprecated(
        since = "0.5.0",
        note = "use `cashier.webhooks().handle(payload, signature)`"
    )]
    pub async fn handle_webhook(
        &self,
        payload: &[u8],
        signature: &str,
    ) -> laravel::Result<WebhookEvent> {
        self.webhooks().handle(payload, signature).await
    }
}

/// A record that can be billed: usually the app's user model. The
/// trait names the provider customer id and the contact details
/// the provider needs to create one; the `Cashier` service does
/// the billing.
///
/// Stripe and Paddle customer ids are different namespaces
/// (`cus_...` vs `ctm_...`), so a record that might bill through
/// either keeps both. A Stripe-only record implements
/// `stripe_customer_id` as before; a Paddle record implements
/// `paddle_customer_id` (and may leave `stripe_customer_id`
/// returning `None`).
pub trait Billable {
    /// The record's Stripe customer id, when it has one.
    fn stripe_customer_id(&self) -> Option<&str>;

    /// The record's Paddle customer id, when it has one.
    fn paddle_customer_id(&self) -> Option<&str> {
        None
    }

    /// The record's customer id with `provider`, when it has one.
    fn billing_customer_id(&self, provider: BillingProvider) -> Option<&str> {
        match provider {
            BillingProvider::Stripe => self.stripe_customer_id(),
            BillingProvider::Paddle => self.paddle_customer_id(),
        }
    }

    /// The email the provider creates the customer with.
    fn billable_email(&self) -> Option<&str>;

    /// The name the provider creates the customer with.
    fn billable_name(&self) -> Option<&str> {
        None
    }

    /// Whether the record already has a Stripe customer.
    fn has_stripe_id(&self) -> bool {
        self.stripe_customer_id().is_some()
    }

    /// Whether the record already has a Paddle customer.
    fn has_paddle_id(&self) -> bool {
        self.paddle_customer_id().is_some()
    }
}
