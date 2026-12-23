#![allow(dead_code)] // helpers serve the feature-gated drivers; a build with fewer drivers leaves some unused
//! Signing secrets and webhook credentials, wrapped so they
//! cannot leak by accident.

use std::fmt;

use crate::error::MailboxError;

/// A webhook signing secret or password.
///
/// `Debug` prints a redaction, there is no `Display`, and the
/// value is only reachable through the crate-private accessor the
/// drivers verify with. An empty secret is refused at
/// construction: verification fails closed, never unconfigured.
/// Secrets shorter than 8 bytes are refused too: a one-character
/// password is a guessable credential, not a secret.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

/// The longest secret this package accepts.
pub const MAX_SECRET_BYTES: usize = 1024;

impl Secret {
    /// Wrap a secret. Surrounding whitespace is trimmed.
    ///
    /// # Errors
    ///
    /// [`MailboxError::Configuration`] when the secret is empty,
    /// overlong, or carries control characters.
    pub fn new(secret: &str) -> Result<Self, MailboxError> {
        let secret = secret.trim();
        if secret.len() < 8
            || secret.len() > MAX_SECRET_BYTES
            || secret.chars().any(char::is_control)
        {
            return Err(MailboxError::Configuration(
                "webhook secret is too short, overlong, or malformed",
            ));
        }
        Ok(Self(secret.to_string()))
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }

    pub(crate) fn expose_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

/// Constant-time byte comparison for credentials and signatures.
/// Lengths are compared first; the content loop never exits
/// early.
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut difference = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        difference |= x ^ y;
    }
    difference == 0
}
