//! The Paddle driver: JSON calls to the Paddle Billing API through
//! the framework's HTTP client, so `client::fake()` intercepts them
//! in tests.
//!
//! Paddle is a merchant of record. It is the legal seller: it
//! calculates, collects, and remits sales tax and VAT, it issues
//! the invoices, and the customer pays Paddle, not you. That model
//! differs from Stripe in ways this module does not hide:
//!
//! - There is no "create a subscription" API call. A subscription
//!   starts when a checkout transaction for a recurring price is
//!   paid, so `subscriptions().create(...)` on Paddle fails with a
//!   pointer to Checkout instead of faking one.
//! - Checkout is a transaction. `checkout().create(...)` creates
//!   one and returns its hosted checkout URL; the same flow covers
//!   one-time prices and recurring prices, and Paddle.js overlay
//!   checkout in the browser is the other half (the crate is
//!   server-side only).
//! - Invoices are transactions. `invoices()` lists and retrieves
//!   transactions mapped into the unified [`Invoice`] shape, and
//!   the Paddle-issued invoice PDF comes from
//!   [`PaddleClient::transaction_invoice_url`].
//! - Trials live on the price, not on the subscription creation
//!   call, so `create_with_trial` is rejected on Paddle.
//! - Paddle has no idempotency-key header. A retried mutating call
//!   can run twice; the crate says so instead of sending a header
//!   Paddle would ignore.
//!
//! Responses use Paddle's envelope (`{data, meta}`); errors surface
//! Paddle's `code` and `detail`. Amounts arrive as strings in the
//! currency's minor unit and are parsed into the unified models'
//! `i64` minor units. Times arrive as RFC 3339 and are converted
//! to Unix seconds. `custom_data` becomes `metadata`.

use std::collections::HashMap;
use std::fmt;

use hmac::{Hmac, KeyInit, Mac};
use laravel::http::client::{self};
use serde_json::{json, Value as Json};
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::models::{
    CheckoutMode, CheckoutOptions, CheckoutSession, Customer, Invoice, ProrationBehavior,
    Subscription, SubscriptionItem, SubscriptionItems, SubscriptionStatus,
};
use crate::support::{
    metadata_from_custom_data, percent_encode, provider_client, rfc3339_to_unix, send_capped,
    validate_id, validate_limit, validate_positive_quantity, validate_quantity, validate_url,
};

/// The Paddle API version this client sends in the `Paddle-Version`
/// header. Pinning it keeps Paddle from changing the response shape
/// under the package.
pub const API_VERSION: &str = "1";

/// Which Paddle environment calls go to. Sandbox and live have
/// separate base URLs, API keys, customers, and webhook secrets; a
/// key for one is rejected by the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaddleEnvironment {
    /// `https://api.paddle.com`
    #[default]
    Live,
    /// `https://sandbox-api.paddle.com`
    Sandbox,
}

impl PaddleEnvironment {
    /// The API base URL for this environment.
    pub fn base_url(&self) -> &'static str {
        match self {
            Self::Live => "https://api.paddle.com",
            Self::Sandbox => "https://sandbox-api.paddle.com",
        }
    }
}

/// When a subscription change takes effect. Paddle's
/// `effective_from`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaddleEffectiveFrom {
    /// At the end of the current billing period (the default: the
    /// customer keeps what they paid for).
    #[default]
    NextBillingPeriod,
    /// Right now.
    Immediately,
}

impl PaddleEffectiveFrom {
    /// The value Paddle expects.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NextBillingPeriod => "next_billing_period",
            Self::Immediately => "immediately",
        }
    }
}

/// How Paddle bills a subscription item change. Paddle's
/// `proration_billing_mode`, in full: the unified
/// [`ProrationBehavior`] covers three of these, and this type is
/// the escape hatch for the other two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaddleProrationMode {
    /// Bill the prorated difference immediately.
    #[default]
    ProratedImmediately,
    /// Bill the prorated difference at the next renewal.
    ProratedNextBillingPeriod,
    /// Bill the full new amount immediately.
    FullImmediately,
    /// Bill the full new amount at the next renewal.
    FullNextBillingPeriod,
    /// Bill nothing for the change.
    DoNotBill,
}

impl PaddleProrationMode {
    /// The value Paddle expects.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ProratedImmediately => "prorated_immediately",
            Self::ProratedNextBillingPeriod => "prorated_next_billing_period",
            Self::FullImmediately => "full_immediately",
            Self::FullNextBillingPeriod => "full_next_billing_period",
            Self::DoNotBill => "do_not_bill",
        }
    }
}

impl From<ProrationBehavior> for PaddleProrationMode {
    fn from(proration: ProrationBehavior) -> Self {
        match proration {
            ProrationBehavior::CreateProrations => Self::ProratedImmediately,
            ProrationBehavior::None => Self::DoNotBill,
            ProrationBehavior::AlwaysInvoice => Self::FullImmediately,
        }
    }
}

/// One item of a Paddle subscription update: a price and how many.
/// An update's item list is the full list to keep; an item left out
/// is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaddleSubscriptionItem {
    /// The Paddle price id (`pri_...`).
    pub price_id: String,
    /// How many of the price.
    pub quantity: i64,
}

/// A Paddle transaction: the record of a checkout or a renewal, and
/// the thing Paddle issues invoices from. This is the typed escape
/// hatch behind `invoices()` and `checkout()`.
#[derive(Debug, Clone, PartialEq)]
pub struct PaddleTransaction {
    /// `txn_...`
    pub id: String,
    /// `draft`, `ready`, `billed`, `paid`, `completed`, `past_due`,
    /// or `canceled`.
    pub status: String,
    /// The customer id (`ctm_...`), when the transaction has one.
    pub customer_id: Option<String>,
    /// The subscription id (`sub_...`), when the transaction is for
    /// one.
    pub subscription_id: Option<String>,
    /// The Paddle-issued invoice number, when one exists.
    pub invoice_number: Option<String>,
    /// The three-letter currency code, lowercase.
    pub currency: String,
    /// The grand total (after tax and discount), in minor units.
    /// Paddle calculated the tax; this is what the customer pays.
    /// `-1` means the provider amount was missing or malformed:
    /// never treat it as a zero total.
    pub grand_total: i64,
    /// The tax portion of the grand total, in minor units.
    pub tax: i64,
    /// The hosted checkout URL, when checkout is enabled and a
    /// default payment link is set in the Paddle dashboard.
    pub checkout_url: Option<String>,
    /// The transaction's `custom_data`, as metadata.
    pub metadata: HashMap<String, String>,
    /// The raw transaction object, for fields this struct does not
    /// model.
    pub raw: Json,
}

impl PaddleTransaction {
    /// Whether the transaction is paid (`paid` or `completed`). A
    /// `billed` transaction is an issued invoice, not a payment.
    pub fn paid(&self) -> bool {
        matches!(self.status.as_str(), "paid" | "completed") && self.grand_total >= 0
    }
}

