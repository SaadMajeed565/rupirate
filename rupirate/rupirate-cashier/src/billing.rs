//! The internal provider trait and its two drivers.
//!
//! The concept classes in [`crate::cashier`] call this trait; they
//! never name Stripe or Paddle. Each driver translates the unified
//! call into its provider's API and maps the response back into
//! the unified models. Where a provider genuinely cannot do what
//! the unified call asks (Paddle has no create-subscription call,
//! no promotion-code toggle, no trial length at checkout), the
//! driver fails with a clear error naming the alternative instead
//! of silently doing something else.

use crate::config::BillingProvider;
use crate::models::{
    CheckoutOptions, CheckoutSession, Customer, Invoice, PortalSession, ProrationBehavior,
    Subscription,
};
#[cfg(feature = "paddle")]
use crate::paddle::{PaddleClient, PaddleEffectiveFrom, PaddleSubscriptionItem};
#[cfg(feature = "stripe")]
use crate::stripe::StripeClient;

/// One billing provider behind the unified concept API.
///
/// Internal: app code uses the concept classes and, for
/// provider-specific operations, the typed clients
/// ([`StripeClient`] / [`PaddleClient`]) as escape hatches.
pub(crate) trait BillingDriver {
    fn provider(&self) -> BillingProvider;
    fn configured(&self) -> bool;

    async fn create_customer(&self, email: &str, name: Option<&str>) -> laravel::Result<Customer>;
    async fn get_customer(&self, customer_id: &str) -> laravel::Result<Customer>;
    async fn update_customer(
        &self,
        customer_id: &str,
        email: Option<&str>,
        name: Option<&str>,
    ) -> laravel::Result<Customer>;

