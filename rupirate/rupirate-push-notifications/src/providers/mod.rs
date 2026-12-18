//! The provider drivers: one concept, three services.
//!
//! Each driver renders the provider-neutral [`PushMessage`] into
//! its service's payload, enforces that service's size cap before
//! sending, and maps the service's answer onto [`PushError`] so
//! callers handle one error shape: prune on
//! [`PushError::Gone`], retry on
//! [`PushError::Unavailable`], fix credentials on
//! [`PushError::Authentication`].

use std::future::Future;
use std::pin::Pin;

use crate::error::{ProviderKind, Result};
use crate::message::PushMessage;
use crate::target::PushTarget;

#[cfg(feature = "apns")]
pub mod apns;
#[cfg(feature = "fcm")]
pub mod fcm;
#[cfg(feature = "webpush")]
pub mod webpush;

/// A delivered message, as far as the provider confirms it. Push
/// delivery past the provider is best-effort; a receipt means the
/// provider accepted the message, not that a human saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryReceipt {
    /// The provider that accepted the message.
    pub provider: ProviderKind,
    /// The provider's message identifier, when it returns one.
    pub message_id: Option<String>,
    /// The target identity the message went to. Safe to log.
    pub target_identity: String,
}

/// One push provider driver. Implementations are the three bundled
/// drivers; the trait is public so an application can wrap a driver
/// (metrics, a second FCM project) or add a service this package
/// does not cover.
pub trait PushProvider: Send + Sync {
    /// Which provider this driver delivers through.
    fn kind(&self) -> ProviderKind;

    /// Deliver one message to one target of this provider's kind.
    ///
    /// # Errors
    ///
    /// [`PushError`](crate::PushError) in its provider-neutral
    /// shape. A target of another provider's kind is
    /// [`PushError::InvalidMessage`](crate::PushError::InvalidMessage).
    fn send<'a>(
        &'a self,
        target: &'a PushTarget,
        message: &'a PushMessage,
    ) -> Pin<Box<dyn Future<Output = Result<DeliveryReceipt>> + Send + 'a>>;
}

/// The payload size cap FCM and APNs both enforce: 4096 bytes.
#[cfg(any(feature = "fcm", feature = "apns"))]
pub(crate) const MAX_PROVIDER_PAYLOAD_BYTES: usize = 4096;

/// Reduce a provider reason to safe text: keep the documented code
/// shape (letters, digits, `_`, `-`, `.`, spaces), cap the length,
/// and drop everything else. Provider bodies can echo tokens and
/// payload fragments; the code is all an error needs.
#[cfg(any(feature = "fcm", feature = "apns"))]
pub(crate) fn safe_reason(reason: &str) -> String {
    let cleaned: String = reason
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ' '))
        .take(128)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "no reason given".to_string()
    } else {
        trimmed.to_string()
    }
}
