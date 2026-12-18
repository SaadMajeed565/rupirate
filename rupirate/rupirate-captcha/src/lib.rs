//! Captcha — form bot protection for Laravel Rust.
//!
//! The framework has no captcha or honeypot support at all. This
//! package is that layer, with one purpose — prove a form submission
//! is human — and two strategies that compose on the same form:
//!
//! - External providers: reCAPTCHA, Cloudflare Turnstile, and
//!   hCaptcha as feature-gated drivers (`recaptcha`, `turnstile`,
//!   `hcaptcha`, all on by default) behind one verification API.
//! - The self-hosted `honeypot` strategy (feature `honeypot`, opt-in
//!   so provider-only installs do not grow): a hidden trap field plus
//!   a signed timestamp, no external service involved.
//!
//! One concept per type: [`Captcha`] is the configured service you
//! verify through; [`Recaptcha`], [`Turnstile`], and [`Hcaptcha`] are
//! the provider drivers; [`VerificationPolicy`] is the hostname,
//! action, and score checks applied to a provider's yes;
//! [`CaptchaRule`] is the validation rule and [`verify_captcha`] the
//! middleware; [`CaptchaFake`] is the recording transport for tests.
//! The honeypot's types live under the `honeypot` module.
//!
//! Provider verification fails closed. A network error, a timeout, a
//! malformed provider response, and a policy mismatch all refuse the
//! submission. Endpoints are fixed constants, redirects are never
//! followed, responses are size-capped, and the secret key never
//! appears in errors, logs, or `Debug` output.

pub mod captcha;
pub mod config;
pub mod error;
#[cfg(feature = "honeypot")]
pub mod honeypot;
pub mod middleware;
pub mod provider;
pub mod providers;
pub mod rule;
pub mod secret;
pub mod transport;
pub mod verification;

pub use captcha::Captcha;
pub use config::CaptchaConfig;
pub use error::CaptchaError;
pub use middleware::verify_captcha;
pub use provider::CaptchaServiceProvider;
#[cfg(feature = "hcaptcha")]
pub use providers::Hcaptcha;
#[cfg(feature = "recaptcha")]
pub use providers::Recaptcha;
#[cfg(feature = "turnstile")]
pub use providers::Turnstile;
pub use providers::{CaptchaProvider, DEFAULT_TIMEOUT};
pub use rule::CaptchaRule;
pub use secret::SecretKey;
pub use transport::{
    CaptchaFake, CaptchaTransport, FrameworkTransport, ProviderAnswer, ProviderCall,
    MAX_RESPONSE_BYTES,
};
pub use verification::{Verification, VerificationPolicy, VerificationRequest, MAX_TOKEN_BYTES};
