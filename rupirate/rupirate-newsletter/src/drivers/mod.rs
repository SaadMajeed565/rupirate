#![allow(dead_code)] // helpers serve the feature-gated drivers; a build with fewer drivers leaves some unused
//! The provider drivers: one class per provider, one subscription
//! API above them.
//!
//! Each driver owns exactly what differs between providers: the
//! fixed endpoint, the credential header, the request shapes, and
//! the status vocabulary. Everything else (validation, fail
//! closed, secret handling, error mapping without echoing bodies)
//! is shared, so a driver cannot accidentally be the lenient one.
//!
//! Where a provider genuinely cannot do something (tags on Brevo
//! or MailerLite, a no-update subscribe on an upsert-only API),
//! the driver returns [`NewsletterError::Unsupported`] instead of
//! silently dropping the request. The provider's own API or SDK
//! is the escape hatch; for Mailcoach that is
//! `rupirate-mailcoach-sdk`, which this package composes with
//! rather than duplicates: campaigns, templates, and automations
//! live there, list membership lives here.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use crate::address::{sanitize_error_code, sanitize_provider_text, EmailAddress, ListId};
use crate::error::NewsletterError;
use crate::secret::ApiKey;
use crate::transport::{
    FrameworkTransport, NewsletterTransport, ProviderAnswer, ProviderCall, MAX_RESPONSE_BYTES,
};
use crate::types::{MailingList, SubscribeOptions, Subscriber};

#[cfg(feature = "brevo")]
pub mod brevo;
#[cfg(feature = "mailchimp")]
pub mod mailchimp;
#[cfg(feature = "mailcoach")]
pub mod mailcoach;
#[cfg(feature = "mailerlite")]
pub mod mailerlite;

#[cfg(feature = "brevo")]
pub use brevo::Brevo;
#[cfg(feature = "mailchimp")]
pub use mailchimp::Mailchimp;
#[cfg(feature = "mailcoach")]
pub use mailcoach::Mailcoach;
#[cfg(feature = "mailerlite")]
pub use mailerlite::MailerLite;

/// The default provider timeout. A provider that has not answered
/// in ten seconds is unavailable; the caller decides whether to
/// retry, because a subscribe may or may not have landed.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// The longest provider timeout accepted. A misconfiguration
/// cannot hang a worker for hours.
pub const MAX_TIMEOUT: Duration = Duration::from_secs(60);

pub(crate) type DriverFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, NewsletterError>> + Send + 'a>>;

/// What every provider driver provides. Application code usually
/// holds the configured [`Newsletter`](crate::Newsletter) instead
/// of a driver directly; the trait is public so a custom provider
/// can join the same API.
///
/// Semantics every driver keeps:
///
/// - `subscribe` with double opt-in leaves the subscriber
///   `Pending`; it never reports them subscribed.
/// - `unsubscribe` is idempotent: unsubscribing an address that
///   is not on the list succeeds, because the goal state (not
///   subscribed) already holds. It never deletes the subscriber
///   and never resubscribes anyone.
/// - `delete_subscriber` is the erasure operation, separate from
///   unsubscribe, and also idempotent.
/// - `get_subscriber` returns `Ok(None)` only for "not on this
///   list"; auth, validation, and network failures are errors.
pub trait NewsletterDriver: Send + Sync {
    /// The provider name: `mailchimp`, `mailerlite`, `brevo`, or
    /// `mailcoach`.
    fn name(&self) -> &'static str;

    fn subscribe<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
        options: &'a SubscribeOptions,
    ) -> DriverFuture<'a, Subscriber>;

    fn unsubscribe<'a>(&'a self, list: &'a ListId, email: &'a EmailAddress)
        -> DriverFuture<'a, ()>;

    fn get_subscriber<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
    ) -> DriverFuture<'a, Option<Subscriber>>;

    fn add_tags<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
        tags: &'a [String],
    ) -> DriverFuture<'a, ()>;

    fn remove_tags<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
        tags: &'a [String],
    ) -> DriverFuture<'a, ()>;

    fn delete_subscriber<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
    ) -> DriverFuture<'a, ()>;

    fn lists(&self) -> DriverFuture<'_, Vec<MailingList>>;
}

/// The shared driver state: API key, transport, timeout. Drivers
/// compose this instead of each reimplementing the call.
pub(crate) struct DriverCore {
    pub provider: &'static str,
    pub key: ApiKey,
    pub transport: Arc<dyn NewsletterTransport>,
    pub timeout: Duration,
}