    async fn create_subscription(
        &self,
        customer_id: &str,
        price_id: &str,
        quantity: i64,
        trial_days: Option<u32>,
    ) -> laravel::Result<Subscription>;
    async fn get_subscription(&self, subscription_id: &str) -> laravel::Result<Subscription>;
    async fn list_subscriptions(
        &self,
        customer_id: &str,
        limit: u64,
    ) -> laravel::Result<Vec<Subscription>>;
    async fn cancel_subscription(
        &self,
        subscription_id: &str,
        at_period_end: bool,
    ) -> laravel::Result<Subscription>;
    async fn resume_subscription(
        &self,
        subscription_id: &str,
        subscription: Option<&Subscription>,
    ) -> laravel::Result<Subscription>;
    async fn swap_price(
        &self,
        subscription: &Subscription,
        item_id: Option<&str>,
        price_id: &str,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription>;
    async fn set_quantity(
        &self,
        subscription: &Subscription,
        item_id: Option<&str>,
        quantity: i64,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription>;
    async fn pause_subscription(
        &self,
        subscription_id: &str,
        at_period_end: bool,
    ) -> laravel::Result<Subscription>;

    async fn create_checkout(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
        options: CheckoutOptions,
    ) -> laravel::Result<CheckoutSession>;
    async fn create_portal(
        &self,
        customer_id: &str,
        return_url: &str,
    ) -> laravel::Result<PortalSession>;

    async fn list_invoices(&self, customer_id: &str, limit: u64) -> laravel::Result<Vec<Invoice>>;
    async fn get_invoice(&self, invoice_id: &str) -> laravel::Result<Invoice>;
}

/// The Stripe driver: a thin translation over [`StripeClient`],
/// with no behavior change from the pre-provider crate.
#[cfg(feature = "stripe")]
#[derive(Clone)]
pub(crate) struct StripeDriver {
    pub(crate) client: StripeClient,
}

#[cfg(feature = "stripe")]
impl BillingDriver for StripeDriver {
    fn provider(&self) -> BillingProvider {
        BillingProvider::Stripe
    }

    fn configured(&self) -> bool {
        self.client.has_key()
    }

    async fn create_customer(&self, email: &str, name: Option<&str>) -> laravel::Result<Customer> {
        self.client.create_customer(email, name).await
    }

    async fn get_customer(&self, customer_id: &str) -> laravel::Result<Customer> {
        self.client.get_customer(customer_id).await
    }

    async fn update_customer(
        &self,
        customer_id: &str,
        email: Option<&str>,
        name: Option<&str>,
    ) -> laravel::Result<Customer> {
        self.client.update_customer(customer_id, email, name).await
    }

    async fn create_subscription(
        &self,
        customer_id: &str,
        price_id: &str,
        quantity: i64,
        trial_days: Option<u32>,
    ) -> laravel::Result<Subscription> {
        self.client
            .create_subscription(customer_id, price_id, quantity, trial_days)
            .await
    }

    async fn get_subscription(&self, subscription_id: &str) -> laravel::Result<Subscription> {
        self.client.get_subscription(subscription_id).await
    }

    async fn list_subscriptions(
        &self,
        customer_id: &str,
        limit: u64,
    ) -> laravel::Result<Vec<Subscription>> {
        self.client.list_subscriptions(customer_id, limit).await
    }

    async fn cancel_subscription(
        &self,
        subscription_id: &str,
        at_period_end: bool,
    ) -> laravel::Result<Subscription> {
        self.client
            .cancel_subscription(subscription_id, at_period_end)
            .await
    }

    async fn resume_subscription(
        &self,
        subscription_id: &str,
        _subscription: Option<&Subscription>,
    ) -> laravel::Result<Subscription> {
        self.client.resume_subscription(subscription_id).await
    }

    async fn swap_price(
        &self,
        subscription: &Subscription,
        item_id: Option<&str>,
        price_id: &str,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription> {
        match item_id {
            Some(item_id) => {
                self.client
                    .swap_subscription_price_for_item(subscription, item_id, price_id, proration)
                    .await
            }
            None => {
                let Some(item) = subscription.items.data.first() else {
                    return Err(laravel::Error::msg(format!(
                        "subscription `{}` has no items, so there is no price to swap",
                        subscription.id
                    )));
                };
                self.client
                    .swap_subscription_price_for_item(subscription, &item.id, price_id, proration)
                    .await
            }
        }
    }

    async fn set_quantity(
        &self,
        subscription: &Subscription,
        item_id: Option<&str>,
        quantity: i64,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription> {
        match item_id {
            Some(item_id) => {
                self.client
                    .set_subscription_quantity_for_item(subscription, item_id, quantity, proration)
                    .await
            }
            None => {
                let Some(item) = subscription.items.data.first() else {
                    return Err(laravel::Error::msg(format!(
                        "subscription `{}` has no items, so there is no quantity to set",
                        subscription.id
                    )));
                };
                self.client
                    .set_subscription_quantity_for_item(subscription, &item.id, quantity, proration)
                    .await
            }
        }
    }

    async fn pause_subscription(
        &self,
        _subscription_id: &str,
        _at_period_end: bool,
    ) -> laravel::Result<Subscription> {
        Err(laravel::Error::msg(
            "pausing is a Paddle operation in this crate; on Stripe, cancel at period end and resume, or use the Stripe client escape hatch",
        ))
    }

    async fn create_checkout(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        cancel_url: &str,
        options: CheckoutOptions,
    ) -> laravel::Result<CheckoutSession> {
        self.client
            .create_checkout_session_with_options(
                customer_id,
                price_id,
                quantity,
                success_url,
                cancel_url,
                options,
            )
            .await
    }

    async fn create_portal(
        &self,
        customer_id: &str,
        return_url: &str,
    ) -> laravel::Result<PortalSession> {
        self.client
            .create_portal_session(customer_id, return_url)
            .await
    }

    async fn list_invoices(&self, customer_id: &str, limit: u64) -> laravel::Result<Vec<Invoice>> {
        self.client.list_invoices(customer_id, limit).await
    }

    async fn get_invoice(&self, invoice_id: &str) -> laravel::Result<Invoice> {
        self.client.get_invoice(invoice_id).await
    }
}

/// The Paddle driver: a translation over [`PaddleClient`], with
/// the merchant-of-record differences surfaced as clear errors
/// where the unified call has no Paddle equivalent.
#[cfg(feature = "paddle")]
#[derive(Clone)]
pub(crate) struct PaddleDriver {
    pub(crate) client: PaddleClient,
}

#[cfg(feature = "paddle")]
impl PaddleDriver {
    /// The subscription's items as a Paddle update list, with one
    /// item's price or quantity replaced. Paddle updates take the
    /// full list to keep, so every other item rides along
    /// unchanged; naming an item the subscription does not have is
    /// an error before any HTTP call.
    fn updated_items(
        subscription: &Subscription,
        item_id: Option<&str>,
        replace: impl Fn(&crate::models::SubscriptionItem) -> PaddleSubscriptionItem,
    ) -> laravel::Result<Vec<PaddleSubscriptionItem>> {
        if subscription.items.data.is_empty() {
            return Err(laravel::Error::msg(format!(
                "subscription `{}` has no items to update",
                subscription.id
            )));
        }
        // Pick exactly one target item: an exact item-id match
        // first, then a price-id match (Paddle items carry their
        // price id as their id). Replacing every item that merely
        // shares a price would change items the caller never named.
        let target = match item_id {
            Some(item_id) => subscription
                .items
                .data
                .iter()
                .position(|item| item.id == item_id)
                .or_else(|| {
                    subscription
                        .items
                        .data
                        .iter()
                        .position(|item| item.price.id == item_id)
                })
                .ok_or_else(|| {
                    laravel::Error::msg(format!(
                        "subscription `{}` has no item `{item_id}`",
                        subscription.id
                    ))
                })?,
            None => 0,
        };
        Ok(subscription
            .items
            .data
            .iter()
            .enumerate()
            .map(|(index, item)| {
                if index == target {
                    replace(item)
                } else {
                    PaddleSubscriptionItem {
                        price_id: item.price.id.clone(),
                        quantity: item.quantity,
                    }
                }
            })
            .collect())
    }
}

#[cfg(feature = "paddle")]
impl BillingDriver for PaddleDriver {
    fn provider(&self) -> BillingProvider {
        BillingProvider::Paddle
    }

    fn configured(&self) -> bool {
        self.client.has_key()
    }

    async fn create_customer(&self, email: &str, name: Option<&str>) -> laravel::Result<Customer> {
        self.client.create_customer(email, name).await
    }

    async fn get_customer(&self, customer_id: &str) -> laravel::Result<Customer> {
        self.client.get_customer(customer_id).await
    }

    async fn update_customer(
        &self,
        customer_id: &str,
        email: Option<&str>,
        name: Option<&str>,
    ) -> laravel::Result<Customer> {
        self.client.update_customer(customer_id, email, name).await
    }

    async fn create_subscription(
        &self,
        _customer_id: &str,
        _price_id: &str,
        _quantity: i64,
        trial_days: Option<u32>,
    ) -> laravel::Result<Subscription> {
        // Paddle is merchant of record and collects the payment
        // method itself: a subscription exists only once a checkout
        // transaction for a recurring price is paid. Faking one
        // here would grant access nobody paid for.
        if trial_days.is_some() {
            return Err(laravel::Error::msg(
                "Paddle trials live on the price, not on subscription creation: set the trial on the Paddle price, then start the subscription through checkout().create(...)",
            ));
        }
        Err(laravel::Error::msg(
            "Paddle subscriptions start at checkout, not through an API call: use checkout().create(...) with a recurring price, and read the subscription from the subscription.created webhook",
        ))
    }

    async fn get_subscription(&self, subscription_id: &str) -> laravel::Result<Subscription> {
        self.client.get_subscription(subscription_id).await
    }

    async fn list_subscriptions(
        &self,
        customer_id: &str,
        limit: u64,
    ) -> laravel::Result<Vec<Subscription>> {
        self.client.list_subscriptions(customer_id, limit).await
    }

    async fn cancel_subscription(
        &self,
        subscription_id: &str,
        at_period_end: bool,
    ) -> laravel::Result<Subscription> {
        self.client
            .cancel_subscription(subscription_id, at_period_end)
            .await
    }

    async fn resume_subscription(
        &self,
        subscription_id: &str,
        subscription: Option<&Subscription>,
    ) -> laravel::Result<Subscription> {
        // Two different Paddle operations share the unified verb:
        // a paused subscription resumes; a subscription whose
        // cancel is scheduled has the scheduled change removed.
        // Without the current state, try resume first and fall back
        // to removing the scheduled change is wrong (a failed call
        // is not proof), so read the subscription when the caller
        // did not hand it over.
        let current = match subscription {
            Some(subscription) => subscription.clone(),
            None => self.client.get_subscription(subscription_id).await?,
        };
        if current.paused() {
            self.client.resume_subscription(subscription_id).await
        } else if current.cancel_at_period_end {
            self.client.remove_scheduled_change(subscription_id).await
        } else {
            Err(laravel::Error::msg(format!(
                "subscription `{subscription_id}` is neither paused nor scheduled to cancel, so there is nothing to resume"
            )))
        }
    }

    async fn swap_price(
        &self,
        subscription: &Subscription,
        item_id: Option<&str>,
        price_id: &str,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription> {
        let items = Self::updated_items(subscription, item_id, |item| PaddleSubscriptionItem {
            price_id: price_id.to_owned(),
            quantity: item.quantity,
        })?;
        self.client
            .update_subscription_items(&subscription.id, &items, proration.into())
            .await
    }

    async fn set_quantity(
        &self,
        subscription: &Subscription,
        item_id: Option<&str>,
        quantity: i64,
        proration: ProrationBehavior,
    ) -> laravel::Result<Subscription> {
        let items = Self::updated_items(subscription, item_id, |item| PaddleSubscriptionItem {
            price_id: item.price.id.clone(),
            quantity,
        })?;
        self.client
            .update_subscription_items(&subscription.id, &items, proration.into())
            .await
    }

    async fn pause_subscription(
        &self,
        subscription_id: &str,
        at_period_end: bool,
    ) -> laravel::Result<Subscription> {
        let effective_from = if at_period_end {
            PaddleEffectiveFrom::NextBillingPeriod
        } else {
            PaddleEffectiveFrom::Immediately
        };
        self.client
            .pause_subscription(subscription_id, effective_from, None)
            .await
    }

    async fn create_checkout(
        &self,
        customer_id: Option<&str>,
        price_id: &str,
        quantity: i64,
        success_url: &str,
        _cancel_url: &str,
        options: CheckoutOptions,
    ) -> laravel::Result<CheckoutSession> {
        // Paddle has no success or cancel redirect in its
        // transaction API: abandoning checkout leaves the
        // transaction unpaid, and the success redirect is
        // Paddle.js configuration. Both parameters stay for API
        // parity and are documented as unused on Paddle.
        self.client
            .create_checkout_session(customer_id, price_id, quantity, success_url, options)
            .await
    }

    async fn create_portal(
        &self,
        customer_id: &str,
        _return_url: &str,
    ) -> laravel::Result<PortalSession> {
        // Paddle's portal has no return URL; the session carries
        // authenticated deep links instead. The unified shape
        // returns the overview link.
        let session = self.client.create_portal_session(customer_id, &[]).await?;
        Ok(PortalSession {
            id: session.id,
            url: session.overview_url,
            customer: session.customer_id,
        })
    }

    async fn list_invoices(&self, customer_id: &str, limit: u64) -> laravel::Result<Vec<Invoice>> {
        self.client.list_invoices(customer_id, limit).await
    }

    async fn get_invoice(&self, invoice_id: &str) -> laravel::Result<Invoice> {
        self.client.get_invoice(invoice_id).await
    }
}
