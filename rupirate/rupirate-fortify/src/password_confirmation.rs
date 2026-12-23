//! Confirming the password before a sensitive action.

use std::time::Duration;

use laravel::auth::{Auth, Authenticatable};
use laravel::container::Inject;
use laravel::hash::Password;
use laravel::http::{middleware, Next, Request, Response};
use laravel::rate_limit::{self, Limit};
use laravel::session::Session;
use sha2::{Digest, Sha256};

use crate::config::FortifyConfig;
use crate::error::FortifyError;
use crate::fortify::Fortify;
use crate::two_factor::{now, user_id_value};

/// The session key a password confirmation is stored under.
pub const CONFIRMED_KEY: &str = "fortify.password_confirmed";

/// What the session remembers about a confirmation: who confirmed
/// and when. A confirmation for one account never satisfies another
/// account in the same browser session.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Confirmation {
    /// The user who confirmed, in JSON form.
    pub user_id: serde_json::Value,
    /// When they confirmed, Unix seconds.
    pub confirmed_at: u64,
}

/// Password confirmation for sensitive actions: changing the
/// password or email, enrolling or disabling two-factor,
/// regenerating recovery codes, deleting the account.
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

    /// Confirm the logged-in user's password and remember the
    /// confirmation in the session.
    ///
    /// # Errors
    ///
    /// [`FortifyError::PasswordConfirmationFailed`] for a guest, a
    /// passwordless account, and a wrong password alike.
    pub async fn confirm<U: Authenticatable>(
        &self,
        auth: &Auth<U>,
        session: &Session,
        password: &Password,
    ) -> laravel::Result<()> {
        let Some(user) = auth.user().await? else {
            return Err(FortifyError::PasswordConfirmationFailed.into_laravel());
        };
        if !check_password_throttled(auth, &user_id_value(&user), password).await? {
            return Err(FortifyError::PasswordConfirmationFailed.into_laravel());
        }
        session.put(
            CONFIRMED_KEY,
            Confirmation {
                user_id: user_id_value(&user),
                confirmed_at: now(),
            },
        );
        Ok(())
    }

    /// Whether `user` confirmed their password recently enough.
    #[must_use]
    pub fn is_confirmed<U: Authenticatable>(&self, session: &Session, user: &U) -> bool {
        let Some(confirmation) = session.get::<Confirmation>(CONFIRMED_KEY) else {
            return false;
        };
        confirmation.user_id == user_id_value(user)
            && confirmation_is_fresh(
                confirmation.confirmed_at,
                self.config.confirmation_timeout_seconds,
            )
    }

    /// Refuse unless `user` confirmed recently. Call at the top of a
    /// sensitive handler, or attach
    /// [`require_password_confirmation`] to the route.
    ///
    /// # Errors
    ///
    /// [`FortifyError::PasswordConfirmationRequired`].
    pub fn ensure_confirmed<U: Authenticatable>(
        &self,
        session: &Session,
        user: &U,
    ) -> laravel::Result<()> {
        if self.is_confirmed(session, user) {
            Ok(())
        } else {
            Err(FortifyError::PasswordConfirmationRequired.into_laravel())
        }
    }

    /// Forget any confirmation, such as after the sensitive action
    /// it was given for.
    pub fn forget(&self, session: &Session) {
        session.forget(CONFIRMED_KEY);
    }
}

/// Refuse the request with `403` unless the session holds a fresh
/// password confirmation. Attach it to sensitive routes behind the
/// framework's `Authenticate` middleware:
///
/// ```ignore
/// route.post("/two-factor/disable", disable)
///     .middleware(require_password_confirmation);
/// ```
///
/// The middleware checks freshness only; the handler still checks
/// the confirmation belongs to the logged-in user with
/// [`PasswordConfirmation::ensure_confirmed`], which is the check
/// that binds it to an account. A request with no session is
/// refused: failing closed beats guessing.
#[middleware]
pub async fn require_password_confirmation(
    fortify: Inject<Fortify>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    let session = request.session().map_err(|_| laravel::abort(403))?;
    let timeout = fortify.config().confirmation_timeout_seconds;
    let fresh = session
        .get::<Confirmation>(CONFIRMED_KEY)
        .is_some_and(|confirmation| confirmation_is_fresh(confirmation.confirmed_at, timeout));
    if !fresh {
        return Err(FortifyError::PasswordConfirmationRequired.into_laravel());
    }
    Ok(next.run(request).await)
}

/// Whether a confirmation timestamp is fresh: confirmed within
/// the timeout, and not dated in the future beyond a minute of
/// clock skew. A far-future timestamp is corrupted session state;
/// `saturating_sub` alone would call it fresh forever.
fn confirmation_is_fresh(confirmed_at: u64, timeout_seconds: u64) -> bool {
    let now = now();
    confirmed_at <= now.saturating_add(60)
        && now.saturating_sub(confirmed_at) <= timeout_seconds.clamp(1, 86_400)
}

/// Check the logged-in user's password under a per-account
/// failure budget shared by every current-password check
/// (confirmation and password update), so a hijacked session
/// cannot brute-force the password online by alternating
/// endpoints. Each try is counted before it is checked; a
/// success clears the budget.
///
/// # Errors
///
/// [`FortifyError::TooManyAttempts`] when the budget is spent, or
/// a framework error when the cache cannot be read (fail closed).
pub(crate) async fn check_password_throttled<U: Authenticatable>(
    auth: &Auth<U>,
    user_id: &serde_json::Value,
    password: &Password,
) -> laravel::Result<bool> {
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
    // Past bcrypt's 72-byte ceiling a password cannot be the
    // account's (the policy refuses longer ones), and handing it
    // to the checker risks truncation comparison.
    let ok = password.as_str().len() <= 72 && auth.check_password(password).await?;
    if ok {
        let _ = rate_limit::clear(&key).await;
    }
    Ok(ok)
}
