#![allow(dead_code)] // helpers serve the feature-gated drivers; a build with fewer drivers leaves some unused
//! The provider drivers: one class per provider, one inbound
//! API above them.
//!
//! Each driver owns exactly what differs between providers: how
//! the delivery is authenticated (HMAC signature, basic-auth
//! credentials, an SNS RSA signature) and how its payload maps
//! to an [`InboundEmail`]. Verification always runs before
//! parsing, an empty secret is refused at construction, and the
//! shared [`Limits`] bound every payload, body, and attachment,
//! so no driver is the lenient one.

use std::future::Future;
use std::pin::Pin;
#[cfg(any(feature = "mailgun", feature = "sendgrid", feature = "resend"))]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(any(feature = "postmark", feature = "resend"))]
use base64::Engine;
#[cfg(any(feature = "mailgun", feature = "resend"))]
use hmac::{Hmac, KeyInit, Mac};
#[cfg(any(feature = "mailgun", feature = "resend"))]
use sha2::Sha256;

#[cfg(any(
    feature = "mailgun",
    feature = "postmark",
    feature = "sendgrid",
    feature = "ses",
    feature = "resend"
))]
use crate::email::Attachment;
use crate::email::InboundEmail;
use crate::error::MailboxError;
use crate::request::{Limits, WebhookRequest};
#[cfg(any(feature = "postmark", feature = "sendgrid"))]
use crate::secret::constant_time_eq;
#[cfg(any(feature = "postmark", feature = "sendgrid"))]
use crate::secret::Secret;

#[cfg(feature = "mailgun")]
pub mod mailgun;
#[cfg(feature = "postmark")]
pub mod postmark;
#[cfg(feature = "resend")]
pub mod resend;
#[cfg(feature = "sendgrid")]
pub mod sendgrid;
#[cfg(feature = "ses")]
pub mod ses;

#[cfg(feature = "mailgun")]
pub use mailgun::Mailgun;
#[cfg(feature = "postmark")]
pub use postmark::Postmark;
#[cfg(feature = "resend")]
pub use resend::Resend;
#[cfg(feature = "sendgrid")]
pub use sendgrid::SendGrid;
#[cfg(feature = "ses")]
pub use ses::{CertFetcher, Ses};

pub(crate) type DriverFuture<'a> =
    Pin<Box<dyn Future<Output = Result<InboundEmail, MailboxError>> + Send + 'a>>;

/// What every provider driver provides: verify one delivery and
/// parse it into an [`InboundEmail`].
///
/// The trait is public so a custom provider can join the same
/// routing and deduplication. An implementation must verify
/// before it parses, refuse an empty secret at construction, and
/// enforce the [`Limits`] it is handed.
pub trait MailboxDriver: Send + Sync {
    /// The provider name: `mailgun`, `postmark`, `sendgrid`,
    /// `ses`, or `resend`.
    fn name(&self) -> &'static str;

    fn parse<'a>(&'a self, request: &'a WebhookRequest, limits: &'a Limits) -> DriverFuture<'a>;
}

/// HMAC-SHA256 over the given parts, compared in constant time
/// against a hex signature.
#[cfg(feature = "mailgun")]
pub(crate) fn verify_hmac_hex(key: &[u8], parts: &[&[u8]], signature_hex: &str) -> bool {
    let Some(signature) = decode_hex(signature_hex.trim()) else {
        return false;
    };
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    for part in parts {
        mac.update(part);
    }
    mac.verify_slice(&signature).is_ok()
}

/// HMAC-SHA256 over the given parts, compared in constant time
/// against a base64 signature.
#[cfg(feature = "resend")]
pub(crate) fn verify_hmac_base64(key: &[u8], parts: &[&[u8]], signature_b64: &str) -> bool {
    let Ok(signature) = base64::engine::general_purpose::STANDARD.decode(signature_b64.trim())
    else {
        return false;
    };
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    for part in parts {
        mac.update(part);
    }
    mac.verify_slice(&signature).is_ok()
}

#[cfg(feature = "mailgun")]
fn decode_hex(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(2) || bytes.len() > 256 {
        return None;
    }
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let text = std::str::from_utf8(pair).ok()?;
            u8::from_str_radix(text, 16).ok()
        })
        .collect()
}

