//! Environment configuration, read through the framework's
//! config sections. Requires the `laravel` feature.
//!
//! One section for both directions: `WEBHOOK_SECRET` is shared
//! (the send side signs with it, the receive side verifies with
//! it), and direction-specific settings live under
//! `WEBHOOK_SEND_*` / `WEBHOOK_RECEIVE_*`. Fields for a direction
//! whose feature is off are not compiled in.

#[cfg(any(feature = "send", feature = "receive"))]
use std::time::Duration;

#[cfg(feature = "receive")]
use std::sync::Arc;

use laravel::config::Section;

#[cfg(any(feature = "send", feature = "receive"))]
use crate::error::WebhookError;
#[cfg(any(feature = "send", feature = "receive"))]
use crate::scheme::HARD_MAX_PAYLOAD_BYTES;
#[cfg(any(feature = "send", feature = "receive"))]
use crate::secret::SigningSecret;
#[cfg(feature = "receive")]
use crate::secret::SigningSecrets;

#[cfg(feature = "send")]
use crate::send::delivery::MAX_LOG_CAPACITY;
#[cfg(feature = "send")]
use crate::send::destination::DestinationPolicy;
#[cfg(feature = "send")]
use crate::send::retry::RetryPolicy;
#[cfg(feature = "send")]
use crate::send::webhooks::Webhooks;

#[cfg(feature = "receive")]
use crate::receive::receiver::{ProcessMode, WebhookReceiver};
#[cfg(feature = "receive")]
use crate::receive::stored::MAX_STORE_CAPACITY;
#[cfg(feature = "receive")]
use crate::receive::validator::HmacValidator;

/// Configuration for the webhook package, read from the
/// environment. There is deliberately no `Debug` implementation:
/// the section holds the signing secrets.
#[derive(Clone, Section)]
pub struct WebhookConfig {
    /// The current signing secret, shared by both directions: the
    /// send side signs with it by default and the receive side
    /// verifies with it. Empty means sends must set a per-call
    /// secret and the receive endpoint fails closed with a 500.
    #[env("WEBHOOK_SECRET", default = "")]
    pub secret: String,

    /// The previous signing secret, accepted by the receiver
    /// during rotation. Remove it once every sender uses the
    /// current secret.
    #[cfg(feature = "receive")]
    #[env("WEBHOOK_PREVIOUS_SECRET", default = "")]
    pub previous_secret: String,

    /// How many attempts a delivery gets by default (1 to 10).
    #[cfg(feature = "send")]
    #[env("WEBHOOK_SEND_MAX_ATTEMPTS", default = 5)]
    pub send_max_attempts: u32,

    /// The first wait between attempts, in seconds; each next wait
    /// doubles, up to the max delay.
    #[cfg(feature = "send")]
    #[env("WEBHOOK_SEND_BASE_DELAY_SECONDS", default = 10)]
    pub send_base_delay_seconds: u64,

    /// The longest wait between attempts, in seconds.
    #[cfg(feature = "send")]
    #[env("WEBHOOK_SEND_MAX_DELAY_SECONDS", default = 900)]
    pub send_max_delay_seconds: u64,

    /// How long one attempt may take, in seconds (1 to 120).
    #[cfg(feature = "send")]
    #[env("WEBHOOK_SEND_TIMEOUT_SECONDS", default = 10)]
    pub send_timeout_seconds: u64,

    /// The largest payload sent, in bytes (at most the unified
    /// hard cap, 1 MiB).
    #[cfg(feature = "send")]
    #[env("WEBHOOK_SEND_MAX_PAYLOAD_BYTES", default = 262144)]
    pub send_max_payload_bytes: usize,

    /// How many delivery records the in-memory log keeps.
    #[cfg(feature = "send")]
    #[env("WEBHOOK_SEND_LOG_CAPACITY", default = 1000)]
    pub send_log_capacity: usize,