/// A Paddle customer-portal session: authenticated deep links into
/// Paddle's hosted portal. The links are temporary and sensitive:
/// mint one per click, never store them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaddlePortalSession {
    /// `cpls_...`
    pub id: String,
    /// The customer id (`ctm_...`).
    pub customer_id: String,
    /// The portal overview link.
    pub overview_url: String,
    /// Per-subscription deep links, for the subscriptions asked for.
    pub subscriptions: Vec<PaddlePortalSubscriptionLinks>,
}

/// Deep links for one subscription in a portal session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaddlePortalSubscriptionLinks {
    /// The subscription id (`sub_...`).
    pub id: String,
    /// Link to the subscription's cancel form.
    pub cancel_url: String,
    /// Link to the update-payment-method form.
    pub update_payment_method_url: String,
    /// Link to the subscription's portal page.
    pub view_url: String,
}

/// A client for the Paddle Billing API, authenticated with one API
/// key.
///
/// `Debug` is implemented by hand so the API key is never printed.
#[derive(Clone)]
pub struct PaddleClient {
    api_key: String,
    environment: PaddleEnvironment,
}

impl fmt::Debug for PaddleClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PaddleClient")
            .field("api_key", &"[redacted]")
            .field("environment", &self.environment)
            .finish()
    }
}