/// Verify HTTP basic-auth credentials from the `Authorization`
/// header, in constant time. Postmark and SendGrid inbound
/// webhooks authenticate this way: the credentials live in the
/// webhook URL you configure at the provider, and the provider
/// sends them as basic auth on every delivery.
#[cfg(any(feature = "postmark", feature = "sendgrid"))]
pub(crate) fn verify_basic_auth(
    request: &WebhookRequest,
    username: &str,
    password: &Secret,
) -> Result<(), MailboxError> {
    let header = request
        .header("authorization")
        .ok_or(MailboxError::VerificationFailed)?;
    let encoded = header
        .strip_prefix("Basic ")
        .or_else(|| header.strip_prefix("basic "))
        .ok_or(MailboxError::VerificationFailed)?;
    if encoded.len() > 4096 {
        return Err(MailboxError::VerificationFailed);
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|_| MailboxError::VerificationFailed)?;
    let expected = format!("{username}:{}", password.expose());
    if constant_time_eq(&decoded, expected.as_bytes()) {
        Ok(())
    } else {
        Err(MailboxError::VerificationFailed)
    }
}

/// Refuse a timestamp outside the freshness window. A signed
/// delivery replayed later is refused even though the signature
/// is genuine; deduplication covers replays inside the window.
#[cfg(any(feature = "mailgun", feature = "sendgrid", feature = "resend"))]
pub(crate) fn check_freshness(
    timestamp_seconds: i64,
    tolerance_seconds: i64,
) -> Result<(), MailboxError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    if (i128::from(now) - i128::from(timestamp_seconds)).abs() > i128::from(tolerance_seconds) {
        return Err(MailboxError::VerificationFailed);
    }
    Ok(())
}

/// Decode a base64 attachment, enforcing the size limits before
/// and after decoding. The encoded length bounds the decoded
/// length, so an oversized attachment is refused without
/// allocating it first.
#[cfg(feature = "postmark")]
pub(crate) fn decode_attachment(
    filename: &str,
    content_type: &str,
    encoded: &str,
    limits: &Limits,
) -> Result<Attachment, MailboxError> {
    // Base64 expands by 4/3; refuse anything that cannot decode
    // within the cap before decoding it.
    if encoded.len() > limits.max_attachment_bytes.saturating_mul(4) / 3 + 1024 {
        return Err(MailboxError::TooLarge("attachment"));
    }
    let content = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|_| MailboxError::MalformedPayload("attachment is not base64"))?;
    if content.len() > limits.max_attachment_bytes {
        return Err(MailboxError::TooLarge("attachment"));
    }
    Ok(Attachment::new(filename, content_type, content))
}

/// Enforce body and attachment limits on a parsed email, the
/// last check before it reaches a handler.
#[cfg(any(
    feature = "mailgun",
    feature = "postmark",
    feature = "sendgrid",
    feature = "ses",
    feature = "resend"
))]
pub(crate) fn enforce_limits(email: &InboundEmail, limits: &Limits) -> Result<(), MailboxError> {
    limits.check_body(email.text_body.as_deref())?;
    limits.check_body(email.html_body.as_deref())?;
    limits.check_attachments(email.attachments.iter().map(Attachment::size))
}

/// Parse a JSON payload object, bounded by the payload cap the
/// mailbox already enforced.
#[cfg(any(feature = "postmark", feature = "ses", feature = "resend"))]
pub(crate) fn json_object(
    body: &[u8],
) -> Result<serde_json::Map<String, serde_json::Value>, MailboxError> {
    let value: serde_json::Value = serde_json::from_slice(body)
        .map_err(|_| MailboxError::MalformedPayload("payload is not json"))?;
    value
        .as_object()
        .cloned()
        .ok_or(MailboxError::MalformedPayload(
            "payload is not a json object",
        ))
}

#[cfg(any(feature = "postmark", feature = "ses", feature = "resend"))]
pub(crate) fn json_text<'a>(
    object: &'a serde_json::Map<String, serde_json::Value>,
    field: &str,
) -> Option<&'a str> {
    object.get(field).and_then(|value| value.as_str())
}

/// Read one ASN.1 TLV: returns (value bytes, remaining input).
/// Only the definite-length forms certificates and public keys
/// use. Shared by the SES certificate walk and the SendGrid
/// public-key conversion.
#[cfg(any(feature = "ses", feature = "sendgrid"))]
pub(crate) fn read_tlv(input: &[u8]) -> Option<(&[u8], &[u8])> {
    if input.len() < 2 {
        return None;
    }
    let mut index = 1;
    // Multi-byte tags do not occur in the fields walked here.
    if input[0] & 0x1f == 0x1f {
        return None;
    }
    let first_length = input[index];
    index += 1;
    let length = if first_length & 0x80 == 0 {
        usize::from(first_length)
    } else {
        let count = usize::from(first_length & 0x7f);
        if count == 0 || count > 4 || input.len() < index + count {
            return None;
        }
        let mut length = 0usize;
        for byte in &input[index..index + count] {
            length = (length << 8) | usize::from(*byte);
        }
        index += count;
        length
    };
    if input.len() < index + length {
        return None;
    }
    Some((&input[index..index + length], &input[index + length..]))
}
