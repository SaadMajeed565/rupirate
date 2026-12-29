//! One-time login codes: passwordless login with a code the
//! application delivers.
//!
//! The package generates the code and owns its whole lifecycle;
//! the application owns the two things only it can do, finding the
//! account for a login and delivering the code by email, SMS, or
//! any other channel. That split is the same one registration
//! uses: fortify validates and hashes, the application's closures
//! store and send. An enrolled account still answers the
//! framework's two-factor challenge after the code.

use std::future::Future;
use std::time::Duration;

use laravel::auth::{Auth, Authenticatable, TwoFactorRequired};
use laravel::cache;
use laravel::rate_limit::{self, Limit};
use rand::Rng;
use sha2::{Digest, Sha256};

use crate::config::FortifyConfig;
use crate::error::FortifyError;
use crate::event::{LoginCodeSent, LoginFailed, LoginSucceeded};
use crate::login::{pair_key, LoginAttempts, LoginOutcome};
use crate::two_factor::{now, user_id_value};

/// Digits in a one-time login code, as with a TOTP code.
pub const LOGIN_CODE_DIGITS: u32 = 6;

/// The message every login-code request answers with, whether or
/// not the login has an account.
pub const LOGIN_CODE_SENT: &str = "If that login has an account, we've sent it a login code.";

/// How long the per-login cache lock is held once taken. It must
/// outlast the bcrypt check it serializes, including time queued
/// on the blocking pool.
const LOCK_SECONDS: u64 = 30;
/// How long a request waits for the per-login lock before failing
/// closed with the generic answer.
const LOCK_WAIT_SECONDS: u64 = 5;

/// A freshly issued login code, handed to the application's
/// delivery closure and nowhere else.
///
/// `Debug` is redacted so a code cannot leak into a log line by
/// accident, and there is no `Display` for the same reason. Read
/// it with [`expose`](Self::expose) inside the delivery closure,
/// put it in the message, and forget it.
#[derive(Clone, PartialEq, Eq)]
pub struct LoginCode(String);

impl std::fmt::Debug for LoginCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LoginCode(redacted)")
    }
}

impl LoginCode {
    /// The code as the user types it back. Treat it as a password:
    /// never log it, never put it in a response, and deliver it
    /// only to the account's own email address or phone number.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// What the cache holds for one issued code. The code itself is
/// never stored: a six-digit code has only a million possibilities,
/// so a fast hash could be enumerated offline from a leaked cache
/// entry in seconds. The stored form is a bcrypt hash, through the
/// framework's password hashing, over the code bound to the login
/// it was issued for, so enumerating it costs a bcrypt per guess
/// and a code issued for one login never verifies for another.
#[derive(serde::Serialize, serde::Deserialize)]
struct Entry {
    code_hash: String,
    user_id: serde_json::Value,
    attempts_left: u32,
    created_at: u64,
    expires_at: u64,
}

/// One-time login codes: request a code, deliver it through your
/// closure, and log in with it instead of a password.
///
/// Codes live in the framework cache's default store, as password
/// reset tokens do, so every server must share the store and
/// clearing the cache deletes every outstanding code. A code works
/// once, expires after
/// [`login_code_expires_seconds`](FortifyConfig::login_code_expires_seconds),
/// is destroyed after
/// [`login_code_max_attempts`](FortifyConfig::login_code_max_attempts)
/// failed verifications, and a newer code replaces it. Requests
/// are throttled per login and address and cool down between
/// sends, and failed verifications count against fortify's
/// distributed login budgets, as failed passwords do, so this
/// flow is never a weaker way in than the password form. (The
/// framework's pair throttle counts password attempts only; code
/// guessing is bounded by the per-code attempt limit, the
/// per-account verification budget, and the request budget.) An
/// account with framework two-factor credentials still answers
/// the framework challenge: a code proves the mailbox or phone,
/// it does not replace the second factor.
#[derive(Clone)]
pub struct LoginCodes {
    config: FortifyConfig,
}

impl LoginCodes {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: FortifyConfig) -> Self {
        Self { config }
    }

