//! The fail-closed gate in front of the framework's two-factor
//! authentication.
//!
//! Since 0.4.0 fortify owns no TOTP code, no secret storage, and no
//! recovery codes: Laravel Rust 0.7 provides all of it through
//! [`laravel::auth::TwoFactor`], the `two_factor` user field
//! (`Option<Encrypted<TwoFactorCredentials>>` on a model user), and
//! the automatic challenge in `Auth::attempt` /
//! `Auth::login(..).with_two_factor()`. What fortify keeps is the
//! part the framework does not have: the
//! [`two_factor_enabled`](crate::FortifyConfig::two_factor_enabled)
//! toggle that fails closed, and the fortify audit events.
//! [`TwoFactorGate`] is that thin wrapper; route enrollment and
//! challenge handlers through it instead of calling the framework
//! extractor directly, or the toggle does not hold.

use std::time::{SystemTime, UNIX_EPOCH};

use laravel::auth::{PendingTwoFactor, TwoFactor, TwoFactorAuthenticatable};
use laravel::hash::Password;

use crate::config::FortifyConfig;
use crate::error::FortifyError;
use crate::event::{LoginSucceeded, RecoveryCodeUsed, TwoFactorDisabled, TwoFactorEnabled};

/// The current Unix time in seconds.
#[must_use]
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// A user's ID in its JSON form, for events and cache keys.
#[must_use]
pub(crate) fn user_id_value<U: laravel::auth::Authenticatable>(user: &U) -> serde_json::Value {
    serde_json::to_value(user.auth_id()).unwrap_or(serde_json::Value::Null)
}

/// Fortify's gate over the framework's two-factor authentication:
/// the fail-closed toggle and the audit events, nothing else.
///
/// Enrollment, QR codes, secret storage, code verification, replay
/// refusal, recovery codes, the per-account code budget (five
/// attempts per minute), and the ten-minute challenge are the
/// framework's. The application marks a
/// `#[laravel::auth::page(two_factor_challenge)]` handler, gives
/// its user type the framework `two_factor` field, and protects
/// enrollment routes with the framework's `RequirePassword`
/// middleware (see
/// [`PasswordConfirmation::require_password`](crate::PasswordConfirmation::require_password)).
#[derive(Clone)]
pub struct TwoFactorGate {
    config: FortifyConfig,
}

