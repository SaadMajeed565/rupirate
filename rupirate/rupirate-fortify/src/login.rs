//! Logging in, with throttling and the two-factor challenge.

use std::future::Future;
use std::time::Duration;

use laravel::auth::{Auth, Authenticatable};
use laravel::hash::Password;
use laravel::rate_limit::{self, Limit};
use laravel::session::Session;
use sha2::{Digest, Sha256};

use crate::config::FortifyConfig;
use crate::error::FortifyError;
use crate::event::{LoginFailed, LoginSucceeded};
use crate::two_factor::{now, user_id_value, StoredTwoFactor, TwoFactor};

/// The session key a pending two-factor login is stored under.
pub const PENDING_TWO_FACTOR_KEY: &str = "fortify.two_factor_pending";

/// What the session remembers between the password step and the
/// two-factor step. It holds no credential: the password was already
/// checked, the session is not logged in yet, and the pending state
/// expires quickly with a small attempt budget.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PendingTwoFactor {
    /// The user who passed the password step, in JSON form.
    pub user_id: serde_json::Value,
    /// The login as typed, normalized, for the audit trail.
    pub login: String,
    /// Whether the completed login should set a remember cookie.
    pub remember: bool,
    /// When the pending login stops being valid, Unix seconds.
    pub expires_at: u64,
    /// Challenge attempts left before the pending login is destroyed.
    pub attempts_left: u32,
}

/// The result of a password login attempt.
#[derive(Debug)]
pub enum LoginOutcome<U> {
    /// Logged in. The session has a new ID, as the framework guard
    /// regenerates it on login.
    Authenticated(U),
    /// The password was right and the account has confirmed
    /// two-factor authentication. Nobody is logged in yet; complete
    /// the challenge with
    /// [`Authentication::complete_two_factor`].
    TwoFactorRequired {
        /// The user who must answer the challenge.
        user: U,
    },
}

/// Login throttling: failed attempts per login and address.
///
/// Counts live in the framework's rate limiter, so they are shared
/// across servers through the cache store. The key is a hash of the
/// normalized login and the client address, so the cache holds no
/// email addresses, and the limit applies identically to logins that
/// exist and logins that do not.
#[derive(Clone)]
pub struct LoginAttempts {
    config: FortifyConfig,
}

impl LoginAttempts {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: FortifyConfig) -> Self {
        Self { config }
    }

    /// The throttle key for a login from an address. Hashed, so the
    /// cache never stores the login itself.
    #[must_use]
    pub fn key(login: &str, ip: &str) -> String {
        let normalized = login.trim().to_lowercase();
        let digest = Sha256::digest(format!("{normalized}|{ip}").as_bytes());
        format!(
            "fortify:login:{}",
            digest
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    }

    fn limit(&self) -> Limit {
        Limit::per(
            self.config.login_max_attempts,
            Duration::from_secs(self.config.login_decay_seconds),
        )
    }

    /// Refuse when this login and address have failed too often.
    ///
    /// # Errors
    ///
    /// [`FortifyError::TooManyAttempts`] with the wait, or a
    /// framework error when the cache cannot be read. A cache
    /// failure fails the login closed rather than letting attempts
    /// through uncounted.
    pub async fn ensure_allowed(&self, login: &str, ip: &str) -> laravel::Result<()> {
        match rate_limit::check(&Self::key(login, ip), self.limit()).await? {
            Ok(_) => Ok(()),
            Err(too_many) => Err(FortifyError::TooManyAttempts {
                retry_after_seconds: too_many.retry_after().as_secs().max(1),
            }
            .into_laravel()),
        }
    }

    /// Count one failed attempt.
    ///
    /// # Errors
    ///
    /// A framework error when the cache cannot be written.
    pub async fn record_failure(&self, login: &str, ip: &str) -> laravel::Result<()> {
        rate_limit::hit(&Self::key(login, ip), self.limit()).await
    }

    /// Forget a login's failures after a successful login.
    ///
    /// # Errors
    ///
    /// A framework error when the cache cannot be written.
    pub async fn clear(&self, login: &str, ip: &str) -> laravel::Result<()> {
        rate_limit::clear(&Self::key(login, ip)).await
    }
}