impl PaddleClient {
    /// A live-environment Paddle client authenticating with
    /// `api_key` (`pdl_live_apikey_...`).
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            environment: PaddleEnvironment::Live,
        }
    }

    /// A Paddle client for `environment`. Use
    /// [`PaddleEnvironment::Sandbox`] with a `pdl_sdbx_apikey_...`
    /// key while building.
    pub fn with_environment(api_key: impl Into<String>, environment: PaddleEnvironment) -> Self {
        Self {
            api_key: api_key.into(),
            environment,
        }
    }

    /// Whether the client has a key at all.
    pub fn has_key(&self) -> bool {
        !self.api_key.is_empty()
    }

    /// The environment this client calls.
    pub fn environment(&self) -> PaddleEnvironment {
        self.environment
    }

    fn request(&self, request: client::PendingRequest) -> client::PendingRequest {
        request
            .token(&self.api_key)
            .header("Paddle-Version", API_VERSION)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.environment.base_url())
    }

    fn require_key(&self) -> laravel::Result<()> {
        if self.api_key.is_empty() {
            return Err(laravel::Error::msg(
                "no Paddle API key is configured: set PADDLE_API_KEY",
            ));
        }
        Ok(())
    }

    /// One API call, unwrapping Paddle's `{data, meta}` envelope.
    async fn call(&self, request: client::PendingRequest) -> laravel::Result<Json> {
        self.require_key()?;
        let (status, body) = send_capped(self.request(request)).await?;
        if !(200..300).contains(&status) {
            return Err(paddle_error(status, &body));
        }
        let value: Json = serde_json::from_slice(&body).map_err(laravel::Error::from)?;
        Ok(value.get("data").cloned().unwrap_or(Json::Null))
    }

    async fn get(&self, path: &str) -> laravel::Result<Json> {
        self.call(provider_client().get(self.url(path))).await
    }

    async fn post(&self, path: &str, body: Json) -> laravel::Result<Json> {
        self.call(provider_client().post(self.url(path)).json(body))
            .await
    }

    async fn patch(&self, path: &str, body: Json) -> laravel::Result<Json> {
        self.call(provider_client().patch(self.url(path)).json(body))
            .await
    }

    // -- Customers ---------------------------------------------------------

    /// Create a customer with an email and a name. Paddle rejects a
    /// second customer with the same email; look the existing one
    /// up instead of creating duplicates.
    pub async fn create_customer(
        &self,
        email: &str,
        name: Option<&str>,
    ) -> laravel::Result<Customer> {
        let mut body = json!({ "email": email });
        if let Some(name) = name {
            body["name"] = json!(name);
        }
        Ok(customer_from_paddle(&self.post("/customers", body).await?))
    }

    /// Retrieve a customer by id (`ctm_...`).
    pub async fn get_customer(&self, customer_id: &str) -> laravel::Result<Customer> {
        validate_id(customer_id, "customer_id")?;
        let data = self
            .get(&format!("/customers/{}", percent_encode(customer_id)))
            .await?;
        Ok(customer_from_paddle(&data))
    }

    /// Update a customer's email and/or name.
    pub async fn update_customer(
        &self,
        customer_id: &str,
        email: Option<&str>,
        name: Option<&str>,
    ) -> laravel::Result<Customer> {
        validate_id(customer_id, "customer_id")?;
        let mut body = json!({});
        if let Some(email) = email {
            body["email"] = json!(email);
        }
        if let Some(name) = name {
            body["name"] = json!(name);
        }
        let data = self
            .patch(&format!("/customers/{}", percent_encode(customer_id)), body)
            .await?;
        Ok(customer_from_paddle(&data))
    }

    // -- Subscriptions -----------------------------------------------------
    //
    // There is deliberately no `create_subscription`: Paddle creates
    // a subscription when a checkout transaction for a recurring
    // price is paid. See `create_checkout_transaction`.

    /// Retrieve a subscription by id (`sub_...`).
    pub async fn get_subscription(&self, subscription_id: &str) -> laravel::Result<Subscription> {
        validate_id(subscription_id, "subscription_id")?;
        let data = self
            .get(&format!(
                "/subscriptions/{}",
                percent_encode(subscription_id)
            ))
            .await?;
        Ok(subscription_from_paddle(&data))
    }

    /// List a customer's subscriptions, newest first.
    pub async fn list_subscriptions(
        &self,
        customer_id: &str,
        limit: u64,
    ) -> laravel::Result<Vec<Subscription>> {
        validate_id(customer_id, "customer_id")?;
        validate_limit(limit)?;
        let path = format!(
            "/subscriptions?customer_id={}&per_page={limit}",
            percent_encode(customer_id)
        );
        let data = self.get(&path).await?;
        Ok(data
            .as_array()
            .map(|items| items.iter().map(subscription_from_paddle).collect())
            .unwrap_or_default())
    }

    /// Cancel a subscription. With `at_period_end` it stays active
    /// until the current period ends (a scheduled change); otherwise
    /// it cancels immediately.
    pub async fn cancel_subscription(
        &self,
        subscription_id: &str,
        at_period_end: bool,
    ) -> laravel::Result<Subscription> {
        let effective_from = if at_period_end {
            PaddleEffectiveFrom::NextBillingPeriod
        } else {
            PaddleEffectiveFrom::Immediately
        };
        let data = self
            .post(
                &format!("/subscriptions/{}/cancel", percent_encode(subscription_id)),
                json!({ "effective_from": effective_from.as_str() }),
            )
            .await?;
        Ok(subscription_from_paddle(&data))
    }

    /// Pause a subscription, at period end or immediately, optionally
    /// resuming automatically at `resume_at` (RFC 3339). Pausing is
    /// a Paddle-native operation with no Stripe equivalent in this
    /// crate, so it lives on the escape hatch and on
    /// `subscriptions().pause(...)` when the provider is Paddle.
    pub async fn pause_subscription(
        &self,
        subscription_id: &str,
        effective_from: PaddleEffectiveFrom,
        resume_at: Option<&str>,
    ) -> laravel::Result<Subscription> {
        let mut body = json!({ "effective_from": effective_from.as_str() });
        if let Some(resume_at) = resume_at {
            body["resume_at"] = json!(resume_at);
        }
        let data = self
            .post(
                &format!("/subscriptions/{}/pause", percent_encode(subscription_id)),
                body,
            )
            .await?;
        Ok(subscription_from_paddle(&data))
    }

    /// Resume a paused subscription. Paddle bills on resume unless
    /// the pause said otherwise. A canceled subscription cannot be
    /// resumed; resuming one whose cancel is merely scheduled
    /// removes the scheduled change instead (see
    /// [`PaddleClient::remove_scheduled_change`]).
    pub async fn resume_subscription(
        &self,
        subscription_id: &str,
    ) -> laravel::Result<Subscription> {
        let data = self
            .post(
                &format!("/subscriptions/{}/resume", percent_encode(subscription_id)),
                json!({ "effective_from": "immediately" }),
            )
            .await?;
        Ok(subscription_from_paddle(&data))
    }

    /// Remove a scheduled pause or cancellation, so the subscription
    /// carries on billing. This is Paddle's "resume" for a
    /// subscription cancelled at period end.
    pub async fn remove_scheduled_change(
        &self,
        subscription_id: &str,
    ) -> laravel::Result<Subscription> {
        let data = self
            .patch(
                &format!("/subscriptions/{}", percent_encode(subscription_id)),
                json!({ "scheduled_change": null }),
            )
            .await?;
        Ok(subscription_from_paddle(&data))
    }

    /// Activate a trialing subscription now: Paddle bills the first
    /// period and starts the billing cycle.
    pub async fn activate_subscription(
        &self,
        subscription_id: &str,
    ) -> laravel::Result<Subscription> {
        let data = self
            .post(
                &format!(
                    "/subscriptions/{}/activate",
                    percent_encode(subscription_id)
                ),
                json!({}),
            )
            .await?;
        Ok(subscription_from_paddle(&data))
    }

    /// Replace a subscription's items with `items` (the full list to
    /// keep), billing the change by `proration`. This one call is
    /// Paddle's swap and quantity change; the unified
    /// `swap_price` / `set_quantity` build the item list for you.
    pub async fn update_subscription_items(
        &self,
        subscription_id: &str,
        items: &[PaddleSubscriptionItem],
        proration: PaddleProrationMode,
    ) -> laravel::Result<Subscription> {
        validate_id(subscription_id, "subscription_id")?;
        if items.is_empty() {
            return Err(laravel::Error::msg(
                "a Paddle subscription update needs at least one item; cancel the subscription instead of emptying it",
            ));
        }
        for item in items {
            validate_id(&item.price_id, "price_id")?;
            validate_quantity(item.quantity)?;
            if item.quantity == 0 {
                return Err(laravel::Error::msg(
                    "a Paddle subscription item quantity must be at least 1; leave the item out of the update to remove it",
                ));
            }
        }
        let body = json!({
            "items": items.iter().map(|item| json!({
                "price_id": item.price_id,
                "quantity": item.quantity,
            })).collect::<Vec<_>>(),
            "proration_billing_mode": proration.as_str(),
        });
        let data = self
            .patch(
                &format!("/subscriptions/{}", percent_encode(subscription_id)),
                body,
            )
            .await?;
        Ok(subscription_from_paddle(&data))
    }

    /// Charge a subscription once for `items`, on top of its
    /// recurring billing. The escape hatch for add-ons and overages.
    pub async fn create_subscription_charge(
        &self,
        subscription_id: &str,
        items: &[PaddleSubscriptionItem],
        effective_from: PaddleEffectiveFrom,
    ) -> laravel::Result<PaddleTransaction> {
        validate_id(subscription_id, "subscription_id")?;
        if items.is_empty() {
            return Err(laravel::Error::msg(
                "a Paddle subscription charge needs at least one item",
            ));
        }
        for item in items {
            validate_id(&item.price_id, "price_id")?;
            validate_quantity(item.quantity)?;
            if item.quantity == 0 {
                return Err(laravel::Error::msg(
                    "a Paddle subscription charge item quantity must be at least 1",
                ));
            }
        }
        let body = json!({
            "items": items.iter().map(|item| json!({
                "price_id": item.price_id,
                "quantity": item.quantity,
            })).collect::<Vec<_>>(),
            "effective_from": effective_from.as_str(),
        });
        let data = self
            .post(
                &format!("/subscriptions/{}/charge", percent_encode(subscription_id)),
                body,
            )
            .await?;
        Ok(transaction_from_paddle(&data))
    }

    // -- Checkout (transactions) and the customer portal -------------------

    /// Create a checkout transaction for `price_id` and return it
    /// with its hosted checkout URL. Send the customer to that URL,
    /// or open Paddle.js overlay checkout in the browser with the
    /// transaction id. The URL is composed from your default
    /// payment link (an approved page hosting Paddle.js) under
    /// Paddle's checkout settings.
    ///
    /// Paddle's transaction API has no success or cancel redirect:
    /// the post-payment redirect is `settings.successUrl` in
    /// Paddle.js on the payment-link page, and an abandoned
    /// checkout simply stays unpaid. `checkout_url` optionally
    /// overrides the default payment link with another approved
    /// page; it is the page that opens checkout, not a success
    /// page.
    pub async fn create_checkout_transaction(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        checkout_url: Option<&str>,
        custom_data: Option<Json>,
    ) -> laravel::Result<PaddleTransaction> {
        if let Some(customer_id) = customer_id {
            validate_id(customer_id, "customer_id")?;
        }
        validate_id(price_id, "price_id")?;
        validate_positive_quantity(quantity)?;
        let mut body = json!({
            "items": [{ "price_id": price_id, "quantity": quantity }],
        });
        if let Some(checkout_url) = checkout_url {
            validate_url(checkout_url, "checkout_url")?;
            body["checkout"] = json!({ "url": checkout_url });
        }
        if let Some(customer_id) = customer_id {
            body["customer_id"] = json!(customer_id);
        }
        if let Some(custom_data) = custom_data {
            body["custom_data"] = custom_data;
        }
        let data = self.post("/transactions", body).await?;
        Ok(transaction_from_paddle(&data))
    }

    /// Create a Checkout session in the unified shape: a transaction
    /// for `price_id`, with the checkout URL as the session URL.
    /// `mode` is intent only on Paddle (a recurring price makes a
    /// subscription, a one-time price does not), and promotion
    /// codes are rejected: Paddle discounts go by discount id, so
    /// silently ignoring the option would mislead. `success_url`
    /// is accepted for API parity and not sent: Paddle has no such
    /// field, and the redirect is Paddle.js configuration.
    pub async fn create_checkout_session(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        _success_url: &str,
        options: CheckoutOptions,
    ) -> laravel::Result<CheckoutSession> {
        if options.allow_promotion_codes {
            return Err(laravel::Error::msg(
                "Paddle checkout has no promotion-code toggle: discounts are applied by discount id; use the Paddle transaction escape hatch",
            ));
        }
        let _ = options.mode;
        let transaction = self
            .create_checkout_transaction(customer_id, price_id, quantity, None, None)
            .await?;
        Ok(checkout_session_from_transaction(&transaction))
    }

    /// Create a customer-portal session for `customer_id`, with
    /// deep links for `subscription_ids` (at most 25, each belonging
    /// to the customer). Paddle has no return URL: the portal is
    /// Paddle-hosted end to end.
    pub async fn create_portal_session(
        &self,
        customer_id: &str,
        subscription_ids: &[&str],
    ) -> laravel::Result<PaddlePortalSession> {
        validate_id(customer_id, "customer_id")?;
        for subscription_id in subscription_ids {
            validate_id(subscription_id, "subscription_id")?;
        }
        if subscription_ids.len() > 25 {
            return Err(laravel::Error::msg(format!(
                "a Paddle portal session takes at most 25 subscription ids, got {}",
                subscription_ids.len()
            )));
        }
        let data = self
            .post(
                &format!("/customers/{}/portal-sessions", percent_encode(customer_id)),
                json!({ "subscription_ids": subscription_ids }),
            )
            .await?;
        Ok(portal_session_from_paddle(&data))
    }

    // -- Transactions and invoices -----------------------------------------

    /// List a customer's transactions, newest first. These are the
    /// records Paddle issues invoices from.
    pub async fn list_transactions(
        &self,
        customer_id: &str,
        limit: u64,
    ) -> laravel::Result<Vec<PaddleTransaction>> {
        validate_id(customer_id, "customer_id")?;
        validate_limit(limit)?;
        let path = format!(
            "/transactions?customer_id={}&per_page={limit}",
            percent_encode(customer_id)
        );
        let data = self.get(&path).await?;
        Ok(data
            .as_array()
            .map(|items| items.iter().map(transaction_from_paddle).collect())
            .unwrap_or_default())
    }

    /// Retrieve one transaction by id (`txn_...`).
    pub async fn get_transaction(
        &self,
        transaction_id: &str,
    ) -> laravel::Result<PaddleTransaction> {
        let data = self
            .get(&format!("/transactions/{}", percent_encode(transaction_id)))
            .await?;
        Ok(transaction_from_paddle(&data))
    }

    /// The URL of the Paddle-issued invoice PDF for a transaction.
    /// Available for `completed` transactions (and `billed`
    /// manually-collected ones), never for zero-value ones; the
    /// link expires after an hour. Paddle is the seller on the
    /// invoice, not you.
    pub async fn transaction_invoice_url(&self, transaction_id: &str) -> laravel::Result<String> {
        validate_id(transaction_id, "transaction_id")?;
        let data = self
            .get(&format!(
                "/transactions/{}/invoice",
                percent_encode(transaction_id)
            ))
            .await?;
        data.get("url")
            .and_then(Json::as_str)
            .map(str::to_owned)
            .ok_or_else(|| {
                laravel::Error::msg("Paddle returned no invoice URL for this transaction")
            })
    }

    /// List a customer's invoices in the unified shape: their
    /// transactions, mapped. The invoice PDF URL is not in the list
    /// response; fetch it per transaction with
    /// [`PaddleClient::transaction_invoice_url`].
    pub async fn list_invoices(
        &self,
        customer_id: &str,
        limit: u64,
    ) -> laravel::Result<Vec<Invoice>> {
        Ok(self
            .list_transactions(customer_id, limit)
            .await?
            .iter()
            .map(invoice_from_transaction)
            .collect())
    }

    /// Retrieve one invoice in the unified shape, by transaction id.
    pub async fn get_invoice(&self, transaction_id: &str) -> laravel::Result<Invoice> {
        validate_id(transaction_id, "transaction_id")?;
        let transaction = self.get_transaction(transaction_id).await?;
        Ok(invoice_from_transaction(&transaction))
    }
}