    /// The cache key an issued code is stored under. Hashed, so
    /// the cache never stores the login itself.
    #[must_use]
    pub fn key(login: &str) -> String {
        let normalized = login.trim().to_lowercase();
        let digest = Sha256::digest(normalized.as_bytes());
        format!(
            "fortify:login-code:{}",
            digest
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    }

    /// Ask for a login code. Always answers the same message.
    ///
    /// `find_user` loads the account for the normalized login, or
    /// `None`; `deliver` sends the code to that account by email,
    /// SMS, or any other channel. Queue the delivery, as the
    /// framework queues reset mail: a delivery that waits on a
    /// mail or SMS provider makes the response wait too, and its
    /// timing then says whether the account exists. Neither
    /// closure runs for a malformed login, and `deliver` does not
    /// run for an unknown login, a throttled request, or a request
    /// inside the resend cooldown; all of those answer the same
    /// message and send nothing. A request after the cooldown
    /// issues a fresh code and the previous code stops working.
    ///
    /// # Errors
    ///
    /// [`FortifyError::LoginCodeDisabled`] when login codes are
    /// off, or a framework error from a closure, the cache, or
    /// hashing. When delivery fails the issued code is deleted, so
    /// the user can ask again right away instead of waiting out
    /// the cooldown for a code that never arrived. Never an error
    /// for an unknown login.
    pub async fn request<U, Find, FindFut, Deliver, DeliverFut>(
        &self,
        login: &str,
        ip: &str,
        find_user: Find,
        deliver: Deliver,
    ) -> laravel::Result<&'static str>
    where
        U: Authenticatable,
        Find: FnOnce(String) -> FindFut,
        FindFut: Future<Output = laravel::Result<Option<U>>>,
        Deliver: FnOnce(U, LoginCode) -> DeliverFut,
        DeliverFut: Future<Output = laravel::Result<()>>,
    {
        if !self.config.login_code_enabled {
            return Err(FortifyError::LoginCodeDisabled.into_laravel());
        }
        if login.len() > 512 {
            return Ok(LOGIN_CODE_SENT);
        }
        let normalized = login.trim().to_lowercase();
        // A malformed login gets the same answer and no code, as a
        // malformed reset email does.
        if normalized.is_empty()
            || normalized.len() > 254
            || normalized.chars().any(char::is_control)
        {
            return Ok(LOGIN_CODE_SENT);
        }
        let throttle_key = format!("fortify:login-code-request:{}", pair_key(&normalized, ip));
        // Per login-and-address, and per login across addresses:
        // rotating addresses must not flood one mailbox with
        // codes (each request also replaces the previous code).
        let account_key = format!(
            "fortify:login-code-request:{}",
            LoginAttempts::account_key(&normalized)
        );
        let allowed = rate_limit::attempt(&throttle_key, Limit::per(5, Duration::from_secs(3600)))
            .await?
            .is_ok()
            && rate_limit::attempt(&account_key, Limit::per(5, Duration::from_secs(3600)))
                .await?
                .is_ok();
        if !allowed {
            return Ok(LOGIN_CODE_SENT);
        }

        // Generate and hash before the account lookup and the
        // cooldown check, so an unknown login and a cooling-down
        // request cost the same bcrypt as a sent code and their
        // timing reveals nothing.
        let code = generate_code();
        let code_hash = laravel::hash::make(bound(&normalized, &code))
            .await?
            .into_string();

        let Some(user) = find_user(normalized.clone()).await? else {
            return Ok(LOGIN_CODE_SENT);
        };
        let user_id = user_id_value(&user);
        let key = Self::key(&normalized);
        let issued_at = now();
        let entry = Entry {
            code_hash: code_hash.clone(),
            user_id: user_id.clone(),
            attempts_left: self.config.login_code_max_attempts.clamp(1, 20),
            created_at: issued_at,
            expires_at: issued_at + self.config.login_code_expires_seconds.clamp(60, 3600),
        };
        let resend_seconds = self.config.login_code_resend_seconds.min(3600);
        let ttl = Duration::from_secs(self.config.login_code_expires_seconds.clamp(60, 3600));
        let stored = with_lock(&key, || async {
            if let Some(existing) = cache::get::<Entry>(&key).await? {
                if existing.expires_at > issued_at
                    && issued_at.saturating_sub(existing.created_at) < resend_seconds
                {
                    // Inside the cooldown: send nothing and leave
                    // the issued code valid.
                    return Ok(false);
                }
            }
            cache::put(&key, &entry, ttl).await?;
            Ok(true)
        })
        .await?;
        // Contended lock or cooldown: the same generic answer, and
        // nothing sent.
        if stored != Some(true) {
            return Ok(LOGIN_CODE_SENT);
        }

        if let Err(error) = deliver(user, LoginCode(code)).await {
            // Delete the undelivered code, unless a newer request
            // already replaced it, so the user can ask again right
            // away. Cleanup failure does not mask the delivery
            // error; the code then simply expires.
            let _ = with_lock(&key, || async {
                if let Some(existing) = cache::get::<Entry>(&key).await? {
                    if existing.code_hash == code_hash {
                        cache::forget(&key).await?;
                    }
                }
                Ok(())
            })
            .await;
            return Err(error);
        }
        let _ = laravel::event::dispatch(LoginCodeSent {
            user_id,
            login: normalized,
        })
        .await;
        Ok(LOGIN_CODE_SENT)
    }

    /// Log in with a code instead of a password.
    ///
    /// Fortify's distributed login budgets are checked first and
    /// failed verifications count against them, as failed
    /// passwords do, and a successful credential check clears the
    /// account budget. The code is spent before the session login,
    /// so it never works twice. `find_user` loads the account for
    /// the normalized login; the login itself is the framework
    /// guard's `login(..).with_two_factor()`, so an account with
    /// framework two-factor credentials stops at the framework
    /// challenge ([`LoginOutcome::TwoFactorRequired`], nobody
    /// logged in), and when two-factor is disabled in
    /// configuration but the account is enrolled, the login is
    /// refused outright. In that refusal the code is already
    /// spent; the user asks for a new one once two-factor is back
    /// on. Complete the challenge through
    /// [`TwoFactorGate::challenge`](crate::TwoFactorGate::challenge).
    ///
    /// # Errors
    ///
    /// [`FortifyError::LoginCodeDisabled`] when login codes are
    /// off, [`FortifyError::TooManyAttempts`] when a distributed
    /// budget refuses, [`FortifyError::InvalidLoginCode`] for an
    /// unknown login, no code pending, a wrong code, an expired
    /// code, and a code whose attempts ran out alike,
    /// [`FortifyError::TwoFactorDisabled`] as above, or a
    /// framework error from a closure, the cache, or the guard.
    #[allow(clippy::too_many_arguments)]
    pub async fn verify<U, Find, FindFut>(
        &self,
        auth: &Auth<U>,
        login: &str,
        code: &str,
        ip: &str,
        remember: bool,
        find_user: Find,
    ) -> laravel::Result<LoginOutcome<U>>
    where
        U: Authenticatable,
        Find: FnOnce(String) -> FindFut,
        FindFut: Future<Output = laravel::Result<Option<U>>>,
    {
        if !self.config.login_code_enabled {
            return Err(FortifyError::LoginCodeDisabled.into_laravel());
        }
        if login.len() > 512 {
            return Err(FortifyError::InvalidLoginCode.into_laravel());
        }
        let normalized = login.trim().to_lowercase();
        let attempts = LoginAttempts::new(self.config.clone());
        if let Err(error) = attempts.ensure_allowed(&normalized, ip).await {
            let _ = laravel::event::dispatch(LoginFailed {
                login: normalized,
                throttled: true,
            })
            .await;
            return Err(error);
        }

        let user = find_user(normalized.clone()).await?;
        // A per-account verification budget keyed by user id, on
        // top of the entry's own attempts: alternating the
        // account's login aliases (or re-requesting codes under
        // each) must not mint a fresh guessing budget. Counted
        // before the code is checked; a success clears it.
        let user_budget_key = user.as_ref().map(|user| {
            let digest = Sha256::digest(format!("login-code|{}", user_id_value(user)).as_bytes());
            format!(
                "fortify:login-code-user:{}",
                digest
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            )
        });
        if let Some(budget_key) = &user_budget_key {
            // Five codes' worth per window (the request budget
            // above allows five requests an hour): alias cycling
            // cannot exceed that, and a legitimately re-issued
            // code still verifies.
            let budget = Limit::per(
                self.config.login_code_max_attempts.clamp(1, 20) * 5,
                Duration::from_secs(self.config.login_code_expires_seconds.clamp(60, 3600)),
            );
            if rate_limit::attempt(budget_key, budget).await?.is_err() {
                attempts.record_failure(&normalized, ip).await?;
                let _ = laravel::event::dispatch(LoginFailed {
                    login: normalized,
                    throttled: true,
                })
                .await;
                return Err(FortifyError::InvalidLoginCode.into_laravel());
            }
        }
        let candidate = normalize_code(code);
        let key = Self::key(&normalized);
        let user_id = user.as_ref().map(user_id_value);
        let binding = bound(&normalized, candidate.as_deref().unwrap_or("000000"));
        let verified = with_lock(&key, || async {
            let entry = cache::get::<Entry>(&key).await?;
            let usable = entry.as_ref().filter(|entry| {
                entry.expires_at > now()
                    && entry.attempts_left > 0
                    && user_id.as_ref() == Some(&entry.user_id)
            });
            match (usable, &candidate) {
                (Some(entry), Some(_)) => {
                    if laravel::hash::check(&binding, &entry.code_hash).await {
                        // Single use, claimed by tombstone under
                        // the lock: overwrite with an exhausted
                        // entry (absolute put, idempotent under
                        // lost-connection retry), then delete
                        // best-effort. A delete-count claim would
                        // misread its own committed delete on
                        // retry and reject the correct code.
                        cache::put(
                            &key,
                            &Entry {
                                code_hash: entry.code_hash.clone(),
                                user_id: entry.user_id.clone(),
                                attempts_left: 0,
                                created_at: entry.created_at,
                                expires_at: entry.expires_at,
                            },
                            Duration::from_secs(60),
                        )
                        .await?;
                        let _ = cache::forget(&key).await;
                        return Ok(true);
                    }
                    spend_attempt(&key, entry).await?;
                    Ok(false)
                }
                (Some(entry), None) => {
                    // A malformed code counts as a failed attempt,
                    // and costs a bcrypt so its timing matches a
                    // well-formed wrong code.
                    let _ = laravel::hash::make(&binding).await;
                    spend_attempt(&key, entry).await?;
                    Ok(false)
                }
                _ => {
                    // Unknown login, no code pending, expired,
                    // exhausted, or a code issued to a previous
                    // account under this login. One generic
                    // refusal, one bcrypt of work, and any dead
                    // entry is cleaned up.
                    let _ = laravel::hash::make(&binding).await;
                    if entry.is_some() {
                        cache::forget(&key).await?;
                    }
                    Ok(false)
                }
            }
        })
        .await?;

        // A contended lock fails closed with the same refusal as a
        // wrong code, and counts against the distributed budgets
        // like one.
        let Some(user) = user.filter(|_| verified == Some(true)) else {
            attempts.record_failure(&normalized, ip).await?;
            let _ = laravel::event::dispatch(LoginFailed {
                login: normalized,
                throttled: false,
            })
            .await;
            return Err(FortifyError::InvalidLoginCode.into_laravel());
        };

        if let Some(budget_key) = &user_budget_key {
            let _ = rate_limit::clear(budget_key).await;
        }
        // The credential was proven; clearing the distributed
        // account budget must not undo the spent code if the cache
        // write fails, so that failure is ignored (the budget
        // staying in place fails closed).
        let _ = attempts.clear(&normalized, ip).await;
        match auth.login(&user).with_two_factor().remember(remember).await {
            Ok(()) => {}
            Err(error) if error.is::<TwoFactorRequired>() => {
                return if self.config.two_factor_enabled {
                    Ok(LoginOutcome::TwoFactorRequired)
                } else {
                    Err(FortifyError::TwoFactorDisabled.into_laravel())
                };
            }
            Err(error) => return Err(error),
        }
        let _ = laravel::event::dispatch(LoginSucceeded {
            user_id: user_id_value(&user),
            login: normalized,
            two_factor: false,
        })
        .await;
        Ok(LoginOutcome::Authenticated(user))
    }
}

/// Run `work` under the per-login cache lock, so issuing,
/// spending attempts on, and spending a code are serialized per
/// login across every server sharing the store. `None` means the
/// lock stayed contended past the wait; callers fail closed with
/// their generic answer rather than a refusal that reveals state.
async fn with_lock<T, F, Fut>(key: &str, work: F) -> laravel::Result<Option<T>>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = laravel::Result<T>>,
{
    let lock = cache::lock(&format!("{key}:lock"), Duration::from_secs(LOCK_SECONDS))?
        .between_attempts(Duration::from_millis(50));
    match lock
        .block(Duration::from_secs(LOCK_WAIT_SECONDS))
        .get(work)
        .await
    {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.is::<cache::LockTimeout>() => Ok(None),
        Err(error) => Err(error),
    }
}

/// Count one failed verification against an issued code, destroying
/// it when its attempts run out. The entry keeps its original
/// expiry, so wrong guesses never extend a code's life.
async fn spend_attempt(key: &str, entry: &Entry) -> laravel::Result<()> {
    let attempts_left = entry.attempts_left.saturating_sub(1);
    if attempts_left == 0 {
        cache::forget(key).await?;
        return Ok(());
    }
    let remaining = entry.expires_at.saturating_sub(now()).max(1);
    cache::put(
        key,
        &Entry {
            code_hash: entry.code_hash.clone(),
            user_id: entry.user_id.clone(),
            attempts_left,
            created_at: entry.created_at,
            expires_at: entry.expires_at,
        },
        Duration::from_secs(remaining),
    )
    .await
}

/// A fresh code from the operating system CSPRNG, uniformly over
/// every value of [`LOGIN_CODE_DIGITS`] digits, leading zeros
/// included.
fn generate_code() -> String {
    let value = rand::rng().random_range(0..10u32.pow(LOGIN_CODE_DIGITS));
    format!("{value:0width$}", width = LOGIN_CODE_DIGITS as usize)
}

/// The value the stored hash covers: the code bound to the login
/// it was issued for, through the login's hash. The raw login
/// cannot ride along: bcrypt refuses inputs over 72 bytes, and a
/// long email address would push the pair past it and make the
/// request fail for exactly the accounts with long logins. The
/// hex digest plus separator plus code is 71 bytes at most.
fn bound(login: &str, code: &str) -> String {
    let digest = Sha256::digest(login.as_bytes());
    let login_hash: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("{login_hash}\n{code}")
}

/// Normalize a code as typed: spaces and hyphens are ignored, so
/// `123 456` and `123-456` work, and anything that is not exactly
/// [`LOGIN_CODE_DIGITS`] digits is refused rather than trimmed
/// into shape.
fn normalize_code(code: &str) -> Option<String> {
    if code.len() > 32 {
        return None;
    }
    let cleaned: String = code
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    if cleaned.len() == LOGIN_CODE_DIGITS as usize && cleaned.bytes().all(|b| b.is_ascii_digit()) {
        Some(cleaned)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_codes_are_six_digits() {
        for _ in 0..100 {
            let code = generate_code();
            assert_eq!(code.len(), 6, "{code}");
            assert!(code.bytes().all(|b| b.is_ascii_digit()), "{code}");
        }
    }

    #[test]
    fn code_normalization_ignores_grouping_only() {
        assert_eq!(normalize_code("123456").as_deref(), Some("123456"));
        assert_eq!(normalize_code(" 123 456 ").as_deref(), Some("123456"));
        assert_eq!(normalize_code("123-456").as_deref(), Some("123456"));
        for bad in ["", "12345", "1234567", "abcdef", "12345a", "123 45"] {
            assert!(normalize_code(bad).is_none(), "{bad}");
        }
        assert!(normalize_code(&"1".repeat(100)).is_none());
    }

    #[test]
    fn key_never_contains_the_login() {
        let key = LoginCodes::key("Ada@Example.com");
        assert!(!key.contains("ada"));
        assert!(!key.contains("example"));
        assert_eq!(key, LoginCodes::key("  ada@example.com "));
        assert_ne!(key, LoginCodes::key("grace@example.com"));
    }

    #[test]
    fn bound_value_fits_bcrypt_for_long_logins() {
        let long_login = format!("{}@example.com", "a".repeat(64));
        assert!(bound(&long_login, "123456").len() <= 72);
        assert_ne!(
            bound("ada@example.com", "123456"),
            bound("grace@example.com", "123456")
        );
        assert_ne!(
            bound("ada@example.com", "123456"),
            bound("ada@example.com", "654321")
        );
    }

    #[test]
    fn code_debug_is_redacted() {
        let code = LoginCode("123456".to_owned());
        assert!(!format!("{code:?}").contains("123456"));
        assert_eq!(code.expose(), "123456");
    }
}
