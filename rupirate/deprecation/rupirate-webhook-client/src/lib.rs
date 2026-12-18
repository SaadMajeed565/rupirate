//! Deprecated: use `rupirate-webhook` instead.
//!
//! Receiving webhooks merged into
//! [`rupirate-webhook`](https://crates.io/crates/rupirate-webhook)
//! 0.1.0 as its `receive` side, on one signing scheme shared with
//! the send side. This final 0.2.0 release is a re-export shim over
//! `rupirate_webhook::receive`; the types are the survivor's own.
//! `WebhookClientConfig` and `WebhookClientServiceProvider` are
//! deprecated aliases of `WebhookConfig` and
//! `WebhookServiceProvider`.
//!
//! ```toml
//! # Before
//! rupirate-webhook-client = "0.2"
//!
//! # After
//! rupirate-webhook = { version = "0.1", default-features = false, features = ["receive", "laravel"] }
//! ```
//!
//! Through the facade, `webhook` replaces `webhook_client`.

#[deprecated(
    since = "0.2.0",
    note = "rupirate-webhook-client merged into rupirate-webhook 0.1.0 (receive side); use rupirate_webhook::receive"
)]
pub use rupirate_webhook::receive::*;

#[deprecated(
    since = "0.2.0",
    note = "use rupirate_webhook::WebhookConfig"
)]
pub use rupirate_webhook::WebhookConfig as WebhookClientConfig;

#[deprecated(
    since = "0.2.0",
    note = "use rupirate_webhook::WebhookServiceProvider"
)]
pub use rupirate_webhook::WebhookServiceProvider as WebhookClientServiceProvider;

#[deprecated(since = "0.2.0", note = "use rupirate_webhook::WebhookError")]
pub use rupirate_webhook::WebhookError;

#[deprecated(
    since = "0.2.0",
    note = "use rupirate_webhook::{SigningSecret, SigningSecrets}"
)]
pub use rupirate_webhook::{SigningSecret, SigningSecrets};
