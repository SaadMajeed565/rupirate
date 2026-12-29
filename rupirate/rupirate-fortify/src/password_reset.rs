//! Password reset, on the framework's `Passwords` primitive.

use laravel::auth::{Authenticatable, Passwords};
use laravel::hash::Password;
use laravel::mail::Address;
use laravel::rate_limit::{self, Limit};

use crate::config::FortifyConfig;
use crate::error::FortifyError;
use crate::event::PasswordReset as PasswordResetEvent;
use crate::login::{pair_key, LoginAttempts};
use crate::password_policy::{normalize_email, PasswordPolicy};
use crate::two_factor::user_id_value;
use std::time::Duration;

/// The message every reset request answers with, whether or not the
/// email has an account.
pub const RESET_LINK_SENT: &str = "If that email has an account, we've sent it a reset link.";

/// Password reset requests and completions.
///
/// Token generation, hashed storage, single use, expiry, the resend
/// window, and logging other sessions out are the framework's
/// [`Passwords`]; fortify adds the per-address request throttle, the
/// password policy check before the token is consumed, and the
/// generic response that never reveals whether an account exists.
#[derive(Clone)]
pub struct PasswordReset {
    config: FortifyConfig,
}

impl PasswordReset {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: FortifyConfig) -> Self {
        Self { config }
    }

    /// Ask for a reset link. Always answers the same message.
    ///
    /// Requests are throttled per email and address on top of the
    /// framework's per-account resend window, so neither mailbox
    /// flooding nor account probing gets far. A throttled request
    /// answers the same generic message and sends nothing, rather
    /// than a refusal that would confirm the address is being
    /// targeted or exists.
    ///
    /// # Errors
    ///
    /// A framework error when the reset page is not marked, or the
    /// cache or mail queue fails. Never an error for an unknown
    /// email.
    pub async fn request<U: Authenticatable>(
        &self,
        passwords: &Passwords<U>,
        email: &str,
        ip: &str,
    ) -> laravel::Result<&'static str>
    where
        for<'a> &'a U: Into<Address>,
    {
        let normalized = email.trim().to_lowercase();
        // A malformed address gets the same answer and no mail.
        if normalize_email(&normalized).is_err() {
            return Ok(RESET_LINK_SENT);
        }
        let key = format!("fortify:reset:{}", pair_key(&normalized, ip));
        // Per email-and-address, and per email across addresses,
        // so rotating addresses cannot flood one mailbox. (No
        // user is resolved in this layer — the framework's
        // `Passwords` owns the account lookup and its resend
        // window — so the normalized email is the account key.)
        let account_key = format!("fortify:reset:{}", LoginAttempts::account_key(&normalized));
        let allowed = rate_limit::attempt(&key, Limit::per(5, Duration::from_secs(3600)))
            .await?
            .is_ok()
            && rate_limit::attempt(&account_key, Limit::per(5, Duration::from_secs(3600)))
                .await?
                .is_ok();
        if allowed {
            passwords.send_reset_link(&normalized).await?;
        }
        Ok(RESET_LINK_SENT)
    }

    /// Complete a reset with the token from the link.
    ///
    /// The new password is checked against the policy and its
    /// confirmation first, so a weak password never consumes the
    /// single-use token. The framework then verifies the token in
    /// constant time, stores the new hash, deletes the token, and
    /// logs the user's other sessions out. The caller decides
    /// whether to log the user in with the returned account; use
    /// the framework guard's `login(&user).with_two_factor()` so an
    /// enrolled account answers the framework challenge instead of
    /// logging straight in, and complete it through
    /// [`TwoFactorGate::challenge`](crate::TwoFactorGate::challenge)
    /// so the fail-closed toggle holds.
    ///
    /// # Errors
    ///
    /// [`FortifyError::InvalidInput`] when the new password breaks
    /// a rule, or the framework's generic invalid-token validation
    /// error, which is the same for an unknown email, a wrong
    /// token, and an expired token.
    pub async fn reset<U: Authenticatable>(
        &self,
        passwords: &Passwords<U>,
        email: &str,
        token: &str,
        new_password: &str,
        confirmation: &str,
    ) -> laravel::Result<U> {
        let normalized = email.trim().to_lowercase();
        PasswordPolicy::from_config(&self.config)
            .validate_confirmed(new_password, confirmation, Some(&normalized), None)
            .map_err(FortifyError::into_laravel)?;
        let user = passwords
            .reset(&normalized, token, &Password::from(new_password))
            .await?;
        let _ = laravel::event::dispatch(PasswordResetEvent {
            user_id: user_id_value(&user),
        })
        .await;
        Ok(user)
    }
}
