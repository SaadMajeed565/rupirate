//! The Stripe API client: form-encoded calls to `https://api.stripe.com/v1`
//! through the framework's HTTP client, so `client::fake()` intercepts them
//! in tests.
//!
//! Stripe's API is form-encoded, not JSON: nested parameters use bracket
//! keys such as `items[0][price]`. Every call sends the secret key as a
//! Bearer token and asks for Stripe API version `2025-08-27.basil`.
//!
//! Every mutating call (POST, DELETE) sends an `Idempotency-Key` header,
//! so a lost response can be retried safely: Stripe returns the first
//! call's result instead of running the operation twice. Each call gets a
//! fresh key by default; for a safe app-level retry, build a client with
//! [`StripeClient::with_idempotency_key`] once per logical operation and
//! retry through it, so every attempt carries the same key. A fresh key
//! per attempt does not deduplicate app-level retries.

use std::fmt;

use laravel::http::client::{self};
use rand::RngCore;
use serde::de::DeserializeOwned;
use serde_json::Value as Json;

use crate::models::{CheckoutSession, Customer, Invoice, PortalSession, Subscription};
use crate::support::{
    percent_encode, provider_client, send_capped, validate_id, validate_limit,
    validate_positive_quantity, validate_quantity, validate_url,
};

pub use crate::models::{CheckoutMode, CheckoutOptions, ProrationBehavior};

/// The Stripe API version this client sends. Pinning it keeps Stripe from
/// changing the response shape under the package.
pub const API_VERSION: &str = "2025-08-27.basil";

/// A client for the Stripe API, authenticated with one secret key.
///
/// `Debug` is implemented by hand so the secret key is never printed:
/// a derived `Debug` would show the key.
#[derive(Clone)]
pub struct StripeClient {
    secret_key: String,
    /// A fixed idempotency key, when the app built this client for one
    /// logical operation with [`StripeClient::with_idempotency_key`].
    /// `None` means every mutating call generates a fresh key.
    idempotency_key: Option<String>,
}

impl fmt::Debug for StripeClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StripeClient")
            .field("secret_key", &"[redacted]")
            .field("idempotency_key", &self.idempotency_key)
            .finish()
    }
}

impl StripeClient {
    /// A Stripe client authenticating with `secret_key`.
    pub fn new(secret_key: impl Into<String>) -> Self {
        Self {
            secret_key: secret_key.into(),
            idempotency_key: None,
        }
    }

