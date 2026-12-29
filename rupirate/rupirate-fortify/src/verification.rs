//! Email verification, on the framework's `EmailVerification`
//! primitive.

use std::time::Duration;

use laravel::auth::{EmailVerification, MustVerifyEmail};
use laravel::mail::Address;
use laravel::rate_limit::{self, Limit};

use crate::config::FortifyConfig;
use crate::login::{pair_key, LoginAttempts};

/// The message every verification resend answers with.
pub const VERIFICATION_LINK_SENT: &str = "We've sent you a new verification link.";

/// Email verification resends and completion.
///
/// Signed expiring links, the address binding, and marking the
/// account verified are the framework's [`EmailVerification`];
/// fortify adds the resend throttle so a logged-in session cannot
/// flood a mailbox, including somebody else's after an email change.
#[derive(Clone)]
pub struct Verification {
    config: FortifyConfig,
}

impl Verification {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: FortifyConfig) -> Self {
        Self { config }
    }

    /// Send a fresh verification link to the logged-in user, at most
    /// five times an hour per account (and per account-and-address pair). A throttled
    /// resend answers the same message and sends nothing. A user who
    /// already verified gets the same message and no mail, as the
    /// framework does.
    ///
    /// # Errors
    ///
    /// A framework error when the verify page is not marked, or the
    /// cache or mail queue fails.
    pub async fn resend<U: MustVerifyEmail>(
        &self,
        verification: &EmailVerification<U>,
        user: &U,
        ip: &str,
    ) -> laravel::Result<&'static str>
    where
        for<'a> &'a U: Into<Address>,
    {
        let _ = &self.config;
        let key = format!(
            "fortify:verify:{}",
            pair_key(&user.email_for_verification().to_lowercase(), ip)
        );
        // Pair budget plus a per-account budget: rotating
        // addresses must not mint unlimited resends to one mailbox.
        let account_key = format!(
            "fortify:verify-account:{}",
            LoginAttempts::account_key(user.email_for_verification())
        );
        let pair_allowed = rate_limit::attempt(&key, Limit::per(5, Duration::from_secs(3600)))
            .await?
            .is_ok();
        let account_allowed =
            rate_limit::attempt(&account_key, Limit::per(5, Duration::from_secs(3600)))
                .await?
                .is_ok();
        let allowed = pair_allowed && account_allowed;
        if allowed {
            verification.send_link(user).await?;
        }
        Ok(VERIFICATION_LINK_SENT)
    }

    /// Complete verification from the link the request opened.
    /// Opening a link twice works, as the framework allows; a link
    /// for another account or a changed address is refused by the
    /// framework with a `403`.
    ///
    /// # Errors
    ///
    /// The framework's unauthenticated, invalid-signature, or
    /// invalid-link error.
    pub async fn verify<U: MustVerifyEmail>(
        &self,
        verification: &EmailVerification<U>,
    ) -> laravel::Result<U> {
        verification.verify().await
    }
}
