//! The billing objects Cashier works with, as serde structs, plus the
//! status helpers Cashier adds. The provider is the source of truth:
//! these are the API objects themselves, not local tables. Stripe
//! responses deserialize into them directly; Paddle responses are
//! mapped into the same shapes by the Paddle driver, so app code
//! reads one model whichever provider bills. Where Paddle's
//! merchant-of-record model has no equivalent field, the mapping is
//! documented on the field.
//!
//! Money is in the currency's minor unit (cents for USD); `Invoice::total`
//! of `2000` is $20.00. Times are Unix seconds.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};

/// A Stripe ID that may arrive as a bare string or an expanded object.
/// Our client never asks Stripe to expand, so this is a safety net.
pub fn string_or_id<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum IdOrObject {
        Id(String),
        Object { id: String },
    }

    match IdOrObject::deserialize(deserializer)? {
        IdOrObject::Id(id) => Ok(id),
        IdOrObject::Object { id } => Ok(id),
    }
}

/// A Stripe customer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Customer {
    /// `cus_...`
    pub id: String,
    /// The customer's email, when Stripe knows it.
    #[serde(default)]
    pub email: Option<String>,
    /// The customer's name, when Stripe knows it.
    #[serde(default)]
    pub name: Option<String>,
    /// When the customer was created, as Unix seconds.
    #[serde(default)]
    pub created: i64,
    /// The customer's metadata: the app's own key/value pairs, such as
    /// the local user id a webhook listener correlates on.
    #[serde(default)]
    pub metadata: HashMap<String, String>,
}

/// The status of a subscription, as Stripe reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionStatus {
    /// The initial payment is still being confirmed.
    Incomplete,
    /// The initial payment failed and the subscription never started.
    IncompleteExpired,
    /// In its trial period.
    Trialing,
    /// Paying and current.
    Active,
    /// The latest payment failed; Stripe is retrying.
    PastDue,
    /// Cancelled.
    Canceled,
    /// The latest payment failed and Stripe has given up retrying.
    Unpaid,
    /// Paused by the merchant.
    Paused,
    /// A status Stripe added after this crate was written. It parses
    /// instead of failing the whole webhook, and none of the status
    /// helpers treat it as current, so access stays off until the
    /// crate learns the new status.
    #[serde(other)]
    Unknown,
}

/// A Stripe subscription.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    /// `sub_...`
    pub id: String,
    /// The customer id.
    #[serde(deserialize_with = "string_or_id")]
    pub customer: String,
    /// The subscription's status.
    pub status: SubscriptionStatus,
    /// The current period's start, as Unix seconds.
    #[serde(default)]
    pub current_period_start: i64,
    /// The current period's end, as Unix seconds.
    #[serde(default)]
    pub current_period_end: i64,
    /// The trial's start, as Unix seconds, when trialing.
    #[serde(default)]
    pub trial_start: Option<i64>,
    /// The trial's end, as Unix seconds, when trialing.
    #[serde(default)]
    pub trial_end: Option<i64>,
    /// Whether the subscription ends at the current period's end.
    #[serde(default)]
    pub cancel_at_period_end: bool,
    /// When the subscription was cancelled, as Unix seconds, if it was.
    #[serde(default)]
    pub canceled_at: Option<i64>,
    /// When the subscription ended, as Unix seconds, if it ended.
    #[serde(default)]
    pub ended_at: Option<i64>,
    /// The subscription's metadata: the app's own key/value pairs, such
    /// as the local user id a webhook listener correlates on.
    #[serde(default)]
    pub metadata: HashMap<String, String>,
    /// The subscription's items.
    #[serde(default)]
    pub items: SubscriptionItems,
}

/// The `items` object of a subscription: a list of items.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SubscriptionItems {
    /// The items, in order.
    #[serde(default)]
    pub data: Vec<SubscriptionItem>,
}

/// One item of a subscription: a price, and how many of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubscriptionItem {
    /// `si_...`
    pub id: String,
    /// The price this item bills.
    pub price: Price,
    /// How many of the price.
    #[serde(default = "one")]
    pub quantity: i64,
}

fn one() -> i64 {
    1
}