    /// A client that sends `key` as the `Idempotency-Key` header on every
    /// mutating call, instead of generating a fresh key per call. Build
    /// one per logical operation and retry through it: Stripe then
    /// returns the first attempt's result instead of running the
    /// operation twice, so a lost response cannot double-charge.
    ///
    /// ```no_run
    /// # use rupirate_cashier::StripeClient;
    /// let client = StripeClient::new("sk_test_123")
    ///     .with_idempotency_key("order_42_subscribe");
    /// // Retrying this call reuses the key, so Stripe will not create
    /// // a second subscription.
    /// # let _ = client;
    /// ```
    pub fn with_idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.idempotency_key = Some(key.into());
        self
    }

    /// Whether the client has a key at all. Calls without one fail at
    /// Stripe with a 401; check this first to fail with a clear message.
    pub fn has_key(&self) -> bool {
        !self.secret_key.is_empty()
    }

    fn request(&self, request: client::PendingRequest) -> client::PendingRequest {
        request
            .token(&self.secret_key)
            .header("Stripe-Version", API_VERSION)
    }

    /// The idempotency key for one mutating call: the fixed key when
    /// this client was built with one, else a fresh random key.
    fn idempotency_key(&self) -> String {
        match &self.idempotency_key {
            Some(key) => key.clone(),
            None => new_idempotency_key(),
        }
    }

    /// A mutating request (POST or DELETE): the secret key, the pinned
    /// API version, and an `Idempotency-Key` header.
    fn mutating(&self, request: client::PendingRequest) -> client::PendingRequest {
        self.request(request)
            .header("Idempotency-Key", self.idempotency_key())
    }

    fn url(&self, path: &str) -> String {
        format!("https://api.stripe.com/v1{path}")
    }

    fn require_key(&self) -> laravel::Result<()> {
        if self.secret_key.is_empty() {
            return Err(laravel::Error::msg(
                "no Stripe secret key is configured: set STRIPE_SECRET",
            ));
        }
        Ok(())
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> laravel::Result<T> {
        self.require_key()?;
        let request = provider_client().get(self.url(path));
        let (status, body) = send_capped(self.request(request)).await?;
        parse_stripe(status, &body)
    }

    async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        form: Vec<(String, String)>,
    ) -> laravel::Result<T> {
        self.require_key()?;
        let request = provider_client().post(self.url(path)).form(form);
        let (status, body) = send_capped(self.mutating(request)).await?;
        parse_stripe(status, &body)
    }

    async fn delete<T: DeserializeOwned>(&self, path: &str) -> laravel::Result<T> {
        self.require_key()?;
        let request = provider_client().delete(self.url(path));
        let (status, body) = send_capped(self.mutating(request)).await?;
        parse_stripe(status, &body)
    }

    // -- Customers ---------------------------------------------------------

    /// Create a customer with an email and a name.
    pub async fn create_customer(
        &self,
        email: &str,
        name: Option<&str>,
    ) -> laravel::Result<Customer> {
        let mut form = vec![("email".to_string(), email.to_string())];
        if let Some(name) = name {
            form.push(("name".to_string(), name.to_string()));
        }
        self.post("/customers", form).await
    }

    /// Retrieve a customer by id.
    pub async fn get_customer(&self, customer_id: &str) -> laravel::Result<Customer> {
        validate_id(customer_id, "customer_id")?;
        self.get(&format!("/customers/{}", percent_encode(customer_id)))
            .await
    }

    /// Update a customer's email and/or name.
    pub async fn update_customer(
        &self,
        customer_id: &str,
        email: Option<&str>,
        name: Option<&str>,
    ) -> laravel::Result<Customer> {
        validate_id(customer_id, "customer_id")?;
        let mut form = Vec::new();
        if let Some(email) = email {
            form.push(("email".to_string(), email.to_string()));
        }
        if let Some(name) = name {
            form.push(("name".to_string(), name.to_string()));
        }
        self.post(&format!("/customers/{}", percent_encode(customer_id)), form)
            .await
    }

    // -- Subscriptions -----------------------------------------------------

    /// Create a subscription for `customer_id` on `price_id`, `quantity`
    /// seats, with an optional trial in days.
    pub async fn create_subscription(
        &self,
        customer_id: &str,
        price_id: &str,
        quantity: i64,
        trial_days: Option<u32>,
    ) -> laravel::Result<Subscription> {
        validate_id(customer_id, "customer_id")?;
        validate_id(price_id, "price_id")?;
        validate_positive_quantity(quantity)?;
        if trial_days.is_some_and(|days| days == 0 || days > 730) {
            return Err(laravel::Error::msg("trial_days must be between 1 and 730"));
        }
        let mut form = vec![
            ("customer".to_string(), customer_id.to_string()),
            ("items[0][price]".to_string(), price_id.to_string()),
            ("items[0][quantity]".to_string(), quantity.to_string()),
        ];
        if let Some(days) = trial_days {
            form.push(("trial_period_days".to_string(), days.to_string()));
        }
        self.post("/subscriptions", form).await
    }

    /// Retrieve a subscription by id.
    pub async fn get_subscription(&self, subscription_id: &str) -> laravel::Result<Subscription> {
        validate_id(subscription_id, "subscription_id")?;
        self.get(&format!(
            "/subscriptions/{}",
            percent_encode(subscription_id)
        ))
        .await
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
            "/subscriptions?customer={}&limit={limit}",
            percent_encode(customer_id)
        );
        let page: SubscriptionPage = self.get(&path).await?;
        Ok(page.data)
    }

    /// Cancel a subscription. With `at_period_end`, it stays active until
    /// the current period ends; otherwise it ends immediately.
    pub async fn cancel_subscription(
        &self,
        subscription_id: &str,
        at_period_end: bool,
    ) -> laravel::Result<Subscription> {
        validate_id(subscription_id, "subscription_id")?;
        if at_period_end {
            self.post(
                &format!("/subscriptions/{}", percent_encode(subscription_id)),
                vec![("cancel_at_period_end".to_string(), "true".to_string())],
            )
            .await
        } else {
            self.delete(&format!(
                "/subscriptions/{}",
                percent_encode(subscription_id)
            ))
            .await
        }
    }

    /// Resume a subscription cancelled at period end: clear
    /// `cancel_at_period_end` so it bills again.
    pub async fn resume_subscription(
        &self,
        subscription_id: &str,
    ) -> laravel::Result<Subscription> {
        validate_id(subscription_id, "subscription_id")?;
        self.post(
            &format!("/subscriptions/{}", percent_encode(subscription_id)),
            vec![("cancel_at_period_end".to_string(), "false".to_string())],
        )
        .await
    }

    /// Swap a subscription's price: replace its first item's price with
    /// `price_id`, keeping the quantity, and prorate the change.
    pub async fn swap_subscription_price(
        &self,
        subscription: &Subscription,
        price_id: &str,
    ) -> laravel::Result<Subscription> {
        let Some(item) = subscription.items.data.first() else {
            return Err(laravel::Error::msg(format!(
                "subscription `{}` has no items, so there is no price to swap",
                subscription.id
            )));
        };
        self.swap_subscription_price_for_item(
            subscription,
            &item.id,
            price_id,
            ProrationBehavior::CreateProrations,
        )
        .await
    }

    /// Swap one item of a subscription to another price, with the
    /// caller's proration choice. `item_id` must be one of the
    /// subscription's items.
    pub async fn swap_subscription_price_for_item(
        &self,
        subscription: &Subscription,
        item_id: &str,
        price_id: &str,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription> {
        validate_id(&subscription.id, "subscription_id")?;
        validate_id(price_id, "price_id")?;
        if !subscription
            .items
            .data
            .iter()
            .any(|item| item.id == item_id)
        {
            return Err(laravel::Error::msg(format!(
                "subscription `{}` has no item `{item_id}`",
                subscription.id
            )));
        }
        self.post(
            &format!("/subscriptions/{}", percent_encode(&subscription.id)),
            vec![
                ("items[0][id]".to_string(), item_id.to_string()),
                ("items[0][price]".to_string(), price_id.to_string()),
                (
                    "proration_behavior".to_string(),
                    proration.as_str().to_string(),
                ),
            ],
        )
        .await
    }

    /// Change a subscription's quantity, keeping its price.
    pub async fn set_subscription_quantity(
        &self,
        subscription: &Subscription,
        quantity: i64,
    ) -> laravel::Result<Subscription> {
        let Some(item) = subscription.items.data.first() else {
            return Err(laravel::Error::msg(format!(
                "subscription `{}` has no items, so there is no quantity to set",
                subscription.id
            )));
        };
        self.set_subscription_quantity_for_item(
            subscription,
            &item.id,
            quantity,
            ProrationBehavior::CreateProrations,
        )
        .await
    }

    /// Change one item's quantity, with the caller's proration choice.
    /// `item_id` must be one of the subscription's items. A quantity
    /// of `0` removes the item, per Stripe's semantics.
    pub async fn set_subscription_quantity_for_item(
        &self,
        subscription: &Subscription,
        item_id: &str,
        quantity: i64,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription> {
        validate_id(&subscription.id, "subscription_id")?;
        validate_quantity(quantity)?;
        if !subscription
            .items
            .data
            .iter()
            .any(|item| item.id == item_id)
        {
            return Err(laravel::Error::msg(format!(
                "subscription `{}` has no item `{item_id}`",
                subscription.id
            )));
        }
        self.post(
            &format!("/subscriptions/{}", percent_encode(&subscription.id)),
            vec![
                ("items[0][id]".to_string(), item_id.to_string()),
                ("items[0][quantity]".to_string(), quantity.to_string()),
                (
                    "proration_behavior".to_string(),
                    proration.as_str().to_string(),
                ),
            ],
        )
        .await
    }

    // -- Checkout and the billing portal -----------------------------------

    /// Create a Checkout session for a subscription to `price_id`.
    pub async fn create_checkout_session(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
    ) -> laravel::Result<CheckoutSession> {
        self.create_checkout_session_with_options(
            customer_id,
            price_id,
            quantity,
            success_url,
            cancel_url,
            CheckoutOptions::default(),
        )
        .await
    }

    /// Create a Checkout session for a one-time payment of `price_id`.
    pub async fn create_payment_checkout_session(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
    ) -> laravel::Result<CheckoutSession> {
        self.create_checkout_session_with_options(
            customer_id,
            price_id,
            quantity,
            success_url,
            cancel_url,
            CheckoutOptions {
                mode: CheckoutMode::Payment,
                ..Default::default()
            },
        )
        .await
    }

    /// Create a Checkout session with the caller's mode and promotion-code
    /// choice. `success_url` and `cancel_url` must be absolute `http(s)`
    /// URLs; Stripe rejects anything else, so the crate fails first with
    /// a clear message.
    pub async fn create_checkout_session_with_options(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
        options: CheckoutOptions,
    ) -> laravel::Result<CheckoutSession> {
        if let Some(customer_id) = customer_id {
            validate_id(customer_id, "customer_id")?;
        }
        validate_id(price_id, "price_id")?;
        validate_positive_quantity(quantity)?;
        validate_url(success_url, "success_url")?;
        validate_url(cancel_url, "cancel_url")?;
        let mut form = vec![
            ("mode".to_string(), options.mode.as_str().to_string()),
            ("line_items[0][price]".to_string(), price_id.to_string()),
            ("line_items[0][quantity]".to_string(), quantity.to_string()),
            ("success_url".to_string(), success_url.to_string()),
            ("cancel_url".to_string(), cancel_url.to_string()),
        ];
        if options.allow_promotion_codes {
            form.push(("allow_promotion_codes".to_string(), "true".to_string()));
        }
        if let Some(customer_id) = customer_id {
            form.push(("customer".to_string(), customer_id.to_string()));
        }
        self.post("/checkout/sessions", form).await
    }

    /// Create a billing-portal session for `customer_id`, returning the
    /// customer to `return_url` when they leave the portal.
    pub async fn create_portal_session(
        &self,
        customer_id: &str,
        return_url: &str,
    ) -> laravel::Result<PortalSession> {
        validate_id(customer_id, "customer_id")?;
        validate_url(return_url, "return_url")?;
        self.post(
            "/billing_portal/sessions",
            vec![
                ("customer".to_string(), customer_id.to_string()),
                ("return_url".to_string(), return_url.to_string()),
            ],
        )
        .await
    }

    // -- Invoices ----------------------------------------------------------

    /// List a customer's invoices, newest first.
    pub async fn list_invoices(
        &self,
        customer_id: &str,
        limit: u64,
    ) -> laravel::Result<Vec<Invoice>> {
        validate_id(customer_id, "customer_id")?;
        validate_limit(limit)?;
        let path = format!(
            "/invoices?customer={}&limit={limit}",
            percent_encode(customer_id)
        );
        let page: InvoicePage = self.get(&path).await?;
        Ok(page.data)
    }

    /// Retrieve one invoice by id.
    pub async fn get_invoice(&self, invoice_id: &str) -> laravel::Result<Invoice> {
        validate_id(invoice_id, "invoice_id")?;
        self.get(&format!("/invoices/{}", percent_encode(invoice_id)))
            .await
    }
}

/// A list response from Stripe: the objects under `data`.
#[derive(serde::Deserialize)]
struct SubscriptionPage {
    #[serde(default)]
    data: Vec<Subscription>,
}

/// A list response from Stripe: the objects under `data`.
#[derive(serde::Deserialize)]
struct InvoicePage {
    #[serde(default)]
    data: Vec<Invoice>,
}

/// A fresh idempotency key: 16 random bytes as 32 hex characters.
fn new_idempotency_key() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Turn a Stripe error response into a readable error. Stripe answers a
/// failed call with `{"error": {"type": "...", "message": "..."}}`; surface
/// the message, with the type, instead of a bare status code.
fn parse_stripe<T: DeserializeOwned>(status: u16, body: &[u8]) -> laravel::Result<T> {
    if !(200..300).contains(&status) {
        return Err(stripe_error(status, body));
    }
    serde_json::from_slice(body).map_err(laravel::Error::from)
}

fn stripe_error(status: u16, body: &[u8]) -> laravel::Error {
    if let Ok(value) = serde_json::from_slice::<Json>(body) {
        let message = value
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Json::as_str);
        if let Some(message) = message {
            let kind = value
                .get("error")
                .and_then(|error| error.get("type"))
                .and_then(Json::as_str)
                .unwrap_or("api_error");
            return laravel::Error::msg(format!("Stripe ({kind}): {message}"));
        }
    }
    laravel::Error::msg(format!("Stripe request failed with status {status}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idempotency_keys_are_random_and_hex() {
        let first = new_idempotency_key();
        let second = new_idempotency_key();
        assert_eq!(first.len(), 32);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }

    #[test]
    fn proration_and_mode_values() {
        assert_eq!(
            ProrationBehavior::CreateProrations.as_str(),
            "create_prorations"
        );
        assert_eq!(ProrationBehavior::None.as_str(), "none");
        assert_eq!(ProrationBehavior::AlwaysInvoice.as_str(), "always_invoice");
        assert_eq!(
            ProrationBehavior::default(),
            ProrationBehavior::CreateProrations
        );
        assert_eq!(CheckoutMode::Subscription.as_str(), "subscription");
        assert_eq!(CheckoutMode::Payment.as_str(), "payment");
    }
}
