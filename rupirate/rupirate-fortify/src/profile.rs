//! Updating the profile and the password.

use std::future::Future;

use laravel::auth::{Auth, Authenticatable};
use laravel::hash::Password;

use crate::config::FortifyConfig;
use crate::error::FortifyError;
use crate::event::PasswordUpdated;
use crate::password_confirmation::check_password_throttled;
use crate::password_policy::{normalize_email, normalize_name, PasswordPolicy};
use crate::two_factor::user_id_value;

/// A validated profile change, ready for the application to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedProfile {
    /// The normalized display name.
    pub name: String,
    /// The normalized email address.
    pub email: String,
    /// Whether the email changed, in which case the application
    /// must clear the verified timestamp and send a new
    /// verification link before the address counts as verified.
    pub email_changed: bool,
}

/// Profile and password updates for the logged-in user.
#[derive(Clone)]
pub struct Profile {
    config: FortifyConfig,
}

impl Profile {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: FortifyConfig) -> Self {
        Self { config }
    }

    /// Validate a profile change against the current values.
    ///
    /// # Errors
    ///
    /// [`FortifyError::InvalidInput`] naming the broken rule.
    pub fn prepare(
        &self,
        current_email: &str,
        name: &str,
        email: &str,
    ) -> Result<PreparedProfile, FortifyError> {
        let name = normalize_name(name)?;
        let email = normalize_email(email)?;
        Ok(PreparedProfile {
            email_changed: email != current_email.trim().to_lowercase(),
            name,
            email,
        })
    }

    /// Apply a profile change through the application's `update`
    /// closure.
    ///
    /// An email change is an account-recovery change: the route
    /// that calls this for an email change must sit behind the
    /// framework's `RequirePassword` middleware (see
    /// [`PasswordConfirmation::require_password`](crate::PasswordConfirmation::require_password)),
    /// and the application must clear the verified timestamp and
    /// send a new verification link when
    /// [`PreparedProfile::email_changed`] is set. Fortify cannot
    /// check the confirmation inside the handler any more — the
    /// framework owns that session state and exposes it only
    /// through the middleware — so a name-only route may stay
    /// unguarded, but an email-change route without the middleware
    /// is unprotected. When one handler serves both, guard the
    /// route: confirming for a name change too is the safe side.
    ///
    /// # Errors
    ///
    /// [`FortifyError::InvalidInput`] on a bad value, or the
    /// closure's error.
    pub async fn update<F, Fut>(
        &self,
        current_email: &str,
        name: &str,
        email: &str,
        update: F,
    ) -> laravel::Result<PreparedProfile>
    where
        F: FnOnce(PreparedProfile) -> Fut,
        Fut: Future<Output = laravel::Result<()>>,
    {
        let prepared = self
            .prepare(current_email, name, email)
            .map_err(FortifyError::into_laravel)?;
        update(prepared.clone()).await?;
        Ok(prepared)
    }

    /// Change the logged-in user's password.
    ///
    /// The current password is checked, the new one must satisfy
    /// the policy, match its confirmation, and differ from the
    /// current one. The framework guard stores the new hash, gives
    /// the current session a new ID, and stops every other session
    /// and remember cookie from working, so a stolen session does
    /// not survive the change.
    ///
    /// # Errors
    ///
    /// [`FortifyError::PasswordConfirmationFailed`] when the current
    /// password is wrong, [`FortifyError::InvalidInput`] when the
    /// new password breaks a rule, or a framework error.
    pub async fn update_password<U: Authenticatable>(
        &self,
        auth: &Auth<U>,
        current_password: &Password,
        new_password: &str,
        confirmation: &str,
        email: Option<&str>,
        name: Option<&str>,
    ) -> laravel::Result<()> {
        let user = auth
            .user()
            .await?
            .ok_or_else(|| FortifyError::PasswordConfirmationFailed.into_laravel())?;
        if !check_password_throttled(auth, &user_id_value(&user), current_password).await? {
            return Err(FortifyError::PasswordConfirmationFailed.into_laravel());
        }
        if new_password == current_password.as_str() {
            return Err(FortifyError::InvalidInput(
                "the new password must differ from the current password".to_owned(),
            )
            .into_laravel());
        }
        PasswordPolicy::from_config(&self.config)
            .validate_confirmed(new_password, confirmation, email, name)
            .map_err(FortifyError::into_laravel)?;
        auth.update_password(&Password::from(new_password)).await?;
        let _ = laravel::event::dispatch(PasswordUpdated {
            user_id: user_id_value(&user),
        })
        .await;
        Ok(())
    }
}
