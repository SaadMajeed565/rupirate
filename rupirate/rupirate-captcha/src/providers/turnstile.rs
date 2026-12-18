//! Cloudflare Turnstile driver.

use std::sync::Arc;
use std::time::Duration;

use crate::error::CaptchaError;
use crate::providers::{CaptchaProvider, DriverCore};
use crate::secret::SecretKey;
use crate::transport::CaptchaTransport;
use crate::verification::{Verification, VerificationPolicy, VerificationRequest};

/// The fixed verification endpoint. It is a constant, not a
/// setting, so no configuration can point the secret at another
/// address.
pub const VERIFY_URL: &str = "https://challenges.cloudflare.com/turnstile/v0/siteverify";

/// The Turnstile driver. The browser widget submits
/// `cf-turnstile-response`; verification posts `secret`,
/// `response`, optionally `remoteip`, and the request's
/// idempotency key when one is set.
///
/// Turnstile tokens are single-use and short-lived: a replayed or
/// expired token answers `timeout-or-duplicate`. Never retry a
/// verification with the same token unless the retry carries the
/// same idempotency key; ask the browser for a fresh token
/// instead.
pub struct Turnstile {
    core: DriverCore,
}

impl Turnstile {
    /// A driver with `secret` as the provider secret key,
    /// verifying through the framework HTTP client.
    ///
    /// # Errors
    ///
    /// [`CaptchaError::Configuration`] when the secret is empty,
    /// overlong, or malformed.
    pub fn new(secret: &str) -> Result<Self, CaptchaError> {
        Ok(Self {
            core: DriverCore::new(SecretKey::new(secret)?),
        })
    }

    /// Verify through a custom transport, such as
    /// [`CaptchaFake`](crate::CaptchaFake) in tests.
    #[must_use]
    pub fn with_transport(mut self, transport: Arc<dyn CaptchaTransport>) -> Self {
        self.core.transport = transport;
        self
    }

    /// Set the verification timeout. The default is five
    /// seconds; a provider that has not answered by then is
    /// unavailable and the submission is refused.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.core.timeout = timeout;
        self
    }
}

impl CaptchaProvider for Turnstile {
    fn name(&self) -> &'static str {
        "turnstile"
    }

    fn response_field(&self) -> &'static str {
        "cf-turnstile-response"
    }

    fn verify<'a>(
        &'a self,
        request: VerificationRequest,
        policy: &'a VerificationPolicy,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Verification, CaptchaError>> + Send + 'a>,
    > {
        Box::pin(async move {
            let extra = match request.idempotency_key_value() {
                Some(key) => vec![("idempotency_key".to_string(), key.to_string())],
                None => Vec::new(),
            };
            self.core
                .verify(self.name(), VERIFY_URL, &request, policy, extra)
                .await
        })
    }
}
