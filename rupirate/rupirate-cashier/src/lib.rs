//! Cashier: subscriptions and billing for Laravel Rust.
//!
//! One fluent billing API, in the shape of Laravel Cashier, over
//! two providers: Stripe (the default) and Paddle (behind the
//! `paddle` Cargo feature, selected with `CASHIER_PROVIDER=paddle`).
//! Customers, subscriptions (create / swap / cancel / pause /
//! resume), Checkout, the customer portal, and invoices work the
//! same either way, and webhooks are verified with the endpoint
//! secret and dispatched as framework events, so an app listens
//! with `#[listener(WebhookReceived)]` (Stripe) or
//! `#[listener(PaddleWebhookReceived)]` (Paddle). Your own
//! endpoint hands the framework request to
//! `cashier.webhooks().handle_request(&mut request)` (or
//! `handle_paddle_request`), which reads the exact raw body
//! and signature header itself.
//!
//! Paddle is a merchant of record: it is the legal seller, handles
//! sales tax and VAT, and issues the invoices. Where that model
//! genuinely differs (subscriptions start at Checkout, invoices
//! are transactions, trials live on the price, there is no
//! idempotency-key header), the method docs say so and the typed
//! [`PaddleClient`] is the escape hatch. Nothing is faked to look
//! like Stripe.
//!
//! The API is split by concept: [`Cashier`] is the entry point and
//! each concern has its own class, reached through an accessor:
//! [`Customers`] (`cashier.customers()`), [`Subscriptions`]
//! (`cashier.subscriptions()`), [`Checkout`] (`cashier.checkout()`),
//! [`Portal`] (`cashier.portal()`), [`Invoices`]
//! (`cashier.invoices()`), and [`Webhooks`] (`cashier.webhooks()`).
//! Before 0.5.0 every method sat flat on `Cashier`; the flat methods
//! remain as deprecated aliases, except `checkout(...)` and
//! `invoices(...)`, whose names are now the accessors.
//!
//! The package talks to the provider through the framework's HTTP
//! client, so `client::fake()` intercepts every call in tests. It
//! keeps no local subscription tables: the provider is the source
//! of truth, and the structs in [`models`] are the billing objects
//! themselves, with the status helpers Cashier adds (`active`,
//! `on_trial`, `on_grace_period`, ...).

#[cfg(not(any(feature = "stripe", feature = "paddle")))]
compile_error!(
    "rupirate-cashier needs at least one billing provider: enable the `stripe` feature (the default) and/or the `paddle` feature"
);

pub(crate) mod billing;
pub mod cashier;
pub mod commands;
pub mod config;
pub mod http;
pub mod models;
#[cfg(feature = "paddle")]
pub mod paddle;
pub mod provider;
#[cfg(feature = "stripe")]
pub mod stripe;
pub(crate) mod support;
#[cfg(feature = "stripe")]
pub mod webhook;

pub use cashier::{
    Billable, Cashier, Checkout, Customers, Invoices, Portal, Subscriptions, Webhooks,
};
pub use config::{BillingProvider, CashierConfig};
pub use models::{
    CheckoutMode, CheckoutOptions, CheckoutSession, Customer, Invoice, PortalSession, Price,
    ProrationBehavior, Subscription, SubscriptionItem, SubscriptionStatus,
};
#[cfg(feature = "paddle")]
pub use paddle::{
    verify_and_parse_paddle, verify_and_parse_paddle_request, verify_paddle_signature,
    PaddleClient, PaddleEffectiveFrom, PaddleEnvironment, PaddlePortalSession,
    PaddlePortalSubscriptionLinks, PaddleProrationMode, PaddleSubscriptionItem, PaddleTransaction,
    PaddleWebhookEvent, PaddleWebhookReceived, PADDLE_SIGNATURE_HEADER,
};
pub use provider::CashierServiceProvider;
#[cfg(feature = "stripe")]
pub use stripe::StripeClient;
#[cfg(feature = "stripe")]
pub use webhook::{
    verify_and_parse, verify_and_parse_request, verify_signature, WebhookEvent, WebhookReceived,
    STRIPE_SIGNATURE_HEADER,
};