/// Logging in and out, and completing the two-factor challenge.
///
/// Credential checking, session regeneration, remember cookies, and
/// the timing-equalized failure path are the framework guard's;
/// fortify adds the throttle, the generic refusal, the audit events,
/// and the second factor in front of the actual login.
#[derive(Clone)]
pub struct Authentication {
    config: FortifyConfig,
}

impl Authentication {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: FortifyConfig) -> Self {
        Self { config }
    }

    /// The throttle this authentication runs under.
    #[must_use]
    pub fn attempts(&self) -> LoginAttempts {
        LoginAttempts::new(self.config.clone())
    }

    /// Attempt a login.
    ///
    /// The throttle is checked first and counts failures only, so a
    /// correct password after a few typos still works and a
    /// credential-stuffing run is refused before bcrypt spends time
    /// on it. `two_factor` loads the account's stored enrollment, if
    /// any; when it is confirmed, nobody is logged in yet and the
    /// outcome is [`LoginOutcome::TwoFactorRequired`]. When
    /// two-factor is disabled in configuration but the account has a
    /// confirmed enrollment, the login is refused outright: flipping
    /// a config value must never silently drop the second factor.
    ///
    /// # Errors
    ///
    /// [`FortifyError::TooManyAttempts`] when throttled,
    /// [`FortifyError::InvalidCredentials`] for an unknown login, a
    /// wrong password, and a passwordless account alike, or a
    /// framework error from the guard, cache, or session.
    #[allow(clippy::too_many_arguments)]
    pub async fn attempt<U, F, Fut>(
        &self,
        auth: &Auth<U>,
        session: &Session,
        login: &str,
        password: &Password,
        ip: &str,
        remember: bool,
        two_factor: F,
    ) -> laravel::Result<LoginOutcome<U>>
    where
        U: Authenticatable,
        F: FnOnce(&U) -> Fut,
        Fut: Future<Output = laravel::Result<Option<StoredTwoFactor>>>,
    {
        let normalized = login.trim().to_lowercase();
        let attempts = self.attempts();
        if let Err(error) = attempts.ensure_allowed(&normalized, ip).await {
            let _ = laravel::event::dispatch(LoginFailed {
                login: normalized,
                throttled: true,
            })
            .await;
            return Err(error);
        }

        let user = match auth.validate(&normalized, password).await? {
            Some(user) => user,
            None => {
                attempts.record_failure(&normalized, ip).await?;
                let _ = laravel::event::dispatch(LoginFailed {
                    login: normalized,
                    throttled: false,
                })
                .await;
                return Err(FortifyError::InvalidCredentials.into_laravel());
            }
        };

        if let Some(stored) = two_factor(&user).await?.filter(|s| s.confirmed) {
            let _ = stored;
            if !self.config.two_factor_enabled {
                return Err(FortifyError::TwoFactorDisabled.into_laravel());
            }
            session.put(
                PENDING_TWO_FACTOR_KEY,
                PendingTwoFactor {
                    user_id: user_id_value(&user),
                    login: normalized,
                    remember,
                    expires_at: now() + self.config.two_factor_challenge_seconds,
                    attempts_left: self.config.two_factor_max_attempts,
                },
            );
            return Ok(LoginOutcome::TwoFactorRequired { user });
        }

        attempts.clear(&normalized, ip).await?;
        auth.login(&user).remember(remember).await?;
        let _ = laravel::event::dispatch(LoginSucceeded {
            user_id: user_id_value(&user),
            login: normalized,
            two_factor: false,
        })
        .await;
        Ok(LoginOutcome::Authenticated(user))
    }

    /// The pending two-factor login in this session, if it is still
    /// valid. An expired or exhausted pending login is destroyed and
    /// reported as absent.
    #[must_use]
    pub fn pending(&self, session: &Session) -> Option<PendingTwoFactor> {
        let pending: PendingTwoFactor = session.get(PENDING_TWO_FACTOR_KEY)?;
        if pending.expires_at < now() || pending.attempts_left == 0 {
            session.forget(PENDING_TWO_FACTOR_KEY);
            return None;
        }
        Some(pending)
    }

    /// Complete a two-factor challenge with a TOTP code or a
    /// recovery code, and log the user in.
    ///
    /// `user` must be the account the pending login names, loaded by
    /// the application; offering a different account is refused and
    /// counts as a failed attempt. On success the returned stored
    /// form, with the spent recovery code removed or the new replay
    /// counter recorded, is the application's to persist. Persist it
    /// before responding; if persisting fails, log the user back out
    /// rather than leaving a spent code spendable.
    ///
    /// # Errors
    ///
    /// [`FortifyError::ChallengeExpired`] when nothing is pending,
    /// [`FortifyError::InvalidTwoFactorCode`] on a wrong code or a
    /// mismatched account, or a framework error from the guard or
    /// decryption.
    pub async fn complete_two_factor<U: Authenticatable>(
        &self,
        auth: &Auth<U>,
        session: &Session,
        user: &U,
        stored: &StoredTwoFactor,
        code: &str,
    ) -> laravel::Result<StoredTwoFactor> {
        let Some(mut pending) = self.pending(session) else {
            return Err(FortifyError::ChallengeExpired.into_laravel());
        };
        let two_factor = TwoFactor::new(self.config.clone());

        let verified = if user_id_value(user) != pending.user_id {
            Err(FortifyError::InvalidTwoFactorCode.into_laravel())
        } else if code.trim().len() == 6 && code.trim().bytes().all(|b| b.is_ascii_digit()) {
            two_factor.verify_totp(stored, code, now()).map(|counter| {
                let mut updated = stored.clone();
                updated.last_counter = Some(counter);
                updated
            })
        } else {
            two_factor.spend_recovery_code(user, stored, code).await
        };

        let updated = match verified {
            Ok(updated) => updated,
            Err(error) => {
                let login = pending.login.clone();
                pending.attempts_left = pending.attempts_left.saturating_sub(1);
                if pending.attempts_left == 0 {
                    session.forget(PENDING_TWO_FACTOR_KEY);
                } else {
                    session.put(PENDING_TWO_FACTOR_KEY, pending);
                }
                let _ = laravel::event::dispatch(LoginFailed {
                    login,
                    throttled: false,
                })
                .await;
                return Err(error);
            }
        };

        let login = pending.login.clone();
        let remember = pending.remember;
        session.forget(PENDING_TWO_FACTOR_KEY);
        // The guard regenerates the session ID here, so the
        // pre-login session that held the pending state cannot be
        // fixated into the logged-in session.
        auth.login(user).remember(remember).await?;
        let _ = laravel::event::dispatch(LoginSucceeded {
            user_id: user_id_value(user),
            login,
            two_factor: true,
        })
        .await;
        Ok(updated)
    }

    /// Abandon a pending two-factor login without logging in.
    pub fn cancel_two_factor(&self, session: &Session) {
        session.forget(PENDING_TWO_FACTOR_KEY);
    }

    /// Log the current user out through the framework guard, which
    /// invalidates the session and rotates the remember token, and
    /// drop any pending challenge with it.
    ///
    /// # Errors
    ///
    /// A framework error from the guard.
    pub async fn logout<U: Authenticatable>(
        &self,
        auth: &Auth<U>,
        session: &Session,
    ) -> laravel::Result<()> {
        session.forget(PENDING_TWO_FACTOR_KEY);
        auth.logout().await
    }
}
