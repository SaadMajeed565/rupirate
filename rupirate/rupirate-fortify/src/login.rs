//! Logging in: the framework guard, fortify's distributed budgets,
//! generic refusal, fail-closed two-factor toggle, and audit
//! events.
//!
//! Since 0.4.0 the per-login-and-address throttle, credential
//! checking, session regeneration, remember cookies, and the
//! two-factor challenge are the framework's
//! ([`Auth::attempt`] with
//! [`throttle`](laravel::auth::PendingAttempt::throttle)). Fortify
//! no longer counts pair attempts itself — that would double-count
//! against the framework bucket — and keeps only the wider budgets
//! the framework does not have.

use std::net::IpAddr;
use std::time::Duration;

use laravel::auth::{Auth, Authenticatable, TwoFactorRequired};
use laravel::hash::Password;
use laravel::rate_limit::{self, Limit};
use sha2::{Digest, Sha256};

use crate::config::FortifyConfig;
use crate::error::FortifyError;
use crate::event::{LoginFailed, LoginSucceeded};
use crate::two_factor::user_id_value;

/// The result of a password or login-code attempt.
#[derive(Debug)]
pub enum LoginOutcome<U> {
    /// Logged in. The session has a new ID, as the framework guard
    /// regenerates it on login.
    Authenticated(U),
    /// The credential was right and the account has framework
    /// two-factor credentials. Nobody is logged in yet; the
    /// framework holds the pending challenge in the session.
    /// Complete it through
    /// [`TwoFactorGate::challenge`](crate::TwoFactorGate::challenge)
    /// from the `two_factor_challenge` page handler. The user is
    /// not carried here: the framework does not hand it back on a
    /// challenged attempt, and `TwoFactor::challenged_user` is the
    /// way to read it in the challenge handler.
    TwoFactorRequired,
}

/// Fortify's distributed login budgets: failures per login across
/// every address, and per address across every login, at higher
/// limits than the framework's per-login-and-network throttle, so
/// rotating addresses (or logins) does not mint a fresh budget each
/// time. This is the part of login throttling the framework does
/// not provide; the pair throttle itself is delegated to
/// `Auth::attempt(..).throttle(..)` and is not counted here.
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

/// Normalize a client address for throttle keying, matching the
/// framework's client-network semantics: IPv6 addresses key by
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

