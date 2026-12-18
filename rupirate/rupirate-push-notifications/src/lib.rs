//! Push notifications for Laravel Rust: FCM, APNs, and Web Push
//! as feature-gated drivers of one package.
//!
//! The framework notifies by mail, SMS, and Slack, and lets
//! packages add channels. This package is the push channel pack:
//! one provider-neutral message, three drivers, subscription
//! management with pruning, and a [`PushChannel`] that plugs into
//! the framework's notification flow, queued delivery included.
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(rupirate::push_notifications::PushServiceProvider);
//! })
//! ```
//!
//! ```ignore
//! let push = laravel::resolve::<rupirate::push_notifications::Push>().await?;
//! let message = PushMessage::alert("Invoice paid", "Your invoice is paid.")
//!     .data("invoice_id", "42");
//! push.send(&PushTarget::fcm(device_token)?, &message).await?;
//! ```
//!
//! The pieces, one concept per type:
//!
//! - [`PushServiceProvider`] wires the package into an
//!   application; [`PushConfig`] is the `PUSH_*` environment
//!   section.
//! - [`Push`] is the service: one send API over the configured
//!   drivers.
//! - [`PushMessage`] is the provider-neutral message, with
//!   [`Priority`] as its delivery urgency.
//! - [`PushTarget`] is where a message goes: an FCM token, an APNs
//!   token, or a [`WebPushSubscription`]. [`DeviceToken`] and
//!   [`PushRoute`] are its parts.
//! - The drivers, behind the [`PushProvider`] trait:
//!   `FcmProvider`, `ApnsProvider`, and `WebPushProvider`, each
//!   behind its cargo feature.
//! - [`Subscriptions`] manages registrations per owner and prunes
//!   dead targets as providers report them; [`SubscriptionStore`]
//!   is the storage seam and [`InMemorySubscriptions`] the bundled
//!   store.
//! - [`PushChannel`] is the framework notification channel.
//! - [`PushError`] is the one error shape: prune on `Gone`, retry
//!   on `Unavailable`, fix credentials on `Authentication`.
//! - [`PushFake`] and [`PushProviderFake`] record sends in tests.
//! - [`Secret`] wraps credentials so they stay out of `Debug`
//!   output and logs.
//!
//! Credentials fail closed and never leak: provider error bodies
//! are reduced to their documented reason codes, tokens and keys
//! are redacted in `Debug`, and endpoints are fixed per provider
//! or, for Web Push subscriptions, validated as an SSRF surface.
//! Payload caps are enforced before sending, per provider.
//!
//! Push payloads travel through Apple, Google, and browser push
//! infrastructure and sit on lock screens. Keep personal data out
//! of titles, bodies, and data: send an identifier and fetch the
//! details in the app.

pub mod channel;
pub mod config;
pub mod error;
pub mod message;
pub mod provider;
pub mod providers;
pub mod push;
pub mod secret;
pub mod subscriptions;
pub mod target;
pub mod transport;

pub use channel::PushChannel;
pub use config::PushConfig;
pub use error::{ProviderKind, PushError, Result};
pub use message::{
    Priority, PushMessage, MAX_BODY_CHARS, MAX_DATA_CHARS, MAX_DATA_ENTRIES, MAX_TITLE_CHARS,
};
pub use provider::PushServiceProvider;
#[cfg(feature = "apns")]
pub use providers::apns::{ApnsEnvironment, ApnsProvider};
#[cfg(feature = "fcm")]
pub use providers::fcm::FcmProvider;
#[cfg(feature = "webpush")]
pub use providers::webpush::{WebPushProvider, MAX_WEBPUSH_PLAINTEXT_BYTES};
pub use providers::{DeliveryReceipt, PushProvider};
pub use push::{Push, PushProviderFake, TargetOutcome};
pub use secret::Secret;
#[cfg(feature = "webpush")]
pub use secret::VapidKeys;
pub use subscriptions::{
    InMemorySubscriptions, SubscriptionStore, Subscriptions, MAX_TARGETS_PER_OWNER,
};
pub use target::{DeviceToken, PushRoute, PushTarget, WebPushSubscription, MAX_TARGETS};
#[cfg(feature = "apns")]
pub use transport::Http2Transport;
pub use transport::{
    FrameworkTransport, ProviderAnswer, ProviderCall, PushFake, PushTransport, MAX_RESPONSE_BYTES,
};