    /// Allow plain HTTP destinations. Off by default; see
    /// `DestinationPolicy::allow_http`.
    #[cfg(feature = "send")]
    #[env("WEBHOOK_SEND_ALLOW_HTTP", default = false)]
    pub send_allow_http: bool,

    /// Allow private and loopback destinations. Off by default;
    /// never enable it for user-supplied URLs.
    #[cfg(feature = "send")]
    #[env("WEBHOOK_SEND_ALLOW_PRIVATE", default = false)]
    pub send_allow_private: bool,

    /// How far a delivery timestamp may be from now, in seconds.
    #[cfg(feature = "receive")]
    #[env("WEBHOOK_RECEIVE_TOLERANCE_SECONDS", default = 300)]
    pub receive_tolerance_seconds: i64,

    /// The largest payload accepted, in bytes (at most the
    /// unified hard cap, 1 MiB).
    #[cfg(feature = "receive")]
    #[env("WEBHOOK_RECEIVE_MAX_PAYLOAD_BYTES", default = 262144)]
    pub receive_max_payload_bytes: usize,

    /// The path the provider registers the endpoint on.
    #[cfg(feature = "receive")]
    #[env("WEBHOOK_RECEIVE_PATH", default = "/webhooks")]
    pub receive_path: String,

    /// Whether the provider registers the endpoint at all. Turn it
    /// off to mount your own route calling the receiver.
    #[cfg(feature = "receive")]
    #[env("WEBHOOK_RECEIVE_ROUTE_ENABLED", default = true)]
    pub receive_route_enabled: bool,

    /// `inline` processes before answering; `deferred` stores and
    /// answers at once, and your job drains pending deliveries.
    #[cfg(feature = "receive")]
    #[env("WEBHOOK_RECEIVE_PROCESS_MODE", default = "inline")]
    pub receive_process_mode: String,

    /// How long inline processing may run, in seconds (1 to 120).
    #[cfg(feature = "receive")]
    #[env("WEBHOOK_RECEIVE_PROCESS_TIMEOUT_SECONDS", default = 25)]
    pub receive_process_timeout_seconds: u64,

    /// How many deliveries the in-memory store keeps.
    #[cfg(feature = "receive")]
    #[env("WEBHOOK_RECEIVE_STORE_CAPACITY", default = 10000)]
    pub receive_store_capacity: usize,

    /// Require valid JSON payloads.
    #[cfg(feature = "receive")]
    #[env("WEBHOOK_RECEIVE_REQUIRE_JSON", default = true)]
    pub receive_require_json: bool,
}

impl WebhookConfig {
    /// The endpoint path, validated: absolute, no query, no
    /// fragment, no whitespace or control characters.
    #[cfg(feature = "receive")]
    pub fn endpoint_path(&self) -> Result<String, WebhookError> {
        let path = self.receive_path.trim();
        if !path.starts_with('/')
            || path.len() > 256
            || path.contains("//")
            || path.chars().any(|c| {
                c.is_control()
                    || c.is_whitespace()
                    || matches!(c, '?' | '#' | '*' | '{' | '}' | '\\')
            })
        {
            return Err(WebhookError::invalid(
                "WEBHOOK_RECEIVE_PATH must be an absolute path without query or fragment",
            ));
        }
        Ok(path.to_owned())
    }

