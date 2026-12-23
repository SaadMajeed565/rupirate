use std::sync::Arc;
#[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
use std::time::Duration;

use laravel::config::Section;

use crate::error::CaptchaError;
use crate::providers::CaptchaProvider;
use crate::verification::VerificationPolicy;

/// Configuration for the captcha package.
///
/// Read from the environment when the provider's `config` hook
/// runs. Applications override it in `src/config/` like any other
/// section. The secret is read here and handed to the driver at
/// boot; it is never logged, and the driver's `SecretKey` wrapper
/// keeps it out of `Debug` output.
#[derive(Clone, Section)]
pub struct CaptchaConfig {
    /// The provider driver: `recaptcha`, `turnstile`, or
    /// `hcaptcha`. Empty disables captcha: the application boots,
    /// and the rule and middleware fail closed where used.
    #[env("CAPTCHA_PROVIDER", default = "")]
    pub provider: String,

    /// The provider secret key. Required when a provider is set;
    /// a named provider with no secret fails the boot.
    #[env("CAPTCHA_SECRET", default = "")]
    pub secret: String,

    /// The public site key the widget is rendered with. Used by
    /// the hCaptcha driver to bind answers to the site key, and
    /// available to views that render the widget.
    #[env("CAPTCHA_SITE_KEY", default = "")]
    pub site_key: String,

    /// The hostname challenges must be solved on, such as
    /// `example.com`. Empty skips the hostname check; set it in
    /// production so a token solved on another site cannot pass.
    #[env("CAPTCHA_EXPECTED_HOSTNAME", default = "")]
    pub expected_hostname: String,

    /// The action name challenges must carry (reCAPTCHA v3 and
    /// Turnstile). Empty skips the action check.
    #[env("CAPTCHA_EXPECTED_ACTION", default = "")]
    pub expected_action: String,

    /// The minimum score as strict decimal text between `0` and
    /// `1`, such as `0.5` (reCAPTCHA v3, hCaptcha Enterprise).
    /// Empty skips the score check. A response with no score
    /// fails when this is set.
    #[env("CAPTCHA_MIN_SCORE", default = "")]
    pub min_score: String,

    /// Seconds to wait for the provider before refusing the
    /// submission as unavailable.
    #[env("CAPTCHA_TIMEOUT_SECONDS", default = 5)]
    pub timeout_seconds: u64,
}

impl CaptchaConfig {
    /// The configured provider driver, or `None` when captcha is
    /// disabled.
    ///
    /// # Errors
    ///
    /// [`CaptchaError::Configuration`] for an unknown provider
    /// name, a provider whose feature is not enabled, or a
    /// missing or malformed secret.
    pub fn provider(&self) -> Result<Option<Arc<dyn CaptchaProvider>>, CaptchaError> {
        let name = self.provider.trim().to_ascii_lowercase();
        if name.is_empty() {
            return Ok(None);
        }
        if self.secret.trim().is_empty() {
            return Err(CaptchaError::Configuration(
                "CAPTCHA_SECRET is required when CAPTCHA_PROVIDER is set",
            ));
        }
        #[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
        let timeout = Duration::from_secs(self.timeout_seconds.clamp(1, 60));
        #[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
        let provider: Arc<dyn CaptchaProvider> = match name.as_str() {
            #[cfg(feature = "recaptcha")]
            "recaptcha" => {
                Arc::new(crate::providers::Recaptcha::new(&self.secret)?.with_timeout(timeout))
            }
            #[cfg(feature = "turnstile")]
            "turnstile" => {
                Arc::new(crate::providers::Turnstile::new(&self.secret)?.with_timeout(timeout))
            }
            #[cfg(feature = "hcaptcha")]
            "hcaptcha" => {
                let driver = crate::providers::Hcaptcha::new(&self.secret)?.with_timeout(timeout);
                let driver = if self.site_key.trim().is_empty() {
                    driver
                } else {
                    driver.with_site_key(self.site_key.trim().to_string())
                };
                Arc::new(driver)
            }
            #[cfg(not(feature = "recaptcha"))]
            "recaptcha" => {
                return Err(CaptchaError::Configuration(
                    "the configured captcha provider feature is not enabled",
                ));
            }
            #[cfg(not(feature = "turnstile"))]
            "turnstile" => {
                return Err(CaptchaError::Configuration(
                    "the configured captcha provider feature is not enabled",
                ));
            }
            #[cfg(not(feature = "hcaptcha"))]
            "hcaptcha" => {
                return Err(CaptchaError::Configuration(
                    "the configured captcha provider feature is not enabled",
                ));
            }
            _ => {
                return Err(CaptchaError::Configuration(
                    "unknown CAPTCHA_PROVIDER: use recaptcha, turnstile, or hcaptcha",
                ));
            }
        };
        #[cfg(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha"))]
        return Ok(Some(provider));
        #[cfg(not(any(feature = "recaptcha", feature = "turnstile", feature = "hcaptcha")))]
        match name.as_str() {
            "recaptcha" | "turnstile" | "hcaptcha" => Err(CaptchaError::Configuration(
                "the configured captcha provider feature is not enabled",
            )),
            _ => Err(CaptchaError::Configuration(
                "unknown CAPTCHA_PROVIDER: use recaptcha, turnstile, or hcaptcha",
            )),
        }
    }

    /// The verification policy from configuration.
    ///
    /// # Errors
    ///
    /// [`CaptchaError::Configuration`] when `CAPTCHA_MIN_SCORE`
    /// is not strict decimal text between 0 and 1.
    pub fn policy(&self) -> Result<VerificationPolicy, CaptchaError> {
        let mut policy = VerificationPolicy::new();
        let hostname = self.expected_hostname.trim();
        if !hostname.is_empty() {
            policy = policy.hostname(hostname.to_string());
        }
        let action = self.expected_action.trim();
        if !action.is_empty() {
            policy = policy.action(action.to_string());
        }
        let score = self.min_score.trim();
        if !score.is_empty() {
            policy = policy.min_score_permille(parse_score_permille(score)?);
        }
        Ok(policy)
    }
}

/// Parse `0`, `0.5`, `1`, `1.0` style score text to permille,
/// exactly. Exponents, signs, and values above 1 are refused.
fn parse_score_permille(text: &str) -> Result<u16, CaptchaError> {
    let invalid = || CaptchaError::Configuration("CAPTCHA_MIN_SCORE must be between 0 and 1");
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (text, ""),
    };
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || (text.contains('.') && fraction.is_empty())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 3
    {
        return Err(invalid());
    }
    let whole: u32 = whole.parse().map_err(|_| invalid())?;
    let fraction_value: u32 = if fraction.is_empty() {
        0
    } else {
        let padded = format!("{fraction:0<3}");
        padded.parse().map_err(|_| invalid())?
    };
    // Checked: a large whole part (`4294968.0`) overflowed u32 here
    // (panic in debug, wrap past the >1000 check in release).
    let Some(permille) = whole
        .checked_mul(1000)
        .and_then(|whole| whole.checked_add(fraction_value))
    else {
        return Err(invalid());
    };
    if permille > 1000 {
        return Err(invalid());
    }
    Ok(permille as u16)
}
