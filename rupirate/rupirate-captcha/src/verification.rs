//! What a successful verification returns, and the policy it was
//! checked against.

#[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
use crate::error::CaptchaError;

/// The longest token this package forwards to a provider.
/// Provider tokens are well under this; the cap refuses junk
/// before it costs a network round trip.
pub const MAX_TOKEN_BYTES: usize = 8192;

/// One verification attempt: the token the browser submitted, plus
/// the context the provider can check it against.
#[derive(Debug, Clone, Default)]
#[cfg_attr(
    not(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha")),
    allow(dead_code)
)]
pub struct VerificationRequest {
    token: String,
    remote_ip: Option<String>,
    idempotency_key: Option<String>,
}

impl VerificationRequest {
    /// A request carrying `token`, the value of the provider's
    /// response field (`g-recaptcha-response`,
    /// `cf-turnstile-response`, or `h-captcha-response`).
    #[must_use]
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            remote_ip: None,
            idempotency_key: None,
        }
    }

    /// The visitor's IP address, forwarded to the provider as
    /// `remoteip`. Pass the framework request's `ip()`, never a
    /// forwarded-for header you have not verified.
    #[must_use]
    pub fn remote_ip(mut self, ip: impl Into<String>) -> Self {
        self.remote_ip = Some(ip.into());
        self
    }

    /// An idempotency key for providers that support one
    /// (Turnstile). It makes a retried verification of the same
    /// token return the original answer instead of a
    /// duplicate-token rejection. Generate one UUID per
    /// verification attempt and reuse it only for that retry.
    /// Providers without support ignore it.
    #[must_use]
    pub fn idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.idempotency_key = Some(key.into());
        self
    }

    #[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
    pub(crate) fn token(&self) -> &str {
        &self.token
    }

    #[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
    pub(crate) fn remote_ip_value(&self) -> Option<&str> {
        self.remote_ip.as_deref()
    }

    #[cfg(feature = "turnstile")]
    pub(crate) fn idempotency_key_value(&self) -> Option<&str> {
        self.idempotency_key.as_deref()
    }

    /// Refuse junk tokens before any network call: empty,
    /// overlong, or carrying whitespace or control characters.
    #[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
    pub(crate) fn validate_token(&self) -> Result<(), CaptchaError> {
        let token = &self.token;
        if token.is_empty()
            || token.len() > MAX_TOKEN_BYTES
            || token.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(CaptchaError::InvalidToken);
        }
        Ok(())
    }
}

/// The checks applied to a provider's yes before it counts.
///
/// A provider success alone is not enough: a token solved on
/// another site, for another action, or with a bot-like score
/// must not pass. Set the fields your integration supports;
/// a required value the provider did not return is a mismatch,
/// never a pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VerificationPolicy {
    /// The hostname the challenge must have been solved on, for
    /// example `example.com`. Compared case-insensitively, exact
    /// match, trailing dot ignored.
    pub expected_hostname: Option<String>,
    /// The action name the challenge must carry (reCAPTCHA v3 and
    /// Turnstile). Compared exactly.
    pub expected_action: Option<String>,
    /// The minimum score, in permille: `500` means 0.5. Applies
    /// to scoring providers (reCAPTCHA v3, hCaptcha Enterprise).
    /// A response with no score fails a policy that sets this.
    pub min_score_permille: Option<u16>,
}

impl VerificationPolicy {
    /// No policy checks beyond the provider's own success.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Require the challenge to have been solved on `hostname`.
    #[must_use]
    pub fn hostname(mut self, hostname: impl Into<String>) -> Self {
        self.expected_hostname = Some(hostname.into());
        self
    }

    /// Require the challenge to carry action `action`.
    #[must_use]
    pub fn action(mut self, action: impl Into<String>) -> Self {
        self.expected_action = Some(action.into());
        self
    }

    /// Require a score of at least `permille` (0 to 1000).
    #[must_use]
    pub fn min_score_permille(mut self, permille: u16) -> Self {
        self.min_score_permille = Some(permille.min(1000));
        self
    }

    #[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
    pub(crate) fn check(&self, verification: &Verification) -> Result<(), CaptchaError> {
        if let Some(expected) = &self.expected_hostname {
            match &verification.hostname {
                Some(actual) if hostnames_match(actual, expected) => {}
                _ => return Err(CaptchaError::PolicyMismatch("hostname")),
            }
        }
        if let Some(expected) = &self.expected_action {
            match &verification.action {
                Some(actual) if actual == expected => {}
                _ => return Err(CaptchaError::PolicyMismatch("action")),
            }
        }
        if let Some(minimum) = self.min_score_permille {
            match verification.score_permille {
                Some(score) if score >= minimum => {}
                _ => return Err(CaptchaError::PolicyMismatch("score")),
            }
        }
        Ok(())
    }
}

#[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
fn hostnames_match(actual: &str, expected: &str) -> bool {
    let normalize = |host: &str| host.trim().trim_end_matches('.').to_ascii_lowercase();
    normalize(actual) == normalize(expected)
}

/// A successful verification: the provider said yes and the
/// policy checks passed. Failures are [`CaptchaError`], so
/// holding a `Verification` is proof the check passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verification {
    /// Which provider verified the token: `recaptcha`,
    /// `turnstile`, or `hcaptcha`.
    pub provider: &'static str,
    /// The hostname the challenge was solved on, when the
    /// provider reports one.
    pub hostname: Option<String>,
    /// The action name, when the provider reports one.
    pub action: Option<String>,
    /// The score in permille (0 to 1000), when the provider
    /// reports one.
    pub score_permille: Option<u16>,
    /// The provider's challenge timestamp text, when reported.
    /// Kept as the provider's own string; parse it with your
    /// time library if you need the instant.
    pub challenge_ts: Option<String>,
}
