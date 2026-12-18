//! Receiving webhooks: signature verification, store-then-process,
//! and deduplication. Enabled by the `receive` feature (on by
//! default).
//!
//! The entry point is [`WebhookReceiver`]: hand it a
//! [`RawDelivery`] with `receive`, or, with the `laravel`
//! feature, the framework request with `receive_request` (or let
//! the provider's throttled endpoint do it).

#[cfg(feature = "laravel")]
pub mod http;
pub mod processor;
pub mod receiver;
pub mod stored;
pub mod validator;

pub use processor::{Processors, WebhookProcessor, MAX_PROCESSORS};
pub use receiver::{
    ProcessMode, RawDelivery, Receipt, WebhookReceiver, DEFAULT_MAX_PAYLOAD_BYTES,
    HARD_MAX_PAYLOAD_BYTES, PROCESSING_LEASE_SECONDS,
};
pub use stored::{
    InMemoryWebhookStore, StoreOutcome, StoredWebhook, WebhookStatus, WebhookStore,
    MAX_STORE_CAPACITY,
};
pub use validator::{
    DeliveryContext, HmacValidator, PayloadOnlyValidator, SignatureValidator, EVENT_HEADER,
    ID_HEADER, SIGNATURE_HEADER,
};