impl DriverCore {
    pub fn new(provider: &'static str, key: ApiKey) -> Self {
        Self {
            provider,
            key,
            transport: Arc::new(FrameworkTransport::new()),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    pub fn with_transport(mut self, transport: Arc<dyn NewsletterTransport>) -> Self {
        self.transport = transport;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout.clamp(Duration::from_secs(1), MAX_TIMEOUT);
        self
    }

    /// Run one provider call and map the answer. A 2xx answer is
    /// returned for parsing. A 404 is returned only when
    /// `allow_not_found` (the caller turns it into `None` or an
    /// idempotent success); every other status becomes a typed
    /// error carrying the status and a sanitized machine code,
    /// never the body.
    pub async fn execute(
        &self,
        method: &'static str,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<serde_json::Value>,
        allow_not_found: bool,
    ) -> Result<ProviderAnswer, NewsletterError> {
        let answer = self
            .transport
            .send(ProviderCall {
                method,
                url,
                headers,
                body,
                timeout: self.timeout,
            })
            .await
            .map_err(|error| match error {
                // The transport does not know which provider it
                // carried; name it here.
                NewsletterError::Unavailable { .. } => NewsletterError::Unavailable {
                    provider: self.provider,
                },
                NewsletterError::MalformedResponse { .. } => NewsletterError::MalformedResponse {
                    provider: self.provider,
                },
                other => other,
            })?;
        if answer.body.len() > MAX_RESPONSE_BYTES {
            return Err(NewsletterError::MalformedResponse {
                provider: self.provider,
            });
        }
        match answer.status {
            200..=299 => Ok(answer),
            404 if allow_not_found => Ok(answer),
            429 => Err(NewsletterError::RateLimited {
                provider: self.provider,
                retry_after_seconds: answer.retry_after_seconds,
            }),
            status => Err(NewsletterError::Provider {
                provider: self.provider,
                status,
                code: error_code(&answer.body),
            }),
        }
    }

    /// Parse a 2xx answer body as a JSON object. An empty body is
    /// an empty object (several providers answer `204`); anything
    /// else that is not an object is malformed.
    pub fn json_object(
        &self,
        answer: &ProviderAnswer,
    ) -> Result<serde_json::Map<String, serde_json::Value>, NewsletterError> {
        if answer.body.iter().all(|b| b.is_ascii_whitespace()) {
            return Ok(serde_json::Map::new());
        }
        let value: serde_json::Value =
            serde_json::from_slice(&answer.body).map_err(|_| self.malformed())?;
        value.as_object().cloned().ok_or_else(|| self.malformed())
    }

    pub fn malformed(&self) -> NewsletterError {
        NewsletterError::MalformedResponse {
            provider: self.provider,
        }
    }
}

/// Extract a safe machine code from an error body: the first of
/// `code`, `error_code`, `type`, or `title` that is short and
/// machine-shaped. Sentences and addresses are dropped by
/// [`sanitize_error_code`].
fn error_code(body: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let object = value.as_object()?;
    for field in ["code", "error_code", "type", "title"] {
        if let Some(code) = sanitize_error_code(object.get(field).and_then(|v| v.as_str())) {
            return Some(code);
        }
    }
    None
}

/// A sanitized string field from a provider object, when present
/// and non-empty.
pub(crate) fn text_field(
    object: &serde_json::Map<String, serde_json::Value>,
    field: &str,
) -> Option<String> {
    let raw = object.get(field)?.as_str()?;
    let clean = sanitize_provider_text(raw, 255);
    (!clean.is_empty()).then_some(clean)
}

/// A provider identifier field (string or number) as sanitized
/// text. Identifiers are capped harder than names: anything long
/// is not an identifier.
pub(crate) fn id_field(
    object: &serde_json::Map<String, serde_json::Value>,
    field: &str,
) -> Option<String> {
    match object.get(field)? {
        serde_json::Value::String(raw) => {
            let clean = sanitize_provider_text(raw, 128);
            (!clean.is_empty()).then_some(clean)
        }
        serde_json::Value::Number(number) => number.as_u64().map(|n| n.to_string()),
        _ => None,
    }
}

/// The `data` wrapper several providers put around the real
/// object, or the object itself when there is no wrapper.
pub(crate) fn data_object(
    core: &DriverCore,
    answer: &ProviderAnswer,
) -> Result<serde_json::Map<String, serde_json::Value>, NewsletterError> {
    let object = core.json_object(answer)?;
    match object.get("data") {
        Some(serde_json::Value::Object(inner)) => Ok(inner.clone()),
        Some(_) => Err(core.malformed()),
        None => Ok(object),
    }
}