// -- Mapping Paddle objects into the unified models -------------------------

fn text<'a>(value: &'a Json, field: &str) -> Option<&'a str> {
    value.get(field).and_then(Json::as_str)
}

fn unix(value: &Json, field: &str) -> i64 {
    text(value, field).and_then(rfc3339_to_unix).unwrap_or(0)
}

fn unix_opt(value: &Json, field: &str) -> Option<i64> {
    text(value, field).and_then(rfc3339_to_unix)
}

/// A Paddle amount: a string in minor units (`"2000"`), never
/// negative. Anything else — a JSON number, a decimal string, an
/// overflowing or negative value — is `None`, not zero: a paid
/// transaction with a silently-zeroed total is a free order.
fn amount(value: Option<&Json>) -> Option<i64> {
    value
        .and_then(Json::as_str)
        .and_then(|text| text.parse::<i64>().ok())
        .filter(|amount| *amount >= 0)
}

pub(crate) fn customer_from_paddle(data: &Json) -> Customer {
    Customer {
        id: text(data, "id").unwrap_or_default().to_owned(),
        email: text(data, "email").map(str::to_owned),
        name: text(data, "name").map(str::to_owned),
        created: unix(data, "created_at"),
        metadata: metadata_from_custom_data(data.get("custom_data")),
    }
}

fn status_from_paddle(status: &str) -> SubscriptionStatus {
    match status {
        "active" => SubscriptionStatus::Active,
        "trialing" => SubscriptionStatus::Trialing,
        "past_due" => SubscriptionStatus::PastDue,
        "paused" => SubscriptionStatus::Paused,
        "canceled" => SubscriptionStatus::Canceled,
        // A status Paddle added after this crate was written parses
        // as Unknown, and no helper treats it as current.
        _ => SubscriptionStatus::Unknown,
    }
}

