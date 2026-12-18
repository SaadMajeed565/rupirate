//! Sending webhooks: signing, bounded retries, the SSRF
//! destination policy, and the delivery log. Enabled by the
//! `send` feature (on by default).
//!
//! The entry point is [`Webhooks`]; one delivery is a
//! [`WebhookCall`]. Without the `laravel` feature there is no
//! default transport, so set a [`Sender`] (or [`WebhookFake`] in
//! tests) with `Webhooks::sender`.

pub mod call;
pub mod delivery;
pub mod destination;
pub mod retry;
pub mod sender;
pub mod signer;
pub mod webhooks;

pub use call::{
    WebhookCall, DEFAULT_MAX_PAYLOAD_BYTES, HARD_MAX_PAYLOAD_BYTES, MAX_EVENT_BYTES, MAX_HEADERS,
    MAX_TIMEOUT,
};
pub use delivery::{
    DeliveryLog, DeliveryRecord, DeliveryReport, InMemoryDeliveryLog, MAX_LOG_CAPACITY,
};
pub use destination::{Destination, DestinationPolicy};
pub use retry::RetryPolicy;
#[cfg(feature = "laravel")]
pub use sender::FrameworkSender;
pub use sender::{AttemptOutcome, PreparedAttempt, Sender, WebhookFake, MAX_RECORDED_ATTEMPTS};
pub use signer::{HmacSigner, Signer, EVENT_HEADER, ID_HEADER, SIGNATURE_HEADER};
pub use webhooks::Webhooks;
