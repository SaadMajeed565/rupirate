//! Webhooks: send and receive signed webhooks with one scheme,
//! one secret type, and one error type.
//!
//! Sending and receiving are two directions of one protocol
//! pair. This package is that pair, unifying the old
//! `rupirate-webhook-server` (which sent, despite the name) and
//! `rupirate-webhook-client` (which received): the receiver
//! verifies exactly the scheme the sender signs, the same
//! [`SigningSecret`] object configures both sides, and the wire
//! format is unchanged, so 0.1.0 senders and receivers still
//! interoperate with this package. Provider-specific schemes
//! (Stripe, Paddle) stay in rupirate-cashier; this package is
//! the generic pair.
//!
//! Features:
//!
//! - `send` (default): `send::Webhooks`, `send::WebhookCall`,
//!   signing, bounded retries, the SSRF destination policy, and
//!   the delivery log.
//! - `receive` (default): `receive::WebhookReceiver`,
//!   verification with secret rotation and replay tolerance,
//!   store-then-process with deduplication, and processors.
//! - `laravel` (opt-in, never default): the
//!   `WebhookServiceProvider`, `WEBHOOK_*` environment
//!   configuration, the throttled `POST /webhooks` endpoint,
//!   request-based receiving, and the framework HTTP sender.
//!   Without it, core send works through the
//!   `send::Sender` trait (set one with `Webhooks::sender`, or
//!   sending fails closed) and core receive through
//!   `receive(RawDelivery)`.
//!
//! With neither direction enabled only the shared core compiles:
//! the scheme constants, [`SigningSecret`]/[`SigningSecrets`],
//! and [`WebhookError`].
//!
//! In Laravel Rust, enable `send + receive + laravel` (the
//! facade's `webhook` feature does), register the provider, and
//! set `WEBHOOK_SECRET`:
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(rupirate::webhook::WebhookServiceProvider);
//! })
//! ```
//!
//! The pieces, one concept per type:
//!
//! - [`scheme`]: the one signed-message construction, header
//!   names, and payload caps both directions share.
//! - [`SigningSecret`] and [`SigningSecrets`]: secrets that
//!   cannot leak through Debug, current plus previous for
//!   rotation.
//! - [`WebhookError`]: one refusal/failure type for both
//!   directions, with HTTP statuses and generic public messages.
//! - `send`: `Webhooks` (defaults plus `send`), `WebhookCall`,
//!   `Signer`/`HmacSigner`, `DestinationPolicy`, `RetryPolicy`,
//!   `DeliveryLog`, `Sender`/`WebhookFake`.
//! - `receive`: `WebhookReceiver` (cap, verify, store,
//!   deduplicate, process, in that order),
//!   `SignatureValidator`/`HmacValidator`/`PayloadOnlyValidator`,
//!   `WebhookStore`, `Processors`, `ProcessMode`.

#[cfg(feature = "laravel")]
pub mod config;
pub mod error;
#[cfg(feature = "laravel")]
pub mod provider;
#[cfg(feature = "receive")]
pub mod receive;
pub mod scheme;
pub mod secret;
#[cfg(feature = "send")]
pub mod send;

#[cfg(feature = "laravel")]
pub use config::WebhookConfig;
pub use error::WebhookError;
#[cfg(feature = "laravel")]
pub use provider::WebhookServiceProvider;
pub use scheme::{
    DEFAULT_MAX_PAYLOAD_BYTES, EVENT_HEADER, HARD_MAX_PAYLOAD_BYTES, ID_HEADER, SIGNATURE_HEADER,
};
pub use secret::{SigningSecret, SigningSecrets, MAX_SECRETS, MAX_SECRET_BYTES, MIN_SECRET_BYTES};