pub(crate) fn subscription_from_paddle(data: &Json) -> Subscription {
    let status = status_from_paddle(text(data, "status").unwrap_or_default());
    let period = data.get("current_billing_period");
    let scheduled = data.get("scheduled_change");
    let cancel_scheduled = scheduled.and_then(|change| text(change, "action")) == Some("cancel");
    let canceled_at = unix_opt(data, "canceled_at");
    let items = data
        .get("items")
        .and_then(Json::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let price = item.get("price").cloned().unwrap_or(Json::Null);
                    let unit_price = price.get("unit_price");
                    let cycle = price.get("billing_cycle");
                    SubscriptionItem {
                        // Paddle subscription items have no id of
                        // their own; the price id identifies the
                        // item, and updates name items by price.
                        id: text(&price, "id").unwrap_or_default().to_owned(),
                        price: crate::models::Price {
                            id: text(&price, "id").unwrap_or_default().to_owned(),
                            unit_amount: unit_price
                                .and_then(|unit| unit.get("amount"))
                                .and_then(|value| amount(Some(value))),
                            currency: unit_price
                                .and_then(|unit| text(unit, "currency_code"))
                                .unwrap_or_default()
                                .to_ascii_lowercase(),
                            recurring: cycle.map(|cycle| crate::models::PriceRecurring {
                                interval: text(cycle, "interval").unwrap_or_default().to_owned(),
                                interval_count: cycle
                                    .get("frequency")
                                    .and_then(Json::as_i64)
                                    .unwrap_or(1),
                            }),
                        },
                        quantity: item
                            .get("quantity")
                            .and_then(Json::as_i64)
                            .filter(|quantity| (1..=1_000_000).contains(quantity))
                            .unwrap_or(0),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Subscription {
        id: text(data, "id").unwrap_or_default().to_owned(),
        customer: text(data, "customer_id").unwrap_or_default().to_owned(),
        status,
        current_period_start: period.map(|p| unix(p, "starts_at")).unwrap_or(0),
        // A present billing period whose `ends_at` is missing or
        // malformed maps to 1 (long past), not 0: 0 means
        // "unknown" to `Subscription::active`, so a garbled end
        // would otherwise grant access forever. No period at
        // all (a trial before its first period) stays 0.
        current_period_end: match period {
            Some(p) => unix_opt(p, "ends_at").unwrap_or(1),
            None => 0,
        },
        trial_start: None,
        trial_end: None,
        cancel_at_period_end: cancel_scheduled,
        canceled_at,
        ended_at: if status == SubscriptionStatus::Canceled {
            canceled_at
        } else {
            None
        },
        metadata: metadata_from_custom_data(data.get("custom_data")),
        items: SubscriptionItems { data: items },
    }
}

pub(crate) fn transaction_from_paddle(data: &Json) -> PaddleTransaction {
    let totals = data
        .get("details")
        .and_then(|details| details.get("totals"));
    PaddleTransaction {
        id: text(data, "id").unwrap_or_default().to_owned(),
        status: text(data, "status").unwrap_or_default().to_owned(),
        customer_id: text(data, "customer_id").map(str::to_owned),
        subscription_id: text(data, "subscription_id").map(str::to_owned),
        invoice_number: text(data, "invoice_number").map(str::to_owned),
        currency: text(data, "currency_code")
            .unwrap_or_default()
            .to_ascii_lowercase(),
        grand_total: amount(totals.and_then(|totals| totals.get("grand_total"))).unwrap_or(-1),
        tax: amount(totals.and_then(|totals| totals.get("tax"))).unwrap_or(-1),
        checkout_url: data
            .get("checkout")
            .and_then(|checkout| text(checkout, "url"))
            .map(str::to_owned),
        metadata: metadata_from_custom_data(data.get("custom_data")),
        raw: data.clone(),
    }
}

/// A transaction as a unified invoice. Paddle issues the invoice;
/// the status maps onto the unified vocabulary (`paid`, `open`,
/// `void`), and the PDF URL is fetched separately.
pub(crate) fn invoice_from_transaction(transaction: &PaddleTransaction) -> Invoice {
    // `paid` requires the transaction itself to be paid: a
    // `paid`/`completed` status with a missing or malformed
    // amount (the `-1` sentinel) is an open invoice, never a
    // paid one — status alone must not grant anything.
    let status = match transaction.status.as_str() {
        "paid" | "completed" if transaction.paid() => "paid",
        "canceled" => "void",
        _ => "open",
    };
    Invoice {
        id: transaction.id.clone(),
        customer: transaction.customer_id.clone().unwrap_or_default(),
        subscription: transaction.subscription_id.clone(),
        status: Some(status.to_string()),
        number: transaction.invoice_number.clone(),
        amount_due: transaction.grand_total,
        amount_paid: if transaction.paid() {
            transaction.grand_total
        } else {
            0
        },
        total: transaction.grand_total,
        currency: transaction.currency.clone(),
        created: unix(&transaction.raw, "created_at"),
        period_start: transaction
            .raw
            .get("billing_period")
            .map(|period| unix(period, "starts_at")),
        period_end: transaction
            .raw
            .get("billing_period")
            .map(|period| unix(period, "ends_at")),
        hosted_invoice_url: None,
        invoice_pdf: None,
        metadata: transaction.metadata.clone(),
    }
}

pub(crate) fn checkout_session_from_transaction(
    transaction: &PaddleTransaction,
) -> CheckoutSession {
    let recurring = transaction
        .raw
        .get("items")
        .and_then(Json::as_array)
        .is_some_and(|items| {
            items.iter().any(|item| {
                item.get("price")
                    .is_some_and(|price| !price.get("billing_cycle").is_none_or(Json::is_null))
            })
        });
    CheckoutSession {
        id: transaction.id.clone(),
        url: transaction.checkout_url.clone(),
        customer: transaction.customer_id.clone(),
        subscription: transaction.subscription_id.clone(),
        mode: if recurring || transaction.subscription_id.is_some() {
            CheckoutMode::Subscription.as_str().to_string()
        } else {
            CheckoutMode::Payment.as_str().to_string()
        },
        status: Some(
            if transaction.paid() {
                "complete"
            } else {
                "open"
            }
            .to_string(),
        ),
        payment_status: Some(if transaction.paid() { "paid" } else { "unpaid" }.to_string()),
        amount_total: (transaction.grand_total >= 0).then_some(transaction.grand_total),
        currency: (!transaction.currency.is_empty()).then(|| transaction.currency.clone()),
        client_reference_id: None,
        metadata: transaction.metadata.clone(),
    }
}

pub(crate) fn portal_session_from_paddle(data: &Json) -> PaddlePortalSession {
    let urls = data.get("urls").cloned().unwrap_or(Json::Null);
    let subscriptions = urls
        .get("subscriptions")
        .and_then(Json::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| PaddlePortalSubscriptionLinks {
                    id: text(item, "id").unwrap_or_default().to_owned(),
                    cancel_url: text(item, "cancel_subscription")
                        .unwrap_or_default()
                        .to_owned(),
                    update_payment_method_url: text(item, "update_subscription_payment_method")
                        .unwrap_or_default()
                        .to_owned(),
                    view_url: text(item, "view_subscription")
                        .unwrap_or_default()
                        .to_owned(),
                })
                .collect()
        })
        .unwrap_or_default();
    PaddlePortalSession {
        id: text(data, "id").unwrap_or_default().to_owned(),
        customer_id: text(data, "customer_id").unwrap_or_default().to_owned(),
        overview_url: urls
            .get("general")
            .and_then(|general| text(general, "overview"))
            .unwrap_or_default()
            .to_owned(),
        subscriptions,
    }
}

/// Turn a Paddle error response into a readable error. Paddle
/// answers a failed call with
/// `{"error": {"type": "...", "code": "...", "detail": "..."}}`;
/// surface the code and detail, never the API key.
fn paddle_error(status: u16, body: &[u8]) -> laravel::Error {
    if let Ok(value) = serde_json::from_slice::<Json>(body) {
        let detail = value
            .get("error")
            .and_then(|error| error.get("detail"))
            .and_then(Json::as_str);
        if let Some(detail) = detail {
            let code = value
                .get("error")
                .and_then(|error| error.get("code"))
                .and_then(Json::as_str)
                .unwrap_or("api_error");
            return laravel::Error::msg(format!("Paddle ({code}): {detail}"));
        }
    }
    laravel::Error::msg(format!("Paddle request failed with status {status}"))
}