    /// Build the [`Webhooks`] service these settings describe. A
    /// set-but-invalid secret or policy is an error, not a silent
    /// fallback.
    #[cfg(feature = "send")]
    pub fn webhooks(&self) -> Result<Webhooks, WebhookError> {
        let retry = RetryPolicy::new()
            .max_attempts(self.send_max_attempts)
            .base_delay(Duration::from_secs(self.send_base_delay_seconds))
            .max_delay(Duration::from_secs(self.send_max_delay_seconds));
        retry.validate()?;
        if self.send_timeout_seconds == 0 || self.send_timeout_seconds > 120 {
            return Err(WebhookError::invalid(
                "WEBHOOK_SEND_TIMEOUT_SECONDS must be between 1 and 120",
            ));
        }
        if self.send_max_payload_bytes == 0 || self.send_max_payload_bytes > HARD_MAX_PAYLOAD_BYTES
        {
            return Err(WebhookError::invalid(format!(
                "WEBHOOK_SEND_MAX_PAYLOAD_BYTES must be between 1 and {HARD_MAX_PAYLOAD_BYTES}"
            )));
        }
        if self.send_log_capacity == 0 || self.send_log_capacity > MAX_LOG_CAPACITY {
            return Err(WebhookError::invalid(format!(
                "WEBHOOK_SEND_LOG_CAPACITY must be between 1 and {MAX_LOG_CAPACITY}"
            )));
        }
        let mut policy = DestinationPolicy::new();
        if self.send_allow_http {
            policy = policy.allow_http();
        }
        if self.send_allow_private {
            policy = policy.allow_private();
        }
        let mut webhooks = Webhooks::new()
            .retry(retry)
            .timeout(Duration::from_secs(self.send_timeout_seconds))
            .max_payload_bytes(self.send_max_payload_bytes)
            .destination_policy(policy)
            .log_capacity(self.send_log_capacity);
        if !self.secret.is_empty() {
            webhooks = webhooks.secret(SigningSecret::new(self.secret.clone())?);
        }
        Ok(webhooks)
    }

    /// Build the [`WebhookReceiver`] these settings describe. A
    /// set-but-invalid secret, mode, or timeout is an error; an
    /// empty secret builds a receiver that fails closed.
    #[cfg(feature = "receive")]
    pub fn receiver(&self) -> Result<WebhookReceiver, WebhookError> {
        let mut secrets = SigningSecrets::new();
        if !self.secret.is_empty() {
            secrets = secrets.with(SigningSecret::new(self.secret.clone())?)?;
        }
        if !self.previous_secret.is_empty() {
            secrets = secrets.with(SigningSecret::new(self.previous_secret.clone())?)?;
        }
        if !(0..=3600).contains(&self.receive_tolerance_seconds) {
            return Err(WebhookError::invalid(
                "WEBHOOK_RECEIVE_TOLERANCE_SECONDS must be between 0 and 3600",
            ));
        }
        if self.receive_process_timeout_seconds == 0 || self.receive_process_timeout_seconds > 120 {
            return Err(WebhookError::invalid(
                "WEBHOOK_RECEIVE_PROCESS_TIMEOUT_SECONDS must be between 1 and 120",
            ));
        }
        if self.receive_max_payload_bytes == 0
            || self.receive_max_payload_bytes > HARD_MAX_PAYLOAD_BYTES
        {
            return Err(WebhookError::invalid(format!(
                "WEBHOOK_RECEIVE_MAX_PAYLOAD_BYTES must be between 1 and {HARD_MAX_PAYLOAD_BYTES}"
            )));
        }
        if self.receive_store_capacity == 0 || self.receive_store_capacity > MAX_STORE_CAPACITY {
            return Err(WebhookError::invalid(format!(
                "WEBHOOK_RECEIVE_STORE_CAPACITY must be between 1 and {MAX_STORE_CAPACITY}"
            )));
        }
        let mode = match self.receive_process_mode.as_str() {
            "inline" => ProcessMode::Inline,
            "deferred" => ProcessMode::Deferred,
            other => {
                return Err(WebhookError::invalid(format!(
                    "unknown WEBHOOK_RECEIVE_PROCESS_MODE `{other}`: use `inline` or `deferred`"
                )));
            }
        };
        Ok(WebhookReceiver::new(secrets.clone())
            .validator(Arc::new(
                HmacValidator::new(secrets).tolerance_seconds(self.receive_tolerance_seconds),
            ))
            .max_payload_bytes(self.receive_max_payload_bytes)
            .require_json(self.receive_require_json)
            .mode(mode)
            .process_timeout(Duration::from_secs(self.receive_process_timeout_seconds))
            .store_capacity(self.receive_store_capacity))
    }
}
