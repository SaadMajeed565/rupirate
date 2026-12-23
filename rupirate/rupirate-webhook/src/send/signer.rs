use crate::secret::SigningSecret;

pub use crate::scheme::{EVENT_HEADER, ID_HEADER, SIGNATURE_HEADER};

/// How a call is signed. Implement this for a receiver that expects
/// a different scheme; the default is [`HmacSigner`].
pub trait Signer: Send + Sync {
    /// The signature header value for `payload` at `timestamp`
    /// (unix seconds), bound to the delivery `id` and `event`
    /// (empty when the call has no event).
    fn sign(
        &self,
        secret: &SigningSecret,
        timestamp: i64,
        id: &str,
        event: &str,
        payload: &[u8],
    ) -> String;

    /// The header the signature travels in.
    fn header_name(&self) -> &str {
        SIGNATURE_HEADER
    }
}

/// HMAC-SHA256 over the domain-separated, length-prefixed
/// timestamp, id, event, and payload, hex
/// encoded: the scheme the receive side of this package verifies
/// by default, so the two directions interoperate with no extra
/// configuration.
#[derive(Debug, Clone, Copy, Default)]
pub struct HmacSigner;

impl Signer for HmacSigner {
    fn sign(
        &self,
        secret: &SigningSecret,
        timestamp: i64,
        id: &str,
        event: &str,
        payload: &[u8],
    ) -> String {
        crate::scheme::sign_header(secret.as_bytes(), timestamp, id, event, payload)
    }
}
