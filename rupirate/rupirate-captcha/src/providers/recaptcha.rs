//! Google reCAPTCHA (v2 checkbox and v3 score) driver.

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
pub const VERIFY_URL: &str = "https://www.google.com/recaptcha/api/siteverify";

/// The reCAPTCHA driver. The browser widget submits
/// `g-recaptcha-response`; verification posts `secret`, `response`,
/// and optionally `remoteip` to Google's siteverify endpoint.
///
/// v3 answers carry `score` and `action`; v2 answers carry
/// neither. A policy that requires a score or an action therefore
/// fails v2 tokens closed instead of waving them through, so set
/// those policy fields only for v3 keys.
pub struct Recaptcha {
    core: DriverCore,
}

impl Recaptcha {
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

impl CaptchaProvider for Recaptcha {
    fn name(&self) -> &'static str {
        "recaptcha"
    }

    fn response_field(&self) -> &'static str {
        "g-recaptcha-response"
    }

    fn verify<'a>(
        &'a self,
        request: VerificationRequest,
        policy: &'a VerificationPolicy,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Verification, CaptchaError>> + Send + 'a>,
    > {
        Box::pin(async move {
            let extra = Vec::new();
            self.core
                .verify(self.name(), VERIFY_URL, &request, policy, extra)
                .await
        })
    }
}