/// A Stripe price.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Price {
    /// `price_...`
    pub id: String,
    /// The price in the currency's minor unit, when it is a fixed price.
    #[serde(default)]
    pub unit_amount: Option<i64>,
    /// The three-letter currency, such as `usd`.
    #[serde(default)]
    pub currency: String,
    /// How often the price bills, when it recurs.
    #[serde(default)]
    pub recurring: Option<PriceRecurring>,
}

/// The recurrence of a price.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceRecurring {
    /// `day`, `week`, `month`, or `year`.
    pub interval: String,
    /// How many intervals between bills.
    #[serde(default = "one")]
    pub interval_count: i64,
}

impl Subscription {
    /// Whether the subscription is current: active or trialing,
    /// not ended, and not past the end of the period it was paid
    /// for. A stale snapshot (an old webhook applied late, a
    /// cached row) must not keep granting access after its end.
    /// A missing period end (`0`, Paddle's unknown) does not by
    /// itself end the subscription.
    pub fn active(&self) -> bool {
        if !matches!(
            self.status,
            SubscriptionStatus::Active | SubscriptionStatus::Trialing
        ) {
            return false;
        }
        if self.ended_at.is_some_and(|ended| ended <= now()) {
            return false;
        }
        !(self.current_period_end > 0 && self.current_period_end <= now())
    }

    /// Whether the subscription is in its trial period.
    pub fn on_trial(&self) -> bool {
        self.status == SubscriptionStatus::Trialing
    }

    /// Whether the subscription was cancelled.
    pub fn cancelled(&self) -> bool {
        self.status == SubscriptionStatus::Canceled
    }

    /// Whether the subscription is cancelled but still paid up until the
    /// current period ends: the customer keeps access until then.
    /// The status must be current (active or trialing): a subscription
    /// whose status is already cancelled is not on a grace period, even
    /// when `ended_at` is missing.
    pub fn on_grace_period(&self) -> bool {
        self.active() && self.cancel_at_period_end && self.ended_at.is_none()
    }

    /// Whether the subscription has ended.
    pub fn ended(&self) -> bool {
        self.ended_at.is_some()
            || self.status == SubscriptionStatus::Canceled && self.current_period_end <= now()
    }

    /// Whether the subscription is paused. Stripe pauses rarely;
    /// Paddle subscriptions pause and resume as a normal operation
    /// (`subscriptions().pause(...)` on Paddle).
    pub fn paused(&self) -> bool {
        self.status == SubscriptionStatus::Paused
    }

    /// Whether the latest payment failed and the provider is retrying.
    pub fn past_due(&self) -> bool {
        self.status == SubscriptionStatus::PastDue
    }

    /// Whether the subscription never completed its first payment.
    pub fn incomplete(&self) -> bool {
        matches!(
            self.status,
            SubscriptionStatus::Incomplete | SubscriptionStatus::IncompleteExpired
        )
    }

    /// Whether the subscription bills on a schedule (active or trialing).
    pub fn recurring(&self) -> bool {
        self.active()
    }

    /// The ids of the prices this subscription bills, in item order.
    pub fn price_ids(&self) -> Vec<&str> {
        self.items
            .data
            .iter()
            .map(|item| item.price.id.as_str())
            .collect()
    }

    /// Whether the subscription bills `price_id` at all.
    pub fn has_price(&self, price_id: &str) -> bool {
        self.items.data.iter().any(|item| item.price.id == price_id)
    }
}