impl TwoFactorGate {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: FortifyConfig) -> Self {
        Self { config }
    }

    /// Refuse when two-factor is turned off in configuration.
    ///
    /// # Errors
    ///
    /// [`FortifyError::TwoFactorDisabled`].
    pub fn ensure_enabled(&self) -> laravel::Result<()> {
        if self.config.two_factor_enabled {
            Ok(())
        } else {
            Err(FortifyError::TwoFactorDisabled.into_laravel())
        }
    }

    /// Start framework enrollment in the session. The pending setup
    /// (QR code and manual key) comes from
    /// [`pending`](Self::pending); nothing is stored on the user
    /// until [`confirm`](Self::confirm) succeeds.
    ///
    /// # Errors
    ///
    /// [`FortifyError::TwoFactorDisabled`] when two-factor is off,
    /// or the framework's error (guest, session, encryption).
    pub async fn enable<U: TwoFactorAuthenticatable>(
        &self,
        two_factor: &TwoFactor<U>,
    ) -> laravel::Result<()> {
        self.ensure_enabled()?;
        two_factor.enable().await
    }

    /// The pending framework setup to display, if enrollment was
    /// started and not yet confirmed or cancelled.
    ///
    /// # Errors
    ///
    /// The framework's error when the pending setup cannot be
    /// decrypted.
    pub fn pending<U: TwoFactorAuthenticatable>(
        &self,
        two_factor: &TwoFactor<U>,
    ) -> laravel::Result<Option<PendingTwoFactor>> {
        two_factor.pending()
    }

    /// Confirm enrollment with the first code from the user's
    /// authenticator. The framework stores the credentials (eight
    /// recovery codes, readable afterwards through
    /// `user.two_factor`) and expires other sessions; fortify
    /// dispatches its [`TwoFactorEnabled`] audit event for `user`,
    /// the logged-in account.
    ///
    /// # Errors
    ///
    /// [`FortifyError::TwoFactorDisabled`] when two-factor is off,
    /// or the framework's error (invalid code, throttled setup
    /// attempts, provider failure).
    pub async fn confirm<U: TwoFactorAuthenticatable>(
        &self,
        two_factor: &TwoFactor<U>,
        user: &U,
        code: &Password,
    ) -> laravel::Result<()> {
        self.ensure_enabled()?;
        two_factor.confirm(code).await?;
        let _ = laravel::event::dispatch(TwoFactorEnabled {
            user_id: user_id_value(user),
        })
        .await;
        Ok(())
    }

    /// Complete a challenged login with an authenticator or recovery
    /// code. The framework consumes the code, applies its
    /// per-account budget and replay refusal, and logs the user in
    /// (honoring remember-me); fortify dispatches
    /// [`LoginSucceeded`] with `two_factor: true`, and
    /// [`RecoveryCodeUsed`] when a recovery code was spent.
    ///
    /// # Errors
    ///
    /// [`FortifyError::TwoFactorDisabled`] when two-factor is off —
    /// the pending framework challenge is not completed, so the
    /// login stays refused rather than dropping the second factor —
    /// or the framework's error (no or expired challenge, invalid
    /// code, throttled attempts).
    pub async fn challenge<U: TwoFactorAuthenticatable>(
        &self,
        two_factor: &TwoFactor<U>,
        code: &Password,
    ) -> laravel::Result<U> {
        self.ensure_enabled()?;
        let before = two_factor
            .challenged_user()
            .await?
            .and_then(|user| user.two_factor().map(|c| c.recovery_codes().len()));
        let user = two_factor.challenge(code).await?;
        dispatch_recovery_spent(&user, before).await;
        let _ = laravel::event::dispatch(LoginSucceeded {
            user_id: user_id_value(&user),
            login: user.two_factor_account().to_owned(),
            two_factor: true,
        })
        .await;
        Ok(user)
    }

    /// Verify a code for `user` without a browser session, such as
    /// when issuing an API token. Same framework budget, replay
    /// refusal, and persistence as [`challenge`](Self::challenge);
    /// no session is logged in.
    ///
    /// # Errors
    ///
    /// [`FortifyError::TwoFactorDisabled`] when two-factor is off,
    /// or the framework's error (invalid code, no credentials,
    /// throttled attempts).
    pub async fn verify<U: TwoFactorAuthenticatable>(
        &self,
        two_factor: &TwoFactor<U>,
        user: &U,
        code: &Password,
    ) -> laravel::Result<U> {
        self.ensure_enabled()?;
        let before = user.two_factor().map(|c| c.recovery_codes().len());
        let updated = two_factor.verify(user, code).await?;
        dispatch_recovery_spent(&updated, before).await;
        Ok(updated)
    }

    /// Replace all recovery codes through the framework. The new
    /// codes are readable afterwards through `user.two_factor`;
    /// every old code stops working immediately.
    ///
    /// # Errors
    ///
    /// [`FortifyError::TwoFactorDisabled`] when two-factor is off,
    /// or the framework's error.
    pub async fn regenerate_recovery_codes<U: TwoFactorAuthenticatable>(
        &self,
        two_factor: &TwoFactor<U>,
    ) -> laravel::Result<()> {
        self.ensure_enabled()?;
        two_factor.regenerate_recovery_codes().await
    }

    /// Cancel pending setup, or remove the authenticator and sign
    /// out other devices, through the framework.
    ///
    /// Deliberately allowed while two-factor is turned off in
    /// configuration: it is the escape hatch that lets an enrolled
    /// user (behind a password confirmation, as the route must be)
    /// remove the second factor instead of being locked out until
    /// the toggle returns. Fortify dispatches
    /// [`TwoFactorDisabled`] when `user` actually had credentials.
    ///
    /// # Errors
    ///
    /// The framework's error (guest, session, provider failure).
    pub async fn disable<U: TwoFactorAuthenticatable>(
        &self,
        two_factor: &TwoFactor<U>,
        user: &U,
    ) -> laravel::Result<()> {
        let was_enabled = user.has_two_factor();
        two_factor.disable().await?;
        if was_enabled {
            let _ = laravel::event::dispatch(TwoFactorDisabled {
                user_id: user_id_value(user),
            })
            .await;
        }
        Ok(())
    }
}

/// Dispatch [`RecoveryCodeUsed`] when the recovery-code count
/// dropped across a framework code consumption.
async fn dispatch_recovery_spent<U: TwoFactorAuthenticatable>(user: &U, before: Option<usize>) {
    let remaining = user.two_factor().map(|c| c.recovery_codes().len());
    if let (Some(before), Some(remaining)) = (before, remaining) {
        if remaining < before {
            let _ = laravel::event::dispatch(RecoveryCodeUsed {
                user_id: user_id_value(user),
                remaining,
            })
            .await;
        }
    }
}
