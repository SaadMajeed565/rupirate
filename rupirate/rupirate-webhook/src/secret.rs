use std::fmt;

use crate::error::WebhookError;

/// The shortest signing secret this package accepts, in bytes.
/// Shorter secrets are guessable; failing closed beats signing with
/// a secret an attacker can brute-force offline from one capture.
pub const MIN_SECRET_BYTES: usize = 16;

/// The longest signing secret accepted, in bytes. A bound keeps a
/// pasted payload or key file from becoming a memory problem.
pub const MAX_SECRET_BYTES: usize = 512;

/// The most secrets accepted at once (current plus rotations).
pub const MAX_SECRETS: usize = 4;

/// One webhook signing secret, the same type on both sides: an
/// application that sends and receives passes one secret object to
/// both. `Debug` is redacted by hand and there is no accessor that
/// prints it, so it cannot leak through logs or error messages
/// built from this type.
#[derive(Clone, PartialEq, Eq)]
pub struct SigningSecret(String);

impl SigningSecret {
    /// Wrap a secret, refusing empty, whitespace-only, too short, or
    /// absurdly long values.
    pub fn new(secret: impl Into<String>) -> Result<Self, WebhookError> {
        let secret = secret.into();
        if secret.trim().is_empty() {
            return Err(WebhookError::invalid(
                "the signing secret is empty; an empty secret fails closed",
            ));
        }
        if secret.len() < MIN_SECRET_BYTES {
            return Err(WebhookError::invalid(format!(
                "the signing secret is shorter than {MIN_SECRET_BYTES} bytes"
            )));
        }
        if secret.len() > MAX_SECRET_BYTES {
            return Err(WebhookError::invalid(format!(
                "the signing secret is longer than {MAX_SECRET_BYTES} bytes"
            )));
        }
        if secret.chars().any(|c| c.is_control()) {
            return Err(WebhookError::invalid(
                "the signing secret contains control characters",
            ));
        }
        Ok(Self(secret))
    }

    #[cfg(any(feature = "send", feature = "receive"))]
    pub(crate) fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl fmt::Debug for SigningSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SigningSecret([redacted])")
    }
}

/// The secrets a receiver accepts: the current one plus previous
/// ones during rotation. A delivery verifies when any secret
/// matches, so senders can roll to a new secret without a flag
/// day. Remove the old secret once every sender has moved. The
/// send side signs with [`SigningSecrets::current`], so one
/// rotation set can configure both directions.
#[derive(Clone, Default)]
pub struct SigningSecrets {
    secrets: Vec<SigningSecret>,
}

impl SigningSecrets {
    pub fn new() -> Self {
        Self::default()
    }

    /// One secret, no rotation in progress.
    pub fn single(secret: SigningSecret) -> Self {
        Self {
            secrets: vec![secret],
        }
    }

    /// Add a secret (current first, then previous ones). At most
    /// [`MAX_SECRETS`] are kept; extras are refused so verification
    /// cost stays bounded.
    pub fn with(mut self, secret: SigningSecret) -> Result<Self, WebhookError> {
        if self.secrets.len() >= MAX_SECRETS {
            return Err(WebhookError::invalid(format!(
                "at most {MAX_SECRETS} signing secrets may be configured"
            )));
        }
        if !self.secrets.contains(&secret) {
            self.secrets.push(secret);
        }
        Ok(self)
    }

    /// The current secret (the first one added): the one the send
    /// side signs with. `None` when the set is empty.
    pub fn current(&self) -> Option<&SigningSecret> {
        self.secrets.first()
    }

    pub fn is_empty(&self) -> bool {
        self.secrets.is_empty()
    }

    pub fn len(&self) -> usize {
        self.secrets.len()
    }

    #[cfg(feature = "receive")]
    pub(crate) fn iter(&self) -> impl Iterator<Item = &SigningSecret> {
        self.secrets.iter()
    }
}

impl fmt::Debug for SigningSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SigningSecrets({} redacted)", self.secrets.len())
    }
}