/// The current Unix time in seconds.
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// A Stripe invoice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Invoice {
    /// `in_...`
    pub id: String,
    /// The customer id.
    #[serde(deserialize_with = "string_or_id")]
    pub customer: String,
    /// The subscription id, when the invoice is for one.
    #[serde(default, deserialize_with = "optional_string_or_id")]
    pub subscription: Option<String>,
    /// `draft`, `open`, `paid`, `uncollectible`, or `void`.
    #[serde(default)]
    pub status: Option<String>,
    /// The invoice number, such as `F4D2-0001`.
    #[serde(default)]
    pub number: Option<String>,
    /// The amount due, in the currency's minor unit.
    #[serde(default)]
    pub amount_due: i64,
    /// The amount paid, in the currency's minor unit.
    #[serde(default)]
    pub amount_paid: i64,
    /// The invoice total, in the currency's minor unit.
    #[serde(default)]
    pub total: i64,
    /// The three-letter currency, such as `usd`.
    #[serde(default)]
    pub currency: String,
    /// When the invoice was created, as Unix seconds.
    #[serde(default)]
    pub created: i64,
    /// The billing period's start, as Unix seconds, when it has one.
    #[serde(default)]
    pub period_start: Option<i64>,
    /// The billing period's end, as Unix seconds, when it has one.
    #[serde(default)]
    pub period_end: Option<i64>,
    /// The URL of the hosted invoice page, when Stripe provides one.
    #[serde(default)]
    pub hosted_invoice_url: Option<String>,
    /// The URL of the invoice PDF, when Stripe provides one.
    #[serde(default)]
    pub invoice_pdf: Option<String>,
    /// The invoice's metadata: the app's own key/value pairs.
    #[serde(default)]
    pub metadata: HashMap<String, String>,
}

/// An optional Stripe ID that may arrive as a bare string, an expanded
/// object, or `null`.
fn optional_string_or_id<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Maybe {
        Null,
        Id(String),
        Object { id: String },
    }

    match Option::<Maybe>::deserialize(deserializer)? {
        None | Some(Maybe::Null) => Ok(None),
        Some(Maybe::Id(id)) => Ok(Some(id)),
        Some(Maybe::Object { id }) => Ok(Some(id)),
    }
}

impl Invoice {
    /// Whether the invoice is paid.
    pub fn paid(&self) -> bool {
        self.status.as_deref() == Some("paid")
    }

    /// Whether the invoice is still open (unpaid).
    pub fn open(&self) -> bool {
        self.status.as_deref() == Some("open")
    }

    /// The total in major units (dollars for USD). Display only: never
    /// feed the result into arithmetic, because `f64` cannot represent
    /// most decimal amounts exactly. Use the raw `total` (minor units)
    /// for any math. Correct for currencies with two minor digits;
    /// zero-decimal currencies need the raw `total`.
    pub fn total_major(&self) -> f64 {
        self.total as f64 / 100.0
    }
}

/// A Stripe Checkout session: a hosted page that collects payment and
/// creates the subscription.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckoutSession {
    /// `cs_...`
    pub id: String,
    /// The URL of the hosted Checkout page.
    #[serde(default)]
    pub url: Option<String>,
    /// The customer id, when the session has one.
    #[serde(default, deserialize_with = "optional_string_or_id")]
    pub customer: Option<String>,
    /// The subscription id, once Checkout creates it.
    #[serde(default, deserialize_with = "optional_string_or_id")]
    pub subscription: Option<String>,
    /// `payment` or `subscription`.
    #[serde(default)]
    pub mode: String,
    /// `open`, `complete`, or `expired`, when the provider
    /// reports it. A completed session is not a paid one: see
    /// `payment_status`.
    #[serde(default)]
    pub status: Option<String>,
    /// `paid`, `unpaid`, or `no_payment_required`, when the
    /// provider reports it. `checkout.session.completed` fires
    /// for delayed payment methods while this is still `unpaid`.
    #[serde(default)]
    pub payment_status: Option<String>,
    /// The session total in minor units, when reported. Check it
    /// against the price you meant to charge before granting
    /// anything: the session, not your catalog, is what was paid.
    #[serde(default)]
    pub amount_total: Option<i64>,
    /// The session currency, when reported.
    #[serde(default)]
    pub currency: Option<String>,
    /// The app's own reference for the session, when set.
    #[serde(default)]
    pub client_reference_id: Option<String>,
    /// The session's metadata: the app's own key/value pairs.
    #[serde(default)]
    pub metadata: HashMap<String, String>,
}

