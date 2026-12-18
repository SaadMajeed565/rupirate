//! Base64url without padding, the encoding every WebAuthn JSON field
//! uses. Decoding is strict: the standard-alphabet characters `+` and
//! `/`, padding, whitespace, and non-canonical trailing bits are all
//! refused, so one byte string has exactly one accepted spelling.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

pub(crate) fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Decode at most `max_bytes` of base64url. The length cap is checked
/// on the encoded text first, so a hostile megabyte field is refused
/// before any allocation proportional to it.
pub(crate) fn decode(text: &str, max_bytes: usize) -> Option<Vec<u8>> {
    if text.is_empty() || text.len() > max_bytes.saturating_mul(4).div_ceil(3) + 4 {
        return None;
    }
    if !text
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    // A base64 length of 1 mod 4 can never be canonical.
    if text.len() % 4 == 1 {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
    if bytes.len() > max_bytes {
        return None;
    }
    // Re-encoding must reproduce the input exactly. This refuses
    // spellings with non-zero unused trailing bits.
    if encode(&bytes) != text {
        return None;
    }
    Some(bytes)
}
