//! The configured captcha service: one entry point over the
//! provider drivers.

use std::sync::Arc;

use crate::config::CaptchaConfig;
use crate::error::CaptchaError;
use crate::providers::CaptchaProvider;
use crate::verification::{Verification, VerificationPolicy, VerificationRequest};

/// The captcha service an application verifies through.
///
/// Build it from configuration with [`Captcha::from_config`] (the
/// provider does this at boot and registers the result), or
/// directly around a driver with [`Captcha::new`]. The policy set
/// here applies to every verification; a per-call policy can be
/// layered with [`Captcha::verify_with_policy`].
#[derive(Clone)]
pub struct Captcha {
    provider: Arc<dyn CaptchaProvider>,
    policy: VerificationPolicy,
}

impl Captcha {
    /// A service around one provider driver, with no policy
    /// checks beyond the provider's own success.
    #[must_use]
    pub fn new(provider: Arc<dyn CaptchaProvider>) -> Self {
        Self {
            provider,
            policy: VerificationPolicy::default(),
        }
    }

    /// Build the service from configuration. Returns `Ok(None)`
    /// when no provider is configured, so an application can boot
    /// without captcha and fail closed only where it is used.
    ///
    /// # Errors
    ///
    /// [`CaptchaError::Configuration`] when a provider is named
    /// but the secret is missing, the name is unknown, or the
    /// provider's feature is not enabled. A half-configured
    /// captcha fails the boot instead of silently passing or
    /// silently rejecting every submission.
    pub fn from_config(config: &CaptchaConfig) -> Result<Option<Self>, CaptchaError> {
        let Some(provider) = config.provider()? else {
            return Ok(None);
        };
        Ok(Some(Self {
            provider,
            policy: config.policy()?,
        }))
    }

    /// Apply `policy` to every verification through this service.
    #[must_use]
    pub fn with_policy(mut self, policy: VerificationPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// The configured provider's name.
    #[must_use]
    pub fn provider_name(&self) -> &'static str {
        self.provider.name()
    }

    /// The form field the browser submits the token in. Render
    /// the widget so it fills this field, or read it yourself.
    #[must_use]
    pub fn response_field(&self) -> &'static str {
        self.provider.response_field()
    }

    /// Verify a submitted token under the service policy.
    ///
    /// # Errors
    ///
    /// [`CaptchaError`] on every failure path. Verification
    /// fails closed: unreachable provider, malformed answer, and
    /// policy mismatch all refuse the submission.
    pub async fn verify(&self, request: VerificationRequest) -> Result<Verification, CaptchaError> {
        self.provider.verify(request, &self.policy).await
    }

    /// Verify under a per-call policy instead of the service
    /// policy, for routes with a stricter action or score.
    ///
    /// # Errors
    ///
    /// [`CaptchaError`] on every failure path.
    pub async fn verify_with_policy(
        &self,
        request: VerificationRequest,
        policy: &VerificationPolicy,
    ) -> Result<Verification, CaptchaError> {
        self.provider.verify(request, policy).await
    }
}
