//! Logging in, with throttling and the two-factor challenge.

use std::future::Future;
use std::net::IpAddr;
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

/// Login throttling: failed attempts per login-and-address pair,
/// plus two wider budgets against distributed credential
/// stuffing — per login across every address, and per address
/// across every login — at higher limits, so rotating addresses
/// (or logins) does not mint a fresh budget each time.
///
/// Counts live in the framework's rate limiter, so they are shared
/// across servers through the cache store. The keys are hashes of
/// the normalized login and the client address, so the cache holds
/// no email addresses, and the limits apply identically to logins
/// that exist and logins that do not.
#[derive(Clone)]
pub struct LoginAttempts {
    config: FortifyConfig,
}

/// Normalize a client address for throttle keying, matching
/// Laravel Rust 0.5 rate-limit semantics: IPv6 addresses key by
/// their /64 network (rotating host bits inside one /64 must not
/// mint a fresh budget), IPv4-mapped IPv6 keys as its IPv4 form,
/// IPv4 keys per address. Brackets and zone ids are stripped and
/// spelling/case differences collapse. Unparseable input keys by
/// its trimmed lowercase form — pass `request.ip()` /
/// `request.ip_network()`, never a forwarded-for header value.
fn normalize_ip_for_throttle(ip: &str) -> String {
    let raw = ip.trim();
    let raw = raw
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw);
    let raw = raw.split('%').next().unwrap_or(raw);
    match raw.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => v4.to_string(),
        Ok(IpAddr::V6(v6)) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => {
                let s = v6.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        },
        Err(_) => raw.to_lowercase(),
    }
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
        let digest =
            Sha256::digest(format!("{normalized}|{}", normalize_ip_for_throttle(ip)).as_bytes());
        format!(
            "fortify:login:{}",
            digest
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    }

    fn limit(&self) -> Limit {
        // Clamped at the use site too: a directly constructed
        // config that never passed `validate()` must not be able
        // to switch the throttle off with a huge limit.
        Limit::per(
            self.config.login_max_attempts.clamp(1, 100),
            Duration::from_secs(self.config.login_decay_seconds.clamp(1, 86_400)),
        )
    }

    /// The per-login budget key, across every address. Hashed,
    /// like [`key`](Self::key).
    #[must_use]
    pub fn account_key(login: &str) -> String {
        let normalized = login.trim().to_lowercase();
        let digest = Sha256::digest(format!("account|{normalized}").as_bytes());
        format!(
            "fortify:login-account:{}",
            digest
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    }

    /// The per-address budget key, across every login. Hashed,
    /// like [`key`](Self::key).
    #[must_use]
    pub fn ip_key(ip: &str) -> String {
        let digest = Sha256::digest(format!("ip|{}", normalize_ip_for_throttle(ip)).as_bytes());
        format!(
            "fortify:login-ip:{}",
            digest
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    }

    /// Failures allowed per login across all addresses in the
    /// decay window: at least 20, four times the pair limit.
    /// Higher than the pair limit so a distributed run is
    /// slowed hard without one address locking the owner out
    /// at the pair threshold.
    fn account_limit(&self) -> Limit {
        Limit::per(
            self.config
                .login_max_attempts
                .clamp(1, 100)
                .saturating_mul(4)
                .max(20),
            Duration::from_secs(self.config.login_decay_seconds.clamp(1, 86_400)),
        )
    }

    /// Failures allowed per address across all logins in the
    /// decay window: at least 50, ten times the pair limit, so
    /// a shared NAT address with several real users is not
    /// throttled by ordinary typos.
    fn ip_limit(&self) -> Limit {
        Limit::per(
            self.config
                .login_max_attempts
                .clamp(1, 100)
                .saturating_mul(10)
                .max(50),
            Duration::from_secs(self.config.login_decay_seconds.clamp(1, 86_400)),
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
        for (key, limit) in [
            (Self::key(login, ip), self.limit()),
            (Self::account_key(login), self.account_limit()),
            (Self::ip_key(ip), self.ip_limit()),
        ] {
            if let Err(too_many) = rate_limit::check(&key, limit).await? {
                return Err(FortifyError::TooManyAttempts {
                    retry_after_seconds: too_many.retry_after().as_secs().max(1),
                }
                .into_laravel());
            }
        }
        Ok(())
    }

    /// Count one failed attempt.
    ///
    /// # Errors
    ///
    /// A framework error when the cache cannot be written.
    pub async fn record_failure(&self, login: &str, ip: &str) -> laravel::Result<()> {
        rate_limit::hit(&Self::key(login, ip), self.limit()).await?;
        rate_limit::hit(&Self::account_key(login), self.account_limit()).await?;
        rate_limit::hit(&Self::ip_key(ip), self.ip_limit()).await
    }

    /// Forget a login's failures after a successful login.
    ///
    /// # Errors
    ///
    /// A framework error when the cache cannot be written.
    pub async fn clear(&self, login: &str, ip: &str) -> laravel::Result<()> {
        // The pair and account budgets clear on success; the
        // per-address budget deliberately does not, so one good
        // login cannot erase a stuffing run's evidence from the
        // same address.
        rate_limit::clear(&Self::key(login, ip)).await?;
        rate_limit::clear(&Self::account_key(login)).await
    }
}

/// The two-factor challenge budget key for an account, hashed
/// from its user id (in JSON form) so every login alias of the
/// same account shares one budget and the cache holds no id.
pub(crate) fn two_factor_budget_key(user_id: &serde_json::Value) -> String {
    let digest = Sha256::digest(format!("two-factor|{user_id}").as_bytes());
    format!(
        "fortify:two-factor:{}",
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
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
        // Bound the inputs before they are hashed, stored in
        // session state, or carried into audit events. An
        // overlong login or password gets the same generic
        // refusal as a wrong one (and counts as a failure).
        if login.len() > 512 || password.as_str().len() > 72 {
            let attempts = self.attempts();
            let _ = attempts.record_failure(login.trim(), ip).await;
            return Err(FortifyError::InvalidCredentials.into_laravel());
        }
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
                    expires_at: now() + self.config.two_factor_challenge_seconds.clamp(30, 3600),
                    attempts_left: self.config.two_factor_max_attempts.clamp(1, 20),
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
        // A far-future expiry or an inflated attempt budget is
        // corrupted session state, not a valid challenge: a real
        // pending login expires within the configured window.
        let latest = now()
            .saturating_add(self.config.two_factor_challenge_seconds.clamp(30, 3600))
            .saturating_add(60);
        if pending.expires_at <= now()
            || pending.expires_at > latest
            || pending.attempts_left == 0
            || pending.attempts_left > self.config.two_factor_max_attempts.clamp(1, 20)
            || pending.login.len() > 254
        {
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
        // The attempt budget lives in the rate limiter, keyed by
        // the account's user id, not only in this session and
        // not by the login as typed: otherwise an attacker who
        // knows the password mints a fresh budget with every
        // password login — or by alternating the account's login
        // aliases (email, username) — and guesses TOTP codes
        // without limit. Only the password holder can create a
        // pending login for the account, so keying by user id
        // does not let a stranger lock the owner out. Each try
        // is counted before it is checked (so parallel sessions
        // share the budget); a success clears it.
        let budget_key = two_factor_budget_key(&pending.user_id);
        let budget = Limit::per(
            self.config.two_factor_max_attempts.clamp(1, 20),
            Duration::from_secs(self.config.two_factor_challenge_seconds.clamp(30, 3600)),
        );
        if let Err(too_many) = rate_limit::attempt(&budget_key, budget).await? {
            let _ = laravel::event::dispatch(LoginFailed {
                login: pending.login.clone(),
                throttled: true,
            })
            .await;
            return Err(FortifyError::TooManyAttempts {
                retry_after_seconds: too_many.retry_after().as_secs().max(1),
            }
            .into_laravel());
        }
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
        let _ = rate_limit::clear(&budget_key).await;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_factor_budget_key_is_keyed_by_user_not_login() {
        // SECURITY: aliases of one account (email vs username as
        // typed) share the pending user id, so they share the
        // budget; a different account does not.
        let a = two_factor_budget_key(&serde_json::json!(7));
        assert_eq!(a, two_factor_budget_key(&serde_json::json!(7)));
        assert_ne!(a, two_factor_budget_key(&serde_json::json!(8)));
        assert_ne!(
            two_factor_budget_key(&serde_json::json!("7")),
            two_factor_budget_key(&serde_json::json!(7))
        );
    }

    #[test]
    fn distributed_budgets_have_distinct_keys() {
        // The account budget ignores the address and the address
        // budget ignores the login, so rotating either one does
        // not mint a fresh bucket; neither key leaks its input.
        assert_eq!(
            LoginAttempts::account_key("Ada@Example.com"),
            LoginAttempts::account_key(" ada@example.com ")
        );
        assert_ne!(
            LoginAttempts::account_key("ada@example.com"),
            LoginAttempts::account_key("grace@example.com")
        );
        assert_eq!(
            LoginAttempts::ip_key("203.0.113.7"),
            LoginAttempts::ip_key(" 203.0.113.7 ")
        );
        assert_ne!(
            LoginAttempts::ip_key("203.0.113.7"),
            LoginAttempts::ip_key("198.51.100.9")
        );
        assert!(!LoginAttempts::account_key("ada@example.com").contains("ada"));
        assert!(!LoginAttempts::ip_key("203.0.113.7").contains("203"));
    }
}
