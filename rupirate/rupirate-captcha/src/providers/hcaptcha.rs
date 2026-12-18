//! hCaptcha driver.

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
pub const VERIFY_URL: &str = "https://api.hcaptcha.com/siteverify";

/// The hCaptcha driver. The browser widget submits
/// `h-captcha-response`; verification posts `secret`, `response`,
/// optionally `remoteip`, and the site key when one is set with
/// [`Hcaptcha::with_site_key`].
///
/// Sending the site key binds the answer to that site key, which
/// is the check that stops a token solved under a different site
/// key of the same account from passing here. Enterprise answers
/// may carry a `score`; a policy minimum applies to it.
pub struct Hcaptcha {
    core: DriverCore,
    site_key: Option<String>,
}

impl Hcaptcha {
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
            site_key: None,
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

    /// Bind verification to `site_key`, the public key the widget
    /// was rendered with. Recommended whenever the account holds
    /// more than one site key.
    #[must_use]
    pub fn with_site_key(mut self, site_key: impl Into<String>) -> Self {
        self.site_key = Some(site_key.into());
        self
    }
}

impl CaptchaProvider for Hcaptcha {
    fn name(&self) -> &'static str {
        "hcaptcha"
    }

    fn response_field(&self) -> &'static str {
        "h-captcha-response"
    }

    fn verify<'a>(
        &'a self,
        request: VerificationRequest,
        policy: &'a VerificationPolicy,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Verification, CaptchaError>> + Send + 'a>,
    > {
        Box::pin(async move {
            let extra = match &self.site_key {
                Some(key) => vec![("sitekey".to_string(), key.clone())],
                None => Vec::new(),
            };
            self.core
                .verify(self.name(), VERIFY_URL, &request, policy, extra)
                .await
        })
    }
}
