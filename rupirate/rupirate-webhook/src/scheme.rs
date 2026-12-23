//! The one signing scheme both directions share.
//!
//! The signed message is a domain separator
//! (`rupirate-webhook/v2`) followed by the timestamp, delivery id,
//! event (empty when the call has none), and raw payload bytes,
//! each prefixed with its length as a big-endian `u64`.
//! HMAC-SHA256, hex encoded, carried as `t=<unix seconds>,v1=<hex>`
//! in [`SIGNATURE_HEADER`]. Because the id and event are inside
//! the signature *with their lengths*, neither header can be
//! swapped or re-split on a captured delivery to defeat
//! deduplication or reroute processing, and the timestamp gives
//! receivers replay protection.
//!
//! This module is the single construction: the send side signs
//! with it and the receive side verifies with it, so the two
//! cannot drift. The length prefixes replace the old dotted
//! `<timestamp>.<id>.<event>.<payload>` construction, whose field
//! boundaries were ambiguous when an id or event contained a dot:
//! a captured delivery could be re-split into a different id and
//! event with identical signed bytes. Senders and receivers must
//! therefore upgrade together; signatures in the old construction
//! no longer verify.
//!
//! The framework has this primitive internally, but it is
//! `#[doc(hidden)]` in laravel-rust 0.4 (re-verified 2026-12-17)
//! (`laravel::crypt::hmac`), so it is not a public API to build
//! on. The package carries the same construction cashier uses:
//! the `hmac` and `sha2` crates, hex output, and
//! `Mac::verify_slice` for constant-time comparison.

#[cfg(any(feature = "send", feature = "receive"))]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(any(feature = "send", feature = "receive"))]
use hmac::{Hmac, KeyInit, Mac};
#[cfg(any(feature = "send", feature = "receive"))]
use sha2::Sha256;

#[cfg(feature = "receive")]
use crate::error::WebhookError;

/// The header that carries the signature, in the form
/// `t=<unix seconds>,v1=<hex hmac>`.
pub const SIGNATURE_HEADER: &str = "x-webhook-signature";
/// The header that carries the delivery id. Receivers deduplicate
/// on it; every retry of one call carries the same id.
pub const ID_HEADER: &str = "x-webhook-id";
/// The header that carries the event name, when the call has one.
pub const EVENT_HEADER: &str = "x-webhook-event";

/// The largest payload either direction handles by default, in
/// bytes.
pub const DEFAULT_MAX_PAYLOAD_BYTES: usize = 256 * 1024;
/// The hard payload cap for both directions, whatever the
/// configuration says. Unified at 1 MiB: the old sender already
/// capped at 1 MiB while the old receiver allowed 5 MiB, so no
/// payload this package's sender could produce was ever near the
/// receiver's cap; one cap stops the asymmetry being an accident.
/// Receivers that accepted 1-5 MiB payloads from other senders
/// must now refuse them.
pub const HARD_MAX_PAYLOAD_BYTES: usize = 1024 * 1024;

/// The longest event name accepted, in bytes.
pub const MAX_EVENT_BYTES: usize = 128;

/// Now, in unix seconds.
#[cfg(any(feature = "send", feature = "receive"))]
pub(crate) fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(any(feature = "send", feature = "receive"))]
fn mac(key: &[u8], parts: &[&[u8]]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts keys of any length");
    for part in parts {
        mac.update(part);
    }
    mac
}

/// The MAC of one delivery under the length-prefixed scheme.
/// One construction, used by signing and verification alike.
#[cfg(any(feature = "send", feature = "receive"))]
fn delivery_mac(
    key: &[u8],
    timestamp: &[u8],
    id: &str,
    event: &str,
    payload: &[u8],
) -> Hmac<Sha256> {
    let mut mac = mac(key, &[b"rupirate-webhook/v2"]);
    for part in [timestamp, id.as_bytes(), event.as_bytes(), payload] {
        mac.update(&(part.len() as u64).to_be_bytes());
        mac.update(part);
    }
    mac
}

