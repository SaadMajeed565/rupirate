//! The provider API key, wrapped so it cannot leak by accident.

use std::fmt;

use crate::error::GeoIpError;

/// A provider API key or license key.
///
/// `Debug` prints a redaction, there is no `Display`, and the value
/// is reachable only through the crate-private accessor the drivers
/// use to build a request. Errors never carry it, and the transport
/// redacts it from request URLs in logs.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

/// The longest key this package accepts.
pub const MAX_KEY_BYTES: usize = 512;

impl ApiKey {
    /// Wrap a key. Surrounding whitespace is trimmed.
    ///
    /// # Errors
    ///
    /// [`GeoIpError::InvalidConfiguration`] when the key is empty,
    /// overlong, or carries control characters or whitespace, which
    /// would corrupt the request it is placed into.
    pub fn new(key: &str) -> Result<Self, GeoIpError> {
        let key = key.trim();
        if key.is_empty()
            || key.len() > MAX_KEY_BYTES
            || key.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(GeoIpError::InvalidConfiguration(
                "API key is empty, overlong, or malformed".to_owned(),
            ));
        }
        Ok(Self(key.to_owned()))
    }

    #[cfg(any(
        feature = "ip-api",
        feature = "ipinfo",
        feature = "ipapi",
        feature = "maxmind"
    ))]
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }

    /// The key percent-encoded for a query value, so a key carrying
    /// `&`, `#`, or `=` cannot smuggle extra query parameters into
    /// the provider request.
    #[cfg(any(feature = "ip-api", feature = "ipapi", feature = "maxmind"))]
    pub(crate) fn expose_encoded(&self) -> String {
        let mut out = String::with_capacity(self.0.len());
        for byte in self.0.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                out.push(byte as char);
            } else {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
        out
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey([redacted])")
    }
}
