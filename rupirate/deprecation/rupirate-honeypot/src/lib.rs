//! Deprecated: use `rupirate-captcha` instead.
//!
//! Honeypot spam protection merged into
//! [`rupirate-captcha`](https://crates.io/crates/rupirate-captcha)
//! 0.2.0 as its self-hosted `honeypot` strategy, next to the
//! reCAPTCHA/Turnstile/hCaptcha drivers. This final 0.4.0 release
//! is a re-export shim over `rupirate_captcha::honeypot`; the types
//! are the survivor's own. `Fields` is now `HoneypotFields`, the
//! `RejectSpam` alias is gone, and `HoneypotServiceProvider` is a
//! deprecated alias of `CaptchaServiceProvider`.
//!
//! ```toml
//! # Before
//! rupirate-honeypot = "0.4"
//!
//! # After (honeypot only; drop default-features = false for the provider drivers too)
//! rupirate-captcha = { version = "0.2", default-features = false, features = ["honeypot"] }
//! ```
//!
//! Through the facade, `captcha_honeypot` replaces `honeypot`.

#[deprecated(
    since = "0.4.0",
    note = "rupirate-honeypot merged into rupirate-captcha 0.2.0 (honeypot feature); use rupirate_captcha::honeypot"
)]
pub use rupirate_captcha::honeypot::{
    protect_against_spam, validate_honeypot, BlankPageResponder, Honeypot, HoneypotConfig,
    HoneypotError, HoneypotFields, HoneypotRule, RedirectBackResponder, RejectSpamResponder,
    SpamDetectedEvent, SpamResponder,
};

#[deprecated(since = "0.4.0", note = "use rupirate_captcha::CaptchaServiceProvider")]
pub use rupirate_captcha::CaptchaServiceProvider as HoneypotServiceProvider;
