//! Deprecated: use `rupirate-webhook` instead.
//!
//! Sending webhooks merged into
//! [`rupirate-webhook`](https://crates.io/crates/rupirate-webhook)
//! 0.1.0 as its `send` side, on one signing scheme shared with the
//! receive side. This final 0.2.0 release is a re-export shim over
//! `rupirate_webhook::send`; the types are the survivor's own.
//! `WebhookServerConfig` and `WebhookServerServiceProvider` are
//! deprecated aliases of `WebhookConfig` and
//! `WebhookServiceProvider`.
//!
//! ```toml
//! # Before
//! rupirate-webhook-server = "0.2"
//!
//! # After
//! rupirate-webhook = { version = "0.1", default-features = false, features = ["send", "laravel"] }
//! ```
//!
//! Through the facade, `webhook` replaces `webhook_server`.

#[deprecated(
    since = "0.2.0",
    note = "rupirate-webhook-server merged into rupirate-webhook 0.1.0 (send side); use rupirate_webhook::send"
)]
pub use rupirate_webhook::send::*;

#[deprecated(
    since = "0.2.0",
    note = "use rupirate_webhook::WebhookConfig"
)]
pub use rupirate_webhook::WebhookConfig as WebhookServerConfig;

#[deprecated(
    since = "0.2.0",
    note = "use rupirate_webhook::WebhookServiceProvider"
)]
pub use rupirate_webhook::WebhookServiceProvider as WebhookServerServiceProvider;

#[deprecated(since = "0.2.0", note = "use rupirate_webhook::WebhookError")]
pub use rupirate_webhook::WebhookError;

#[deprecated(since = "0.2.0", note = "use rupirate_webhook::SigningSecret")]
pub use rupirate_webhook::SigningSecret;