// -- Webhooks ---------------------------------------------------------------

/// The header Paddle sends the webhook signature in.
pub const PADDLE_SIGNATURE_HEADER: &str = "Paddle-Signature";

/// The framework event a verified Paddle webhook dispatches.
#[derive(Debug, Clone)]
pub struct PaddleWebhookReceived {
    /// The verified, parsed webhook.
    pub event: PaddleWebhookEvent,
    /// The Paddle event id (`evt_...`), the deduplication key.
    /// Always set for events the built-in route dispatches.
    pub id: Option<String>,
}

/// A Paddle webhook, parsed into the object it carries. Anything
/// Cashier does not model arrives as
/// [`PaddleWebhookEvent::Unknown`], so no webhook is ever dropped
/// silently.
#[derive(Debug, Clone)]
pub enum PaddleWebhookEvent {
    /// `customer.created`
    CustomerCreated(Customer),
    /// `customer.updated`
    CustomerUpdated(Customer),
    /// `subscription.created`
    SubscriptionCreated(Subscription),
    /// `subscription.trialing`
    SubscriptionTrialing(Subscription),
    /// `subscription.activated`
    SubscriptionActivated(Subscription),
    /// `subscription.updated`
    SubscriptionUpdated(Subscription),
    /// `subscription.paused`
    SubscriptionPaused(Subscription),
    /// `subscription.resumed`
    SubscriptionResumed(Subscription),
    /// `subscription.past_due`
    SubscriptionPastDue(Subscription),
    /// `subscription.canceled`
    SubscriptionCanceled(Subscription),
    /// `transaction.paid`
    TransactionPaid(PaddleTransaction),
    /// `transaction.completed`
    TransactionCompleted(PaddleTransaction),
    /// `transaction.billed` (an invoice was issued)
    TransactionBilled(PaddleTransaction),
    /// `transaction.payment_failed`
    TransactionPaymentFailed(PaddleTransaction),
    /// `transaction.past_due`
    TransactionPastDue(PaddleTransaction),
    /// Any other event type, with its type name and raw data.
    Unknown {
        /// The event's type, such as `adjustment.created`.
        kind: String,
        /// The event's `data`, unparsed.
        data: Json,
    },
}

impl PaddleWebhookEvent {
    /// The event's type, such as `subscription.created`.
    pub fn kind(&self) -> &str {
        match self {
            Self::CustomerCreated(_) => "customer.created",
            Self::CustomerUpdated(_) => "customer.updated",
            Self::SubscriptionCreated(_) => "subscription.created",
            Self::SubscriptionTrialing(_) => "subscription.trialing",
            Self::SubscriptionActivated(_) => "subscription.activated",
            Self::SubscriptionUpdated(_) => "subscription.updated",
            Self::SubscriptionPaused(_) => "subscription.paused",
            Self::SubscriptionResumed(_) => "subscription.resumed",
            Self::SubscriptionPastDue(_) => "subscription.past_due",
            Self::SubscriptionCanceled(_) => "subscription.canceled",
            Self::TransactionPaid(_) => "transaction.paid",
            Self::TransactionCompleted(_) => "transaction.completed",
            Self::TransactionBilled(_) => "transaction.billed",
            Self::TransactionPaymentFailed(_) => "transaction.payment_failed",
            Self::TransactionPastDue(_) => "transaction.past_due",
            Self::Unknown { kind, .. } => kind,
        }
    }

    /// Parse a webhook body into an event. The body must already be
    /// signature-verified; see [`verify_paddle_signature`].
    pub fn from_json(value: &Json) -> laravel::Result<Self> {
        let kind = value
            .get("event_type")
            .and_then(Json::as_str)
            .ok_or_else(|| laravel::abort_with(400, "a Paddle webhook needs an `event_type`"))?;
        let data = value
            .get("data")
            .cloned()
            .ok_or_else(|| laravel::abort_with(400, "a Paddle webhook needs `data`"))?;

        // Type and object must agree, as on the Stripe side: a
        // typed variant is what listeners act on. Inconsistent
        // or id-less objects downgrade to Unknown.
        let status = text(&data, "status");
        let id_ok = text(&data, "id").is_some_and(|id| !id.is_empty() && id.len() <= 255);
        let customer_ok =
            text(&data, "customer_id").is_some_and(|id| !id.is_empty() && id.len() <= 255);
        let transaction = transaction_from_paddle(&data);
        let amount_ok = transaction.grand_total >= 0;
        Ok(match kind {
            "customer.created" if id_ok => Self::CustomerCreated(customer_from_paddle(&data)),
            "customer.updated" if id_ok => Self::CustomerUpdated(customer_from_paddle(&data)),
            "subscription.created" if id_ok && customer_ok => {
                Self::SubscriptionCreated(subscription_from_paddle(&data))
            }
            "subscription.trialing" if id_ok && customer_ok && status == Some("trialing") => {
                Self::SubscriptionTrialing(subscription_from_paddle(&data))
            }
            "subscription.activated"
                if id_ok && customer_ok && matches!(status, Some("active" | "trialing")) =>
            {
                Self::SubscriptionActivated(subscription_from_paddle(&data))
            }
            "subscription.updated" if id_ok && customer_ok => {
                Self::SubscriptionUpdated(subscription_from_paddle(&data))
            }
            "subscription.paused" if id_ok && customer_ok && status == Some("paused") => {
                Self::SubscriptionPaused(subscription_from_paddle(&data))
            }
            "subscription.resumed"
                if id_ok && customer_ok && matches!(status, Some("active" | "trialing")) =>
            {
                Self::SubscriptionResumed(subscription_from_paddle(&data))
            }
            "subscription.past_due" if id_ok && customer_ok && status == Some("past_due") => {
                Self::SubscriptionPastDue(subscription_from_paddle(&data))
            }
            "subscription.canceled" if id_ok && customer_ok && status == Some("canceled") => {
                Self::SubscriptionCanceled(subscription_from_paddle(&data))
            }
            "transaction.paid"
                if id_ok && amount_ok && matches!(status, Some("paid" | "completed")) =>
            {
                Self::TransactionPaid(transaction)
            }
            "transaction.completed"
                if id_ok && amount_ok && matches!(status, Some("paid" | "completed")) =>
            {
                Self::TransactionCompleted(transaction)
            }
            "transaction.billed" if id_ok && amount_ok && status == Some("billed") => {
                Self::TransactionBilled(transaction)
            }
            // A payment failure carrying a paid/completed status
            // is contradictory; it downgrades to Unknown rather
            // than arriving as a typed fact either way.
            "transaction.payment_failed"
                if id_ok && !matches!(status, Some("paid" | "completed")) =>
            {
                Self::TransactionPaymentFailed(transaction)
            }
            "transaction.past_due" if id_ok && status == Some("past_due") => {
                Self::TransactionPastDue(transaction)
            }
            other => Self::Unknown {
                kind: other.to_owned(),
                data,
            },
        })
    }
}

