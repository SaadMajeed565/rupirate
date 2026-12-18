#![allow(dead_code)] // helpers serve the feature-gated drivers; a build with fewer drivers leaves some unused
//! The provider API key, wrapped so it cannot leak by accident.

use std::fmt;

use crate::error::NewsletterError;

/// A provider API key.
///
/// The wrapper exists so the key cannot leak through the usual
/// accidents: `Debug` prints a redaction, there is no `Display`,
/// and the value is only reachable through the crate-private
/// accessor the provider drivers use to build the request. Errors
/// never carry it.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

/// The longest API key this package accepts. Provider keys are
/// well under this; the cap refuses a pasted document at boot
/// instead of sending it to the provider on every request.
pub const MAX_API_KEY_BYTES: usize = 512;

impl ApiKey {
    /// Wrap an API key. Surrounding whitespace is trimmed.
    ///
    /// # Errors
    ///
    /// [`NewsletterError::Configuration`] when the key is empty,
    /// overlong, or carries whitespace or control characters (a
    /// key with a space in it is a paste error, and sending it
    /// would put a malformed credential on the wire).
    pub fn new(key: &str) -> Result<Self, NewsletterError> {
        let key = key.trim();
        if key.is_empty()
            || key.len() > MAX_API_KEY_BYTES
            || key.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(NewsletterError::Configuration(
                "api key is empty, overlong, or malformed",
            ));
        }
        Ok(Self(key.to_string()))
    }

    /// The raw key, for building the provider request only.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey([redacted])")
    }
}
