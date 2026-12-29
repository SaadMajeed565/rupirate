//! Password confirmation, delegated to the framework.
//!
//! Since 0.4.0 fortify keeps no confirmation session state and no
//! confirmation middleware of its own: Laravel Rust 0.7 provides
//! [`Auth::confirm_password`] and the
//! [`RequirePassword`](laravel::auth::RequirePassword) middleware
//! (three hours by default, redirect to the
//! `#[laravel::auth::page(confirm_password)]` handler, `423` for
//! JSON clients). What fortify keeps is the part the framework
//! leaves to the application: a per-account failure budget shared
//! by every current-password check (confirmation and password
//! update), so a hijacked session cannot brute-force the password
//! online by alternating endpoints, plus the configured timeout
//! handed to the framework middleware.

use std::time::Duration;

use laravel::auth::{Auth, Authenticatable, RequirePassword};
use laravel::hash::Password;
use laravel::rate_limit::{self, Limit};
use sha2::{Digest, Sha256};

use crate::config::FortifyConfig;
use crate::error::FortifyError;
use crate::two_factor::user_id_value;

/// Password confirmation for sensitive actions: changing the
/// password or email, enrolling or disabling two-factor,
/// regenerating recovery codes, deleting the account.
///
/// Protect those routes with [`require_password`](Self::require_password)
/// (the framework middleware at the configured timeout) and call
/// [`confirm`](Self::confirm) from the confirmation form handler.
#[derive(Clone)]
pub struct PasswordConfirmation {
    config: FortifyConfig,
}

impl PasswordConfirmation {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: FortifyConfig) -> Self {
        Self { config }
    }

    /// The framework `RequirePassword` middleware at the configured
    /// [`confirmation_timeout_seconds`](FortifyConfig::confirmation_timeout_seconds).
    /// Attach it to sensitive routes behind the framework's
    /// `Authenticate` middleware:
    ///
    /// ```ignore
    /// route.post("/two-factor/disable", disable)
    ///     .middleware(fortify.password_confirmation().require_password());
    /// ```
    ///
    /// Guests go to the login page; a signed-in user whose
    /// confirmation is stale goes to the `confirm_password` page
    /// handler, or gets a `423` when the request expects JSON. The
    /// framework binds the confirmation to its session and clears
    /// it on login; there is no fortify session key any more.
    #[must_use]
    pub fn require_password(&self) -> RequirePassword {
        RequirePassword::within(laravel::time::SignedDuration::from_secs(
            i64::try_from(self.config.confirmation_timeout_seconds.clamp(1, 86_400))
                .unwrap_or(10_800),
        ))
    }

    /// Confirm the logged-in user's password through the framework
    /// guard, under fortify's per-account failure budget. The
    /// framework records the confirmation in its session state for
    /// [`require_password`](Self::require_password) to check.
    ///
    /// # Errors
    ///
    /// [`FortifyError::PasswordConfirmationFailed`] for a guest, a
    /// passwordless account, and a wrong password alike;
    /// [`FortifyError::TooManyAttempts`] when the shared
    /// current-password budget is spent; or a framework error.
    pub async fn confirm<U: Authenticatable>(
        &self,
        auth: &Auth<U>,
        password: &Password,
    ) -> laravel::Result<()> {
        let Some(user) = auth.user().await? else {
            return Err(FortifyError::PasswordConfirmationFailed.into_laravel());
        };
        // Past bcrypt's 72-byte ceiling a password cannot be the
        // account's (the policy refuses longer ones), and handing it
        // to the checker risks truncation comparison. It still
        // counts against the budget.
        let key = begin_password_check(&user_id_value(&user)).await?;
        if password.as_str().len() > 72 {
            return Err(FortifyError::PasswordConfirmationFailed.into_laravel());
        }
        match auth.confirm_password(password).await {
            Ok(()) => {
                let _ = rate_limit::clear(&key).await;
                Ok(())
            }
            Err(error) if error.status().as_u16() == 422 => {
                Err(FortifyError::PasswordConfirmationFailed.into_laravel())
            }
            Err(error) => Err(error),
        }
    }
}

/// Count one current-password check against the per-account budget
/// and return its key, so the caller can clear it on success. Each
/// try is counted before it is checked; the budget is shared by
/// password confirmation and password update.
///
/// # Errors
///
/// [`FortifyError::TooManyAttempts`] when the budget is spent, or a
/// framework error when the cache cannot be read (fail closed).
pub(crate) async fn begin_password_check(user_id: &serde_json::Value) -> laravel::Result<String> {
    let digest = Sha256::digest(user_id.to_string().as_bytes());
    let key = format!(
        "fortify:password-check:{}",
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    if let Err(too_many) = rate_limit::attempt(&key, Limit::per(5, Duration::from_secs(60))).await?
    {
        return Err(FortifyError::TooManyAttempts {
            retry_after_seconds: too_many.retry_after().as_secs().max(1),
        }
        .into_laravel());
    }
    Ok(key)
}

/// Check the logged-in user's password under the shared
/// per-account failure budget. A success clears the budget.
///
/// # Errors
///
/// [`FortifyError::TooManyAttempts`] when the budget is spent, or a
/// framework error when the cache cannot be read (fail closed).
pub(crate) async fn check_password_throttled<U: Authenticatable>(
    auth: &Auth<U>,
    user_id: &serde_json::Value,
    password: &Password,
) -> laravel::Result<bool> {
    let key = begin_password_check(user_id).await?;
    let ok = password.as_str().len() <= 72 && auth.check_password(password).await?;
    if ok {
        let _ = rate_limit::clear(&key).await;
    }
    Ok(ok)
}