/// Verify a webhook's `Paddle-Signature` header against `payload`
/// with `secret`, rejecting timestamps older than `tolerance_secs`.
///
/// Paddle signs `"{timestamp}:{payload}"` with HMAC-SHA256, sent as
/// `ts=<timestamp>;h1=<hex>`. More than one `h1` may be present
/// during secret rotation; any match verifies.
///
/// # Errors
///
/// Fails when the secret is empty (a missing secret can verify
/// nothing, so the endpoint fails closed instead of accepting
/// forged webhooks), when the header is missing or malformed, the
/// timestamp is stale, or no `h1` signature matches.
pub fn verify_paddle_signature(
    payload: &[u8],
    header: &str,
    secret: &str,
    tolerance_secs: u64,
) -> laravel::Result<()> {
    if secret.len() < 8 || secret.trim() != secret || secret.chars().any(char::is_control) {
        log::error!(
            "cashier: refusing to verify a Paddle webhook: no usable webhook secret is configured (set PADDLE_WEBHOOK_SECRET)"
        );
        return Err(laravel::Error::msg(
            "no Paddle webhook secret is configured: set PADDLE_WEBHOOK_SECRET",
        ));
    }
    let mut timestamp: Option<i64> = None;
    let mut raw_timestamp: Option<&str> = None;
    if header.len() > 1024 {
        return Err(laravel::abort_with(
            400,
            "the Paddle-Signature header is too long",
        ));
    }
    let mut signatures: Vec<&str> = Vec::new();
    for part in header.split(';') {
        let mut pair = part.trim().splitn(2, '=');
        match (pair.next(), pair.next()) {
            (Some("ts"), Some(value)) => {
                timestamp = value.parse().ok();
                raw_timestamp = Some(value);
            }
            (Some("h1"), Some(value)) => {
                if signatures.len() >= 4 || value.len() != 64 {
                    return Err(laravel::abort_with(
                        400,
                        "the Paddle-Signature header has too many signatures",
                    ));
                }
                signatures.push(value);
            }
            _ => {}
        }
    }
    let Some(timestamp) = timestamp else {
        return Err(laravel::abort_with(
            400,
            "the Paddle-Signature header has no timestamp",
        ));
    };
    if signatures.is_empty() {
        return Err(laravel::abort_with(
            400,
            "the Paddle-Signature header has no h1 signature",
        ));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    if (now - timestamp).unsigned_abs() > tolerance_secs.min(3600) {
        return Err(laravel::abort_with(
            400,
            "the webhook's timestamp is outside the tolerance window",
        ));
    }

    // Sign the raw timestamp string and the raw payload bytes,
    // exactly as Paddle sent them.
    let mut signed = Vec::with_capacity(raw_timestamp.map_or(0, str::len) + 1 + payload.len());
    signed.extend_from_slice(raw_timestamp.unwrap_or("").as_bytes());
    signed.push(b':');
    signed.extend_from_slice(payload);
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
        .map_err(|_| laravel::Error::msg("the Paddle webhook secret is not a valid HMAC key"))?;
    mac.update(&signed);
    let expected = mac.finalize().into_bytes();
    for signature in signatures {
        let Ok(bytes) = hex_decode(signature) else {
            continue;
        };
        if expected.ct_eq(&bytes).unwrap_u8() == 1 {
            return Ok(());
        }
    }
    log::warn!("cashier: Paddle webhook signature did not match (event rejected)");
    Err(laravel::abort_with(
        400,
        "the webhook's signature doesn't match",
    ))
}

/// Verify `payload` against `header` with `secret`, then parse it
/// into an event. One call for the common path: verify, then parse.
pub fn verify_and_parse_paddle(
    payload: &[u8],
    header: &str,
    secret: &str,
    tolerance_secs: u64,
) -> laravel::Result<PaddleWebhookEvent> {
    verify_paddle_signature(payload, header, secret, tolerance_secs)?;
    let value: Json = serde_json::from_slice(payload)?;
    PaddleWebhookEvent::from_json(&value)
}

/// Verify and parse a Paddle webhook straight from the framework
/// request: the request-based path for your own endpoint.
///
/// The exact raw body bytes and the `Paddle-Signature` header are
/// read from `request` for you, so the signature is checked over
/// the bytes Paddle sent, never over a re-serialized body. In a
/// handler the framework has already read the body; in
/// middleware this reads it first, under the route's body limit.
/// A multipart body has no raw bytes to verify and is refused.
///
/// For the full path (configured secret, deduplication, event
/// dispatch) use `cashier.webhooks().handle_paddle_request(request)`
/// instead; this function only verifies and parses, with the
/// secret and tolerance you pass.
///
/// # Errors
///
/// Fails with a 400 when the request has no raw body or no
/// `Paddle-Signature` header, and otherwise exactly as
/// [`verify_and_parse_paddle`] does.
pub async fn verify_and_parse_paddle_request(
    request: &mut laravel::http::Request,
    secret: &str,
    tolerance_secs: u64,
) -> laravel::Result<PaddleWebhookEvent> {
    crate::http::load_webhook_body(request).await?;
    let payload = request
        .content()
        .ok_or_else(|| laravel::abort_with(400, "the webhook has no body"))?;
    let signature = request
        .header(PADDLE_SIGNATURE_HEADER)
        .ok_or_else(|| laravel::abort_with(400, "the webhook has no Paddle-Signature header"))?;
    verify_and_parse_paddle(payload, signature, secret, tolerance_secs)
}

/// Decode lowercase or uppercase hex into bytes.
fn hex_decode(hex: &str) -> Result<Vec<u8>, ()> {
    if !hex.len().is_multiple_of(2) {
        return Err(());
    }
    let nibble = |byte: u8| match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(()),
    };
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(payload: &[u8], timestamp: i64, secret: &str) -> String {
        let mut signed = format!("{timestamp}:").into_bytes();
        signed.extend_from_slice(payload);
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(&signed);
        let hex: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("ts={timestamp};h1={hex}")
    }

    fn now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
    }

    #[test]
    fn an_empty_secret_fails_closed() {
        let payload = br#"{"event_type":"subscription.created","data":{}}"#;
        let forged = sign(payload, now(), "");
        assert!(verify_paddle_signature(payload, &forged, "", 300).is_err());
        let real = sign(payload, now(), "pdl_ntfset_test");
        assert!(verify_paddle_signature(payload, &real, "", 300).is_err());
    }

    #[test]
    fn a_signature_paddle_would_send_verifies() {
        let payload = br#"{"event_type":"subscription.created","data":{}}"#;
        let header = sign(payload, now(), "pdl_ntfset_test");
        assert!(verify_paddle_signature(payload, &header, "pdl_ntfset_test", 300).is_ok());
        // Secret rotation: a second h1 that matches verifies.
        let rotated = format!(
            "ts={};h1={};{}",
            now(),
            "00".repeat(32),
            &header[header.find("h1=").unwrap()..]
        );
        assert!(verify_paddle_signature(payload, &rotated, "pdl_ntfset_test", 300).is_ok());
    }

    #[test]
    fn a_wrong_secret_stale_timestamp_or_stripe_header_fails() {
        let payload = br#"{"event_type":"subscription.created","data":{}}"#;
        let header = sign(payload, now(), "pdl_ntfset_test");
        assert!(verify_paddle_signature(payload, &header, "pdl_ntfset_other", 300).is_err());
        let stale = sign(payload, now() - 1000, "pdl_ntfset_test");
        assert!(verify_paddle_signature(payload, &stale, "pdl_ntfset_test", 300).is_err());
        // A Stripe-shaped header is not a Paddle signature.
        assert!(verify_paddle_signature(payload, "t=1,v1=00", "pdl_ntfset_test", 300).is_err());
        assert!(verify_paddle_signature(payload, "", "pdl_ntfset_test", 300).is_err());
    }

    #[test]
    fn a_paddle_subscription_maps_into_the_unified_model() {
        let subscription = subscription_from_paddle(&json!({
            "id": "sub_01h04vsc0qhwtsbsxh3422wjs4",
            "customer_id": "ctm_01grnn4zta5a1mf02jjze7y2ys",
            "status": "active",
            "current_billing_period": {
                "starts_at": "2024-10-12T07:20:50Z",
                "ends_at": "2099-11-12T07:20:50Z",
            },
            "scheduled_change": {
                "action": "cancel",
                "effective_at": "2099-11-12T07:20:50Z",
            },
            "custom_data": { "user_id": "42" },
            "items": [{
                "price": {
                    "id": "pri_01gsz8x8sawmvhz1pv30nge1ke",
                    "unit_price": { "amount": "2000", "currency_code": "USD" },
                    "billing_cycle": { "interval": "month", "frequency": 1 },
                },
                "quantity": 2,
            }],
        }));
        assert!(subscription.active());
        assert!(subscription.on_grace_period());
        assert_eq!(subscription.current_period_start, 1_728_717_650);
        assert_eq!(
            subscription.metadata.get("user_id").map(String::as_str),
            Some("42")
        );
        assert_eq!(subscription.items.data[0].quantity, 2);
        assert_eq!(subscription.items.data[0].price.unit_amount, Some(2000));
        assert_eq!(subscription.items.data[0].price.currency, "usd");
        assert!(subscription.has_price("pri_01gsz8x8sawmvhz1pv30nge1ke"));
    }

    #[test]
    fn unknown_paddle_statuses_are_not_current() {
        let subscription = subscription_from_paddle(&json!({
            "id": "sub_1", "customer_id": "ctm_1", "status": "paused_forever",
            "items": [],
        }));
        assert_eq!(subscription.status, SubscriptionStatus::Unknown);
        assert!(!subscription.active());
    }

    #[test]
    fn a_transaction_maps_into_an_invoice_and_checkout_session() {
        let transaction = transaction_from_paddle(&json!({
            "id": "txn_01h04vsbhqc62t8hmd4z3b578c",
            "status": "completed",
            "customer_id": "ctm_1",
            "subscription_id": "sub_1",
            "invoice_number": "123-45678",
            "currency_code": "USD",
            "created_at": "2024-10-12T07:20:50Z",
            "details": { "totals": { "grand_total": "2400", "tax": "400" } },
            "checkout": { "url": "https://example.com/pay?_ptxn=txn_1" },
            "items": [{ "price": { "id": "pri_1", "billing_cycle": { "interval": "month", "frequency": 1 } }, "quantity": 1 }],
        }));
        assert!(transaction.paid());
        assert_eq!(transaction.tax, 400);
        let invoice = invoice_from_transaction(&transaction);
        assert!(invoice.paid());
        assert_eq!(invoice.total, 2400);
        assert_eq!(invoice.number.as_deref(), Some("123-45678"));
        let session = checkout_session_from_transaction(&transaction);
        assert_eq!(session.mode, "subscription");
        assert_eq!(
            session.url.as_deref(),
            Some("https://example.com/pay?_ptxn=txn_1")
        );
    }

    #[test]
    fn a_paid_status_with_a_malformed_amount_is_not_a_paid_invoice() {
        let transaction = transaction_from_paddle(&json!({
            "id": "txn_1", "status": "completed", "customer_id": "ctm_1",
            "currency_code": "USD",
            "details": { "totals": { "grand_total": "not-a-number" } },
        }));
        assert_eq!(transaction.grand_total, -1);
        assert!(!transaction.paid());
        let invoice = invoice_from_transaction(&transaction);
        assert!(!invoice.paid());
        assert_eq!(invoice.status.as_deref(), Some("open"));
        assert_eq!(invoice.amount_paid, 0);
    }

    #[test]
    fn a_malformed_period_end_does_not_grant_access_forever() {
        for ends_at in [json!("garbage"), json!(null)] {
            let subscription = subscription_from_paddle(&json!({
                "id": "sub_1", "customer_id": "ctm_1", "status": "active",
                "current_billing_period": {
                    "starts_at": "2024-10-12T07:20:50Z",
                    "ends_at": ends_at,
                },
                "items": [],
            }));
            assert_eq!(subscription.current_period_end, 1);
            assert!(!subscription.active());
        }
        // No period at all stays unknown (0), as before.
        let trialing = subscription_from_paddle(&json!({
            "id": "sub_1", "customer_id": "ctm_1", "status": "trialing",
            "items": [],
        }));
        assert_eq!(trialing.current_period_end, 0);
        assert!(trialing.active());
    }

    #[test]
    fn a_payment_failure_with_a_paid_status_downgrades_to_unknown() {
        for status in ["paid", "completed"] {
            let event = PaddleWebhookEvent::from_json(&json!({
                "event_type": "transaction.payment_failed",
                "data": { "id": "txn_1", "status": status },
            }))
            .unwrap();
            assert!(
                matches!(event, PaddleWebhookEvent::Unknown { .. }),
                "{status}: {event:?}"
            );
        }
        let event = PaddleWebhookEvent::from_json(&json!({
            "event_type": "transaction.payment_failed",
            "data": { "id": "txn_1", "status": "past_due" },
        }))
        .unwrap();
        assert!(matches!(
            event,
            PaddleWebhookEvent::TransactionPaymentFailed(_)
        ));
    }

    #[test]
    fn proration_modes_map_from_the_unified_behavior() {
        assert_eq!(
            PaddleProrationMode::from(ProrationBehavior::CreateProrations),
            PaddleProrationMode::ProratedImmediately
        );
        assert_eq!(
            PaddleProrationMode::from(ProrationBehavior::None).as_str(),
            "do_not_bill"
        );
        assert_eq!(
            PaddleEnvironment::Sandbox.base_url(),
            "https://sandbox-api.paddle.com"
        );
    }
}