impl CheckoutSession {
    /// Whether the session's payment is settled. Every field
    /// must agree: a payment-collecting mode (`payment` or
    /// `subscription`; a missing mode is tolerated for older
    /// payloads, `setup` and unknown modes are not), a completed
    /// session (or no status reported), `payment_status` exactly
    /// `paid`, and a non-negative `amount_total` when reported.
    /// `no_payment_required` is NOT paid: a free/trial session
    /// collected nothing, and treating it as paid grants paid
    /// goods for a session that never charged.
    pub fn paid(&self) -> bool {
        matches!(self.mode.as_str(), "" | "payment" | "subscription")
            && matches!(self.status.as_deref(), None | Some("complete"))
            && self.payment_status.as_deref() == Some("paid")
            && self.amount_total.is_none_or(|amount| amount >= 0)
    }
}

/// A Stripe billing-portal session: a hosted page where the customer
/// manages their subscription and payment method.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PortalSession {
    /// `bps_...`
    pub id: String,
    /// The URL of the hosted portal page.
    pub url: String,
    /// The customer id.
    #[serde(deserialize_with = "string_or_id")]
    pub customer: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn subscription(status: SubscriptionStatus) -> Subscription {
        serde_json::from_value(json!({
            "id": "sub_123",
            "customer": "cus_123",
            "status": serde_json::to_value(status).unwrap(),
            "current_period_start": 1_700_000_000,
            "current_period_end": 4_102_444_800i64,
            "cancel_at_period_end": false,
            "items": { "data": [] },
        }))
        .unwrap()
    }

    #[test]
    fn status_helpers() {
        let active = subscription(SubscriptionStatus::Active);
        assert!(active.active());
        assert!(active.recurring());
        assert!(!active.on_trial());
        assert!(!active.cancelled());

        assert!(subscription(SubscriptionStatus::Trialing).on_trial());
        assert!(subscription(SubscriptionStatus::Canceled).cancelled());
        assert!(subscription(SubscriptionStatus::PastDue).past_due());
        assert!(subscription(SubscriptionStatus::Incomplete).incomplete());

        let mut grace = subscription(SubscriptionStatus::Active);
        grace.cancel_at_period_end = true;
        assert!(grace.on_grace_period());
    }

    #[test]
    fn expanded_ids_deserialize_to_strings() {
        let customer: Customer = serde_json::from_value(json!({
            "id": "cus_1", "email": "taylor@example.com", "created": 1_700_000_000
        }))
        .unwrap();
        assert_eq!(customer.email.as_deref(), Some("taylor@example.com"));

        let subscription: Subscription = serde_json::from_value(json!({
            "id": "sub_1",
            "customer": { "id": "cus_9", "object": "customer" },
            "status": "active",
            "current_period_start": 1,
            "current_period_end": 2,
            "items": { "data": [] },
        }))
        .unwrap();
        assert_eq!(subscription.customer, "cus_9");
    }

    #[test]
    fn invoice_status_helpers() {
        let invoice: Invoice = serde_json::from_value(json!({
            "id": "in_1", "customer": "cus_1", "status": "paid",
            "amount_due": 2000, "amount_paid": 2000, "total": 2000,
            "currency": "usd", "created": 1,
        }))
        .unwrap();
        assert!(invoice.paid());
        assert!(!invoice.open());
        assert_eq!(invoice.total_major(), 20.0);
    }

    #[test]
    fn checkout_session_paid_needs_every_field_to_agree() {
        let session = |value: serde_json::Value| -> CheckoutSession {
            serde_json::from_value(value).unwrap()
        };
        let paid = json!({
            "id": "cs_1", "mode": "payment", "status": "complete",
            "payment_status": "paid", "amount_total": 2000,
        });
        assert!(session(paid.clone()).paid());
        // Subscription checkout collects payment too.
        let mut sub = paid.clone();
        sub["mode"] = json!("subscription");
        assert!(session(sub).paid());
        for (field, value) in [
            ("payment_status", json!("no_payment_required")),
            ("payment_status", json!("unpaid")),
            ("status", json!("open")),
            ("status", json!("expired")),
            ("mode", json!("setup")),
            ("mode", json!("something_new")),
            ("amount_total", json!(-1)),
        ] {
            let mut forged = paid.clone();
            forged[field] = value;
            assert!(!session(forged).paid(), "{field} must not read as paid");
        }
    }

    #[test]
    fn an_unknown_status_parses_instead_of_failing() {
        let subscription: Subscription = serde_json::from_value(json!({
            "id": "sub_1", "customer": "cus_1", "status": "paused_forever",
            "current_period_start": 1, "current_period_end": 2,
            "items": { "data": [] },
        }))
        .unwrap();
        assert_eq!(subscription.status, SubscriptionStatus::Unknown);
        // Unknown is not current: access stays off.
        assert!(!subscription.active());
        assert!(!subscription.on_trial());
        assert!(!subscription.cancelled());
        assert!(!subscription.on_grace_period());
    }

    #[test]
    fn grace_period_needs_a_current_status() {
        // Active and cancelled at period end: on grace period.
        let mut grace = subscription(SubscriptionStatus::Active);
        grace.cancel_at_period_end = true;
        assert!(grace.on_grace_period());

        // Already cancelled, even with no `ended_at`: not on grace period.
        let mut cancelled = subscription(SubscriptionStatus::Canceled);
        cancelled.cancel_at_period_end = true;
        cancelled.ended_at = None;
        assert!(cancelled.cancelled());
        assert!(!cancelled.on_grace_period());
    }

    #[test]
    fn ended_with_a_canceled_subscription_past_its_period_end() {
        let mut ended = subscription(SubscriptionStatus::Canceled);
        ended.current_period_end = 1;
        assert!(ended.ended());

        let mut not_yet = subscription(SubscriptionStatus::Canceled);
        not_yet.current_period_end = i64::MAX;
        assert!(!not_yet.ended());
    }

    #[test]
    fn metadata_parses_on_the_models() {
        let subscription: Subscription = serde_json::from_value(json!({
            "id": "sub_1", "customer": "cus_1", "status": "active",
            "current_period_start": 1, "current_period_end": 2,
            "metadata": { "user_id": "42" },
            "items": { "data": [] },
        }))
        .unwrap();
        assert_eq!(
            subscription.metadata.get("user_id").map(String::as_str),
            Some("42")
        );

        // Missing metadata parses to an empty map.
        let customer: Customer = serde_json::from_value(json!({
            "id": "cus_1", "created": 1
        }))
        .unwrap();
        assert!(customer.metadata.is_empty());
    }
}