/// The signature header value for `payload` at `timestamp` (unix
/// seconds), bound to the delivery `id` and `event` (empty when
/// the call has no event): `t=<timestamp>,v1=<hex hmac>`.
#[cfg(feature = "send")]
pub(crate) fn sign_header(
    secret: &[u8],
    timestamp: i64,
    id: &str,
    event: &str,
    payload: &[u8],
) -> String {
    let timestamp_text = timestamp.to_string();
    let signature: String = delivery_mac(secret, timestamp_text.as_bytes(), id, event, payload)
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("t={timestamp},v1={signature}")
}

/// Whether `candidate` (hex) is the signature of the delivery
/// under `secret`, compared in constant time. `timestamp_text` is
/// the timestamp exactly as it arrived in the header, so the
/// signed bytes are reconstructed byte for byte.
#[cfg(feature = "receive")]
pub(crate) fn verify(
    secret: &[u8],
    timestamp_text: &str,
    id: &str,
    event: &str,
    payload: &[u8],
    candidate: &str,
) -> bool {
    let Some(bytes) = decode_hex(candidate) else {
        return false;
    };
    delivery_mac(secret, timestamp_text.as_bytes(), id, event, payload)
        .verify_slice(&bytes)
        .is_ok()
}

/// Whether `candidate` (hex) is the HMAC of the raw payload alone
/// (the payload-only shape), compared in constant time.
#[cfg(feature = "receive")]
pub(crate) fn verify_payload_only(secret: &[u8], payload: &[u8], candidate: &str) -> bool {
    let Some(bytes) = decode_hex(candidate) else {
        return false;
    };
    mac(secret, &[payload]).verify_slice(&bytes).is_ok()
}

#[cfg(feature = "receive")]
fn decode_hex(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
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

/// Parse `t=<unix>,v1=<hex>[,v1=<hex>...]` strictly: exactly one
/// timestamp, one to four signatures, no unknown parts, no
/// whitespace games. Anything else is an invalid signature.
/// Returns the timestamp, its exact header text, and the
/// candidate signatures.
#[cfg(feature = "receive")]
pub(crate) fn parse_signature_header(
    header: &str,
) -> Result<(i64, String, Vec<String>), WebhookError> {
    let mut timestamp: Option<(i64, String)> = None;
    let mut candidates: Vec<String> = Vec::new();
    for part in header.split(',') {
        let (key, value) = part.split_once('=').ok_or(WebhookError::InvalidSignature)?;
        match key {
            "t" => {
                if timestamp.is_some()
                    || value.is_empty()
                    || value.len() > 12
                    || !value.bytes().all(|b| b.is_ascii_digit())
                {
                    return Err(WebhookError::InvalidSignature);
                }
                timestamp = Some((
                    value
                        .parse::<i64>()
                        .map_err(|_| WebhookError::InvalidSignature)?,
                    value.to_owned(),
                ));
            }
            "v1" => {
                if candidates.len() >= 4
                    || value.len() != 64
                    || !value.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return Err(WebhookError::InvalidSignature);
                }
                candidates.push(value.to_ascii_lowercase());
            }
            _ => return Err(WebhookError::InvalidSignature),
        }
    }
    match (timestamp, candidates.is_empty()) {
        (Some((timestamp, text)), false) => Ok((timestamp, text, candidates)),
        _ => Err(WebhookError::InvalidSignature),
    }
}

/// A usable header name: 1 to 128 letters, digits, or dashes.
#[cfg(any(feature = "send", feature = "receive"))]
pub(crate) fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The event-name rule both directions share: 1 to
/// [`MAX_EVENT_BYTES`] characters of letters, digits, dot,
/// underscore, dash, or colon (short dotted identifiers such as
/// `order.paid`).
#[cfg(any(feature = "send", feature = "receive"))]
pub(crate) fn valid_event_name(event: &str) -> bool {
    !event.is_empty()
        && event.len() <= MAX_EVENT_BYTES
        && event
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
}

/// The delivery-id rule: visible ASCII, at most 128 characters,
/// at least `min` characters. The minimum differs by direction
/// on purpose and is documented at each call site: the sender
/// requires 8 (matching its generated ids), while the receiver
/// keeps accepting 4 so deliveries from other senders with short
/// ids do not break.
#[cfg(any(feature = "send", feature = "receive"))]
pub(crate) fn valid_delivery_id(id: &str, min: usize) -> bool {
    id.len() >= min && id.len() <= 128 && id.chars().all(|c| c.is_ascii_graphic())
}