fn hashed_key(prefix: &str, material: &str) -> String {
    let digest = Sha256::digest(material.as_bytes());
    format!(
        "{prefix}{}",
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

/// The hashed login-and-address key the enumeration-safe request
/// throttles (password reset, verification resend, login-code
/// request) count under. Internal: login pair throttling itself is
/// the framework guard's bucket, which fortify neither reads nor
/// writes.
pub(crate) fn pair_key(login: &str, ip: &str) -> String {
    let normalized = login.trim().to_lowercase();
    hashed_key(
        "fortify:login:",
        &format!("{normalized}|{}", normalize_ip_for_throttle(ip)),
    )
}

impl LoginAttempts {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: FortifyConfig) -> Self {
        Self { config }
    }

    /// The framework pair-throttle limit for a login attempt: the
    /// configured attempts per decay window, clamped at the use
    /// site so a directly constructed config that never passed
    /// `validate()` cannot switch the throttle off with a huge
    /// limit. Handed to
    /// [`PendingAttempt::throttle`](laravel::auth::PendingAttempt::throttle);
    /// fortify does not count this bucket itself.
    #[must_use]
    pub fn pair_limit(&self) -> Limit {
        Limit::per(
            self.config.login_max_attempts.clamp(1, 100),
            Duration::from_secs(self.config.login_decay_seconds.clamp(1, 86_400)),
        )
    }

    /// The per-login budget key, across every address. Hashed, so
    /// the cache never stores the login itself.
    #[must_use]
    pub fn account_key(login: &str) -> String {
        let normalized = login.trim().to_lowercase();
        hashed_key("fortify:login-account:", &format!("account|{normalized}"))
    }

    /// The per-address budget key, across every login. Hashed,
    /// like [`account_key`](Self::account_key).
    #[must_use]
    pub fn ip_key(ip: &str) -> String {
        hashed_key(
            "fortify:login-ip:",
            &format!("ip|{}", normalize_ip_for_throttle(ip)),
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

    /// Refuse when this login (across addresses) or this address
    /// (across logins) has failed too often. The pair budget is
    /// the framework guard's and is checked inside its attempt.
    ///
    /// # Errors
    ///
    /// [`FortifyError::TooManyAttempts`] with the wait, or a
    /// framework error when the cache cannot be read. A cache
    /// failure fails the login closed rather than letting attempts
    /// through uncounted.
    pub async fn ensure_allowed(&self, login: &str, ip: &str) -> laravel::Result<()> {
        for (key, limit) in [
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

    /// Count one failed attempt against both distributed budgets.
    ///
    /// # Errors
    ///
    /// A framework error when the cache cannot be written.
    pub async fn record_failure(&self, login: &str, ip: &str) -> laravel::Result<()> {
        rate_limit::hit(&Self::account_key(login), self.account_limit()).await?;
        rate_limit::hit(&Self::ip_key(ip), self.ip_limit()).await
    }

    /// Forget a login's distributed failures after a successful
    /// credential check.
    ///
    /// # Errors
    ///
    /// A framework error when the cache cannot be written.
    pub async fn clear(&self, login: &str, ip: &str) -> laravel::Result<()> {
        // The account budget clears on success; the per-address
        // budget deliberately does not, so one good login cannot
        // erase a stuffing run's evidence from the same address.
        let _ = ip;
        rate_limit::clear(&Self::account_key(login)).await
    }
}

/// Logging in and out, over the framework guard.
///
/// Credential checking, the pair throttle, session regeneration,
/// remember cookies, the timing-equalized failure path, and the
/// two-factor challenge are the framework's; fortify adds the
/// distributed budgets, the generic refusal, the fail-closed
/// two-factor toggle, and the audit events.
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

    /// The distributed budgets this authentication runs under.
    #[must_use]
    pub fn attempts(&self) -> LoginAttempts {
        LoginAttempts::new(self.config.clone())
    }

    /// Attempt a login through the framework guard.
    ///
    /// The distributed budgets are checked first; the framework
    /// then counts the attempt against its pair throttle (the
    /// configured limit), checks the password, and either logs the
    /// user in or, for an account with framework two-factor
    /// credentials, starts its challenge and reports
    /// [`LoginOutcome::TwoFactorRequired`] with nobody logged in.
    /// When two-factor is disabled in configuration but the
    /// account is enrolled, the login is refused outright with
    /// [`FortifyError::TwoFactorDisabled`]: flipping a config value
    /// must never silently drop the second factor. The pending
    /// framework challenge is left uncompleted in the session, and
    /// [`TwoFactorGate::challenge`](crate::TwoFactorGate::challenge)
    /// refuses it while the toggle is off, so route the challenge
    /// handler through the gate.
    ///
    /// # Errors
    ///
    /// [`FortifyError::TooManyAttempts`] when a distributed budget
    /// refuses, the framework's `429` validation error (with the
    /// wait on the login field) when its pair throttle refuses,
    /// [`FortifyError::InvalidCredentials`] for an unknown login, a
    /// wrong password, and a passwordless account alike,
    /// [`FortifyError::TwoFactorDisabled`] as above, or a framework
    /// error from the guard, cache, or session.
    pub async fn attempt<U: Authenticatable>(
        &self,
        auth: &Auth<U>,
        login: &str,
        password: &Password,
        ip: &str,
        remember: bool,
    ) -> laravel::Result<LoginOutcome<U>> {
        let attempts = self.attempts();
        // Bound the inputs before they are hashed or carried into
        // audit events. An overlong login or password gets the same
        // generic refusal as a wrong one (and counts as a failure,
        // keyed on a bounded prefix so hashing stays cheap).
        if login.len() > 512 || password.as_str().len() > 72 {
            let bounded: String = login.trim().chars().take(512).collect();
            let normalized = bounded.to_lowercase();
            let _ = attempts.record_failure(&normalized, ip).await;
            let _ = laravel::event::dispatch(LoginFailed {
                login: normalized,
                throttled: false,
            })
            .await;
            return Err(FortifyError::InvalidCredentials.into_laravel());
        }
        let normalized = login.trim().to_lowercase();
        if let Err(error) = attempts.ensure_allowed(&normalized, ip).await {
            let _ = laravel::event::dispatch(LoginFailed {
                login: normalized,
                throttled: true,
            })
            .await;
            return Err(error);
        }

        match auth
            .attempt(&normalized, password)
            .remember(remember)
            .throttle(attempts.pair_limit())
            .await
        {
            Ok(user) => {
                // The credential was proven; a cache failure
                // clearing the distributed budget leaves it in
                // place, which fails closed, so it does not undo
                // the login the framework already completed.
                let _ = attempts.clear(&normalized, ip).await;
                let _ = laravel::event::dispatch(LoginSucceeded {
                    user_id: user_id_value(&user),
                    login: normalized,
                    two_factor: false,
                })
                .await;
                Ok(LoginOutcome::Authenticated(user))
            }
            Err(error) if error.is::<TwoFactorRequired>() => {
                let _ = attempts.clear(&normalized, ip).await;
                if self.config.two_factor_enabled {
                    Ok(LoginOutcome::TwoFactorRequired)
                } else {
                    Err(FortifyError::TwoFactorDisabled.into_laravel())
                }
            }
            Err(error) if error.status().as_u16() == 429 => {
                // The framework pair throttle refused before
                // checking the password. Propagate its error (the
                // wait is on the login field; JSON clients get the
                // 429) and do not count it against the distributed
                // budgets: throttled retries must not burn the
                // account budget and lock the owner out elsewhere.
                let _ = laravel::event::dispatch(LoginFailed {
                    login: normalized,
                    throttled: true,
                })
                .await;
                Err(error)
            }
            Err(error) if error.status().as_u16() == 422 => {
                attempts.record_failure(&normalized, ip).await?;
                let _ = laravel::event::dispatch(LoginFailed {
                    login: normalized,
                    throttled: false,
                })
                .await;
                Err(FortifyError::InvalidCredentials.into_laravel())
            }
            Err(error) => Err(error),
        }
    }

    /// Log the current user out through the framework guard, which
    /// invalidates the session (pending challenge and password
    /// confirmation included) and rotates the remember token.
    ///
    /// # Errors
    ///
    /// A framework error from the guard.
    pub async fn logout<U: Authenticatable>(&self, auth: &Auth<U>) -> laravel::Result<()> {
        auth.logout().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn pair_limit_is_the_configured_framework_throttle() {
        // Delegation, not a second bucket: the pair limit fortify
        // hands the guard is exactly the configured attempts and
        // window, clamped so a hand-built config cannot disable it.
        let attempts = LoginAttempts::new(FortifyConfig::default());
        assert_eq!(
            attempts.pair_limit(),
            Limit::per(5, Duration::from_secs(60))
        );
        let config = FortifyConfig {
            login_max_attempts: 0,
            login_decay_seconds: 0,
            ..FortifyConfig::default()
        };
        assert_eq!(
            LoginAttempts::new(config).pair_limit(),
            Limit::per(1, Duration::from_secs(1))
        );
    }
}
