//! The provider secret key, wrapped so it cannot leak by accident.

use std::fmt;

use crate::error::CaptchaError;

/// A provider secret key.
///
/// The wrapper exists so the secret cannot leak through the usual
/// accidents: `Debug` prints a redaction, there is no `Display`,
/// and the value is only reachable through the crate-private
/// accessor the provider drivers use to build the verification
/// request. Errors never carry it.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretKey(String);

/// The longest secret this package accepts. Provider secrets are
/// well under this; the cap refuses a pasted document at boot
/// instead of sending it to the provider on every request.
pub const MAX_SECRET_BYTES: usize = 512;

impl SecretKey {
    /// Wrap a secret key. Surrounding whitespace is trimmed.
    ///
    /// # Errors
    ///
    /// [`CaptchaError::Configuration`] when the secret is empty,
    /// overlong, or carries control characters.
    pub fn new(secret: &str) -> Result<Self, CaptchaError> {
        let secret = secret.trim();
        if secret.is_empty()
            || secret.len() > MAX_SECRET_BYTES
            || secret.chars().any(char::is_control)
        {
            return Err(CaptchaError::Configuration(
                "secret key is empty, overlong, or malformed",
            ));
        }
        Ok(Self(secret.to_string()))
    }

    /// The raw secret, for building the provider request only.
    #[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey([redacted])")
    }
}