/// How a price or quantity change is prorated.
///
/// On Stripe this is `proration_behavior`. On Paddle it maps to
/// `proration_billing_mode`: `CreateProrations` bills the prorated
/// difference immediately, `None` bills nothing for the change
/// (`do_not_bill`), and `AlwaysInvoice` bills the full new amount
/// immediately. Paddle's remaining modes are available through the
/// typed escape hatch, `PaddleProrationMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProrationBehavior {
    /// Prorate the change, the usual case.
    #[default]
    CreateProrations,
    /// Do not prorate: the change takes effect at the next invoice.
    None,
    /// Prorate and invoice the difference immediately.
    AlwaysInvoice,
}

impl ProrationBehavior {
    /// The value Stripe expects in the form.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::CreateProrations => "create_prorations",
            Self::None => "none",
            Self::AlwaysInvoice => "always_invoice",
        }
    }
}

/// What a Checkout session collects: a subscription, or a one-time
/// payment. On Paddle both are a transaction; whether it becomes a
/// subscription depends on whether the price recurs, so the mode is
/// a statement of intent the driver checks the price against only
/// loosely (Paddle decides).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckoutMode {
    /// The session creates a subscription.
    #[default]
    Subscription,
    /// The session takes a one-time payment.
    Payment,
}

impl CheckoutMode {
    /// The value Stripe expects in the form.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Subscription => "subscription",
            Self::Payment => "payment",
        }
    }
}

/// Options for a Checkout session beyond the basics. The default is a
/// subscription session without promotion codes.
///
/// `allow_promotion_codes` is Stripe-only: Paddle discounts are
/// applied by discount id at checkout, not by a customer-entered
/// code toggle, so the Paddle driver rejects the option instead of
/// silently ignoring it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CheckoutOptions {
    /// What the session collects.
    pub mode: CheckoutMode,
    /// Whether the customer may enter a promotion code at Checkout.
    /// Stripe only; see the type docs.
    pub allow_promotion_codes: bool,
}
