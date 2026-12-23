//! The provider drivers: one class per provider, one verification
//! API above them.
//!
//! Each driver owns exactly what differs between providers: the
//! fixed endpoint, the form fields, the response field name the
//! browser submits, and the response shape. Everything else (fail
//! closed, policy checks, secret handling) is shared, so a driver
//! cannot accidentally be the lenient one.

#[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
use std::sync::Arc;
use std::time::Duration;

use crate::error::CaptchaError;
#[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
use crate::secret::SecretKey;
#[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
use crate::transport::{
    CaptchaTransport, FrameworkTransport, ProviderAnswer, ProviderCall, MAX_RESPONSE_BYTES,
};
use crate::verification::{Verification, VerificationPolicy, VerificationRequest};

#[cfg(feature = "hcaptcha")]
pub mod hcaptcha;
#[cfg(feature = "recaptcha")]
pub mod recaptcha;
#[cfg(feature = "turnstile")]
pub mod turnstile;

#[cfg(feature = "hcaptcha")]
pub use hcaptcha::Hcaptcha;
#[cfg(feature = "recaptcha")]
pub use recaptcha::Recaptcha;
#[cfg(feature = "turnstile")]
pub use turnstile::Turnstile;

/// The default verification timeout. A provider that has not
/// answered in five seconds is unavailable, and the submission is
/// refused rather than held open.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);

/// What every provider driver provides. Application code usually
/// holds the configured [`Captcha`](crate::Captcha) instead of a
/// driver directly; the trait is public so a custom provider can
/// join the same API.
pub trait CaptchaProvider: Send + Sync {
    /// The provider name: `recaptcha`, `turnstile`, or `hcaptcha`.
    fn name(&self) -> &'static str;

    /// The form field the browser submits the token in, such as
    /// `g-recaptcha-response`. The middleware reads this field.
    fn response_field(&self) -> &'static str;

    /// Verify one token against the provider and the policy.
    /// Fails closed on every error path.
    fn verify<'a>(
        &'a self,
        request: VerificationRequest,
        policy: &'a VerificationPolicy,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Verification, CaptchaError>> + Send + 'a>,
    >;
}

/// The shared driver state: secret, transport, timeout. Drivers
/// compose this instead of each reimplementing the call.
#[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
pub(crate) struct DriverCore {
    pub secret: SecretKey,
    pub transport: Arc<dyn CaptchaTransport>,
    pub timeout: Duration,
}

#[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
impl DriverCore {
    pub fn new(secret: SecretKey) -> Self {
        Self {
            secret,
            transport: Arc::new(FrameworkTransport::new()),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Run one verification: validate the token, send the form
    /// the driver built, parse the answer strictly, then apply
    /// the policy. `extra_fields` carries provider-specific form
    /// fields (hCaptcha's `sitekey`, Turnstile's
    /// `idempotency_key`).
    pub async fn verify(
        &self,
        provider: &'static str,
        url: &'static str,
        request: &VerificationRequest,
        policy: &VerificationPolicy,
        extra_fields: Vec<(String, String)>,
    ) -> Result<Verification, CaptchaError> {
        request.validate_token()?;
        let mut fields = vec![
            ("secret".to_string(), self.secret.expose().to_string()),
            ("response".to_string(), request.token().to_string()),
        ];
        if let Some(ip) = request.remote_ip_value() {
            fields.push(("remoteip".to_string(), ip.to_string()));
        }
        // Provider-specific fields (sitekey, idempotency key) are
        // forwarded verbatim: bound them like the token.
        for (_, value) in &extra_fields {
            if value.is_empty()
                || value.len() > 512
                || value.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                return Err(CaptchaError::InvalidToken);
            }
        }
        fields.extend(extra_fields);
        let answer = self
            .transport
            .send(ProviderCall {
                url,
                fields,
                timeout: self.timeout,
            })
            .await?;
        if answer.body.len() > MAX_RESPONSE_BYTES {
            return Err(CaptchaError::MalformedResponse);
        }
        let verification = parse_answer(provider, &answer)?;
        policy.check(&verification)?;
        Ok(verification)
    }
}

/// Parse a provider answer strictly. The documented shape is a
/// JSON object with a boolean `success`; anything else (a
/// non-200 status, non-JSON, a missing or non-boolean `success`,
/// a score outside 0 to 1) is malformed or unavailable, never a
/// pass. Provider error codes are capped and sanitized before
/// they can reach an error message or a log.
#[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
pub(crate) fn parse_answer(
    provider: &'static str,
    answer: &ProviderAnswer,
) -> Result<Verification, CaptchaError> {
    if answer.status != 200 {
        return Err(CaptchaError::Unavailable);
    }
    let value: serde_json::Value =
        serde_json::from_slice(&answer.body).map_err(|_| CaptchaError::MalformedResponse)?;
    let object = value.as_object().ok_or(CaptchaError::MalformedResponse)?;
    let success = object
        .get("success")
        .and_then(serde_json::Value::as_bool)
        .ok_or(CaptchaError::MalformedResponse)?;
    if !success {
        return Err(CaptchaError::Rejected {
            error_codes: sanitize_error_codes(object.get("error-codes")),
        });
    }
    let score_permille = match object.get("score") {
        None => None,
        Some(score) => {
            let score = score.as_f64().ok_or(CaptchaError::MalformedResponse)?;
            if !score.is_finite() || !(0.0..=1.0).contains(&score) {
                return Err(CaptchaError::MalformedResponse);
            }
            // Floor, never round: 0.4996 must not become 500 and pass
            // a 0.5 policy floor it is below.
            Some((score * 1000.0).floor() as u16)
        }
    };
    Ok(Verification {
        provider,
        hostname: bounded_string(object.get("hostname")),
        action: bounded_string(object.get("action")),
        score_permille,
        challenge_ts: bounded_string(object.get("challenge_ts")),
    })
}

#[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
fn bounded_string(value: Option<&serde_json::Value>) -> Option<String> {
    let text = value?.as_str()?;
    if text.is_empty() || text.len() > 255 || text.chars().any(char::is_control) {
        return None;
    }
    Some(text.to_string())
}

#[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
fn sanitize_error_codes(value: Option<&serde_json::Value>) -> Vec<String> {
    let Some(codes) = value.and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    codes
        .iter()
        .take(8)
        .filter_map(serde_json::Value::as_str)
        .map(|code| {
            code.chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .take(64)
                .collect::<String>()
        })
        .filter(|code| !code.is_empty())
        .collect()
}
