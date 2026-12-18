//! Captcha as a framework validation rule.

use laravel::validation::{Field, RuleError, ValidationRule};

use crate::captcha::Captcha;
use crate::verification::{VerificationPolicy, VerificationRequest};

/// A validation rule that requires a field to carry a token the
/// configured provider verifies.
///
/// Attach it to the provider's response field in a validated
/// request. The field name differs per provider
/// (`g-recaptcha-response`, `cf-turnstile-response`,
/// `h-captcha-response`); name the struct field after it:
///
/// ```ignore
/// use laravel::validation::Validate;
/// use rupirate::captcha::CaptchaRule;
///
/// #[derive(serde::Deserialize, Validate)]
/// #[validate(anyone)]
/// struct Signup {
///     #[validate(required)]
///     email: String,
///     #[serde(rename = "cf-turnstile-response")]
///     #[validate(required, CaptchaRule::new())]
///     captcha: String,
/// }
/// ```
///
/// The rule fails closed: no configured provider, an unreachable
/// provider, a malformed answer, and a policy mismatch all fail
/// validation with one generic message that reveals nothing about
/// which check caught the submission. Tokens are single-use, so
/// a form that fails other validation needs a fresh token on
/// resubmission; the widget issues one when it re-renders.
#[derive(Debug, Clone, Default)]
pub struct CaptchaRule {
    policy: Option<VerificationPolicy>,
}

impl CaptchaRule {
    /// A rule under the configured service policy.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A rule under a per-route policy, for example a stricter
    /// action or score on the signup form than elsewhere.
    #[must_use]
    pub fn with_policy(policy: VerificationPolicy) -> Self {
        Self {
            policy: Some(policy),
        }
    }
}

impl ValidationRule for CaptchaRule {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let reject = || field.reject("The captcha verification failed. Please try again.");
        let Some(token) = field.value.and_then(|value| value.as_str()) else {
            return Err(reject());
        };
        let Ok(captcha) = laravel::resolve::<Captcha>().await else {
            return Err(reject());
        };
        let request = VerificationRequest::new(token.to_owned());
        let result = match &self.policy {
            Some(policy) => captcha.verify_with_policy(request, policy).await,
            None => captcha.verify(request).await,
        };
        match result {
            Ok(_) => Ok(()),
            Err(_) => Err(reject()),
        }
    }
}
