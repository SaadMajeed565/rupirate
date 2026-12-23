//! Taking, leaving, and inspecting an impersonation.

use std::future::Future;
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::auth::{Auth, Authenticatable};
use laravel::session::Session;
use serde::{Deserialize, Serialize};

use crate::config::{is_plain_name, ImpersonateConfig};
use crate::error::ImpersonateError;
use crate::event::{ImpersonationDenied, ImpersonationLeft, ImpersonationStarted};
use crate::policy::{CanBeImpersonated, CanImpersonate};

/// What the session remembers about a running impersonation.
///
/// Stored server-side in the framework session under the configured
/// key. It records who the impersonator is, never a credential:
/// leaving re-logs the impersonator in through the framework guard,
/// which regenerates the session ID, exactly as a normal login
/// does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpersonationState {
    /// The impersonator's ID, in its JSON form. A plain string or
    /// integer ID; anything else is invalid state.
    pub impersonator_id: serde_json::Value,
    /// The impersonated user's ID, in its JSON form.
    pub impersonated_id: serde_json::Value,
    /// The guard name recorded when the impersonation started.
    pub guard: String,
    /// The user type recorded when the impersonation started.
    /// Leaving through a different user type is refused, because
    /// IDs collide across guards and models. Empty in state
    /// written before this field existed, which also refuses to
    /// leave; `force_leave` is the way out of such a session.
    #[serde(default)]
    pub user_type: String,
    /// When the impersonation started, as a Unix timestamp.
    pub started_at: i64,
}

impl ImpersonationState {
    /// The impersonator's ID as text, for display and audit.
    #[must_use]
    pub fn impersonator_id_text(&self) -> String {
        id_text(&self.impersonator_id)
    }

    /// The impersonated user's ID as text, for display and audit.
    #[must_use]
    pub fn impersonated_id_text(&self) -> String {
        id_text(&self.impersonated_id)
    }

    /// Whether this state is shaped like state a take wrote:
    /// plain string or integer IDs, and impersonator and
    /// impersonated are different users.
    fn is_well_formed(&self) -> bool {
        is_scalar_id(&self.impersonator_id)
            && is_scalar_id(&self.impersonated_id)
            && self.impersonator_id != self.impersonated_id
    }
}

/// Impersonation for one user type: take, leave, and inspect.
///
/// Built on the framework's session guard, never around it. Taking
/// logs the target in with [`Auth::login`], so the session gets a
/// new ID and the old one stops working; leaving logs the
/// impersonator back in the same way. No remember cookie is ever
/// set for the impersonated user, so an impersonation cannot
/// outlive the session that started it. A remember cookie the
/// impersonator already held is not cleared, because the
/// framework has no way to clear one without logging out; do not
/// use remember-me on accounts that may impersonate.
///
/// The `auth` guard and the `session` passed to each call must
/// belong to the same request. State is stored in the session you
/// pass, while the login happens in the guard's session; passing
/// a different session would split the two.
///
/// Construct it from configuration, or resolve it from the
/// container after registering
/// [`ImpersonateServiceProvider`](crate::ImpersonateServiceProvider):
///
/// ```ignore
/// use laravel::auth::Auth;
/// use laravel::container::Inject;
/// use laravel::session::Session;
/// use rupirate::impersonate::Impersonation;
///
/// async fn take(
///     impersonation: Inject<Impersonation>,
///     auth: Auth<User>,
///     session: Session,
/// ) -> laravel::Result<()> {
///     let target = load_user().await?;
///     impersonation.take(&auth, &session, &target).await?;
///     Ok(())
/// }
/// ```
#[derive(Clone)]
pub struct Impersonation {
    config: ImpersonateConfig,
}

impl Impersonation {
    /// Build from configuration. The provider does this for the
    /// container; construct it directly in tests or when one
    /// application runs several guards with different settings.
    /// Each guard and user type needs its own session key, so one
    /// guard's state is never read as another's.
    ///
    /// # Panics
    ///
    /// Panics when the configuration is invalid, as the provider
    /// fails the boot: a session key that could overwrite
    /// framework state must never reach a take.
    #[must_use]
    pub fn new(config: ImpersonateConfig) -> Self {
        if let Err(error) = config.validate() {
            panic!("invalid impersonate configuration: {error}");
        }
        Self { config }
    }

    /// The configuration this impersonation runs under.
    #[must_use]
    pub fn config(&self) -> &ImpersonateConfig {
        &self.config
    }

    /// Start impersonating `target`. The logged-in user is the
    /// impersonator; afterwards the session acts as `target` until
    /// [`leave`](Self::leave).
    ///
    /// Every rule is checked before anything changes, and a refusal
    /// leaves the session exactly as it was and dispatches
    /// [`ImpersonationDenied`]: impersonation must be enabled,
    /// somebody must be logged in, they must be allowed to
    /// impersonate, the target must be allowed to be impersonated,
    /// the target must not be the impersonator, the target must not
    /// themselves be able to impersonate (unless configuration
    /// allows it), and no impersonation may already be running.
    ///
    /// If the [`ImpersonationStarted`] audit event cannot be
    /// dispatched, the take is rolled back: the impersonator is
    /// logged back in and the state cleared. An impersonation
    /// never runs unaudited because a listener failed.
    ///
    /// # Errors
    ///
    /// [`ImpersonateError`] naming the rule that refused, or a
    /// framework error when the guard, session, or audit dispatch
    /// fails.
    pub async fn take<U>(
        &self,
        auth: &Auth<U>,
        session: &Session,
        target: &U,
    ) -> laravel::Result<()>
    where
        U: Authenticatable + CanImpersonate + CanBeImpersonated,
    {
        let impersonator = auth.user().await?;
        if let Err(reason) = self.check_take(session, impersonator.as_ref(), target) {
            self.dispatch_denied(
                impersonator.as_ref().and_then(id_value).as_ref(),
                id_value(target).as_ref(),
                reason,
            )
            .await;
            return Err(reason.into_laravel());
        }
        let impersonator = impersonator.expect("checked above");
        let state = ImpersonationState {
            impersonator_id: id_value(&impersonator).expect("checked above"),
            impersonated_id: id_value(target).expect("checked above"),
            guard: self.config.guard.clone(),
            user_type: std::any::type_name::<U>().to_owned(),
            started_at: now(),
        };

        // Log the target in through the framework guard. This
        // regenerates the session ID and CSRF token (no fixation
        // on the impersonator's session) and sets no remember
        // cookie.
        auth.login(target).await?;
        session.put(&self.config.session_key, state.clone());
        if self.current(session).as_ref() != Some(&state) {
            // The state did not land in the session. Running as
            // the target with no state would defeat nesting,
            // route protection, leaving, and the audit trail, so
            // roll back instead.
            self.rollback_take(auth, session, &impersonator).await;
            return Err(laravel::Error::msg(
                "impersonation state could not be stored in the session",
            ));
        }
        if let Err(error) = laravel::event::dispatch(ImpersonationStarted {
            impersonator_id: state.impersonator_id_text(),
            impersonated_id: state.impersonated_id_text(),
            guard: state.guard.clone(),
        })
        .await
        {
            self.rollback_take(auth, session, &impersonator).await;
            // Close the trail a partially-run listener may have
            // opened. Best effort: the rollback already happened.
            let _ = laravel::event::dispatch(ImpersonationLeft {
                impersonator_id: state.impersonator_id_text(),
                impersonated_id: state.impersonated_id_text(),
                guard: state.guard.clone(),
                forced: true,
            })
            .await;
            return Err(error);
        }
        Ok(())
    }

    /// Undo a take whose state or audit event failed: back to the
    /// impersonator, or logged out entirely when even that fails.
    /// Never leave the session acting as the target.
    async fn rollback_take<U>(&self, auth: &Auth<U>, session: &Session, impersonator: &U)
    where
        U: Authenticatable,
    {
        session.forget(&self.config.session_key);
        if auth.login(impersonator).await.is_err() {
            let _ = auth.logout().await;
            session.forget(&self.config.session_key);
        }
    }

    /// The take rules, separated from the session work so they are
    /// testable without booting an application.
    fn check_take<U>(
        &self,
        session: &Session,
        impersonator: Option<&U>,
        target: &U,
    ) -> Result<(), ImpersonateError>
    where
        U: Authenticatable + CanImpersonate + CanBeImpersonated,
    {
        if !self.config.enabled {
            return Err(ImpersonateError::Disabled);
        }
        let Some(impersonator) = impersonator else {
            return Err(ImpersonateError::NotAuthenticated);
        };
        if self.is_impersonating(session) {
            return Err(ImpersonateError::AlreadyImpersonating);
        }
        if impersonator.auth_id() == target.auth_id() {
            return Err(ImpersonateError::SameUser);
        }
        if !impersonator.can_impersonate() {
            return Err(ImpersonateError::CannotImpersonate);
        }
        if !target.can_be_impersonated() {
            return Err(ImpersonateError::CannotBeImpersonated);
        }
        if target.can_impersonate() && !self.config.allow_impersonators {
            return Err(ImpersonateError::TargetCanImpersonate);
        }
        if id_value(impersonator).is_none() || id_value(target).is_none() {
            // An ID that is not a plain string or integer (null, a
            // float, a map, an unserializable value) cannot be
            // recorded and matched safely at leave time: two
            // different users could compare equal as `null`.
            return Err(ImpersonateError::InvalidState);
        }
        Ok(())
    }

    /// Stop impersonating and act as `impersonator` again.
    ///
    /// `impersonator` must be the user recorded when the
    /// impersonation started, the session must still be acting as
    /// the recorded impersonated user, and the state must belong
    /// to this guard and user type. Offering a different user, or
    /// leaving from a session that is a guest or somebody else,
    /// is refused and the impersonation keeps running: leaving
    /// never hands the session to an account that did not start
    /// it. Load the impersonator by
    /// [`impersonator_id`](Self::impersonator_id), or use
    /// [`leave_with`](Self::leave_with) to resolve them in one
    /// step.
    ///
    /// Leaving is always allowed, even when impersonation has been
    /// disabled since the take or the TTL has passed, so nobody is
    /// trapped inside one.
    ///
    /// # Errors
    ///
    /// [`ImpersonateError`] naming the rule that refused, or a
    /// framework error when the guard, session, or audit dispatch
    /// fails. An audit failure is reported after the leave has
    /// happened; the session is never put back into the
    /// impersonated user to retry it.
    pub async fn leave<U>(
        &self,
        auth: &Auth<U>,
        session: &Session,
        impersonator: &U,
    ) -> laravel::Result<()>
    where
        U: Authenticatable,
    {
        let state = match self.leave_state::<U>(session) {
            Ok(state) => state,
            Err(reason) => {
                self.dispatch_denied_for(session, reason).await;
                return Err(reason.into_laravel());
            }
        };
        if id_value(impersonator).as_ref() != Some(&state.impersonator_id) {
            let reason = ImpersonateError::ImpersonatorMismatch;
            self.dispatch_denied_for(session, reason).await;
            return Err(reason.into_laravel());
        }
        // The session must still be the impersonated user. A guest
        // or a third user holding this state (a login in another
        // tab, leftover state, planted state) must not be handed
        // the impersonator's account.
        let current = auth.user().await?;
        if current.as_ref().and_then(id_value).as_ref() != Some(&state.impersonated_id) {
            let reason = ImpersonateError::ImpersonatedMismatch;
            self.dispatch_denied_for(session, reason).await;
            return Err(reason.into_laravel());
        }
        // Back through the framework guard: new session ID and
        // CSRF token again, so the impersonated session cannot be
        // replayed.
        auth.login(impersonator).await?;
        session.forget(&self.config.session_key);
        laravel::event::dispatch(ImpersonationLeft {
            impersonator_id: state.impersonator_id_text(),
            impersonated_id: state.impersonated_id_text(),
            guard: state.guard.clone(),
            forced: false,
        })
        .await
    }

    /// The state a leave may act on, or why it may not.
    fn leave_state<U>(&self, session: &Session) -> Result<ImpersonationState, ImpersonateError>
    where
        U: Authenticatable,
    {
        if !session.exists(&self.config.session_key) {
            return Err(ImpersonateError::NotImpersonating);
        }
        let state = self
            .current(session)
            .ok_or(ImpersonateError::InvalidState)?;
        if !state.is_well_formed() {
            return Err(ImpersonateError::InvalidState);
        }
        if state.guard != self.config.guard || state.user_type != std::any::type_name::<U>() {
            return Err(ImpersonateError::GuardMismatch);
        }
        Ok(state)
    }

    /// Stop impersonating, resolving the impersonator by ID.
    ///
    /// `resolve` loads a user by ID, from your model or repository.
    /// When it finds nobody, the impersonator account is gone: the
    /// impersonation keeps running and
    /// [`ImpersonateError::ImpersonatorGone`] is returned, so the
    /// caller can decide to
    /// [`force_leave`](Self::force_leave) instead of the session
    /// silently becoming somebody else.
    ///
    /// # Errors
    ///
    /// As [`leave`](Self::leave), plus
    /// [`ImpersonateError::ImpersonatorGone`].
    pub async fn leave_with<U, F, Fut>(
        &self,
        auth: &Auth<U>,
        session: &Session,
        resolve: F,
    ) -> laravel::Result<()>
    where
        U: Authenticatable,
        F: FnOnce(U::Id) -> Fut,
        Fut: Future<Output = laravel::Result<Option<U>>>,
    {
        // Validate the state before resolving, so a resolver is
        // never asked to load an impersonator for state this
        // guard may not leave.
        let state = match self.leave_state::<U>(session) {
            Ok(state) => state,
            Err(reason) => {
                self.dispatch_denied_for(session, reason).await;
                return Err(reason.into_laravel());
            }
        };
        let id: U::Id = serde_json::from_value(state.impersonator_id.clone())
            .map_err(|_| ImpersonateError::InvalidState.into_laravel())?;
        let Some(impersonator) = resolve(id).await? else {
            let reason = ImpersonateError::ImpersonatorGone;
            self.dispatch_denied_for(session, reason).await;
            return Err(reason.into_laravel());
        };
        self.leave(auth, session, &impersonator).await
    }

    /// End an impersonation by ending the session: log out
    /// entirely and clear the impersonation state.
    ///
    /// This is the escape hatch for when the impersonator account
    /// no longer exists, the state is corrupt, or a session is
    /// suspected compromised. It works on any state under the
    /// session key, parseable or not, because ending the session
    /// is always the safe direction. It goes through the
    /// framework logout, which invalidates the session and
    /// rotates the remember token of the user the session
    /// currently acts as, ending that user's remember cookies on
    /// every device.
    ///
    /// # Errors
    ///
    /// [`ImpersonateError::NotImpersonating`] when nothing is
    /// running, or a framework error when logout or the audit
    /// dispatch fails. When logout fails the state is left in
    /// place, so the session still counts as impersonating.
    pub async fn force_leave<U>(&self, auth: &Auth<U>, session: &Session) -> laravel::Result<()>
    where
        U: Authenticatable,
    {
        if !session.exists(&self.config.session_key) {
            return Err(ImpersonateError::NotImpersonating.into_laravel());
        }
        let state = self.current(session);
        // Logout first: it invalidates the whole session. Clearing
        // the state first would leave a session acting as the
        // target with no impersonation marker if logout failed.
        auth.logout().await?;
        session.forget(&self.config.session_key);
        laravel::event::dispatch(ImpersonationLeft {
            impersonator_id: state.as_ref().map_or_else(
                || "unknown".to_owned(),
                ImpersonationState::impersonator_id_text,
            ),
            impersonated_id: state.as_ref().map_or_else(
                || "unknown".to_owned(),
                ImpersonationState::impersonated_id_text,
            ),
            guard: state.map_or_else(
                || self.config.guard.clone(),
                |state| audit_guard(&state.guard, &self.config.guard),
            ),
            forced: true,
        })
        .await
    }

    /// The running impersonation, when there is one and its state
    /// reads as impersonation state. State that does not parse
    /// returns `None` here but still counts for
    /// [`is_impersonating`](Self::is_impersonating): corrupt state
    /// must fail closed, not open sensitive routes or allow
    /// nesting.
    #[must_use]
    pub fn current(&self, session: &Session) -> Option<ImpersonationState> {
        session.get::<ImpersonationState>(&self.config.session_key)
    }

    /// Whether this session is impersonating somebody. Any value
    /// under the session key counts, parseable or not.
    #[must_use]
    pub fn is_impersonating(&self, session: &Session) -> bool {
        session.exists(&self.config.session_key)
    }

    /// Whether the running impersonation is older than the
    /// configured TTL. A start time in the future, or state that
    /// does not parse, counts as expired: neither can be trusted
    /// to be fresh. Enforcement is the
    /// [`ExpireImpersonation`](crate::ExpireImpersonation)
    /// middleware's job; this only reports.
    #[must_use]
    pub fn is_expired(&self, session: &Session) -> bool {
        if self.config.ttl_minutes == 0 || !self.is_impersonating(session) {
            return false;
        }
        let Some(state) = self.current(session) else {
            return true;
        };
        let age = now().saturating_sub(state.started_at);
        // A start more than five minutes in the future is not
        // clock skew; it would otherwise never expire.
        age < -300 || age >= (self.config.ttl_minutes as i64).saturating_mul(60)
    }

    /// End the impersonation when it is expired, by invalidating
    /// the session. Returns whether it expired.
    ///
    /// Unlike [`force_leave`](Self::force_leave) this does not go
    /// through the guard's logout, so the impersonated user's
    /// remember token is not rotated: expiry is routine, not a
    /// compromise, and must not sign the target out of their own
    /// devices. A remember cookie the impersonator held before
    /// the take is not cleared either, so the next request may
    /// sign the impersonator back in through it; the
    /// [`ImpersonationLeft`] event records the expiry either way.
    ///
    /// # Errors
    ///
    /// A framework error when the session cannot be invalidated
    /// or the audit dispatch fails. The session is invalidated
    /// before the dispatch, so an audit failure never leaves an
    /// expired impersonation running.
    pub async fn expire(&self, session: &Session) -> laravel::Result<bool> {
        if !self.is_expired(session) {
            return Ok(false);
        }
        let state = self.current(session);
        session.invalidate()?;
        laravel::event::dispatch(ImpersonationLeft {
            impersonator_id: state.as_ref().map_or_else(
                || "unknown".to_owned(),
                ImpersonationState::impersonator_id_text,
            ),
            impersonated_id: state.as_ref().map_or_else(
                || "unknown".to_owned(),
                ImpersonationState::impersonated_id_text,
            ),
            guard: state.map_or_else(
                || self.config.guard.clone(),
                |state| audit_guard(&state.guard, &self.config.guard),
            ),
            forced: true,
        })
        .await?;
        Ok(true)
    }

    /// The impersonator's ID, typed, when an impersonation is
    /// running. Load the user with it to [`leave`](Self::leave).
    #[must_use]
    pub fn impersonator_id<U: Authenticatable>(&self, session: &Session) -> Option<U::Id> {
        let state = self.current(session)?;
        if !is_scalar_id(&state.impersonator_id) {
            return None;
        }
        serde_json::from_value(state.impersonator_id).ok()
    }

    /// The impersonated user's ID, typed, when an impersonation is
    /// running.
    #[must_use]
    pub fn impersonated_id<U: Authenticatable>(&self, session: &Session) -> Option<U::Id> {
        let state = self.current(session)?;
        if !is_scalar_id(&state.impersonated_id) {
            return None;
        }
        serde_json::from_value(state.impersonated_id).ok()
    }

    /// Record a refusal on the audit trail. Best effort: the
    /// refusal itself is already fail-closed, and masking its
    /// reason with a listener failure would leak less, not more.
    async fn dispatch_denied(
        &self,
        impersonator_id: Option<&serde_json::Value>,
        impersonated_id: Option<&serde_json::Value>,
        reason: ImpersonateError,
    ) {
        let _ = laravel::event::dispatch(ImpersonationDenied {
            impersonator_id: impersonator_id.map(id_text),
            impersonated_id: impersonated_id.map_or_else(|| "unknown".to_owned(), id_text),
            guard: self.config.guard.clone(),
            reason,
        })
        .await;
    }

    /// [`dispatch_denied`](Self::dispatch_denied) for a leave
    /// refusal, taking the IDs from the recorded state when it
    /// parses. `NotImpersonating` is not recorded: leaving when
    /// nothing runs is ordinary, not probing.
    async fn dispatch_denied_for(&self, session: &Session, reason: ImpersonateError) {
        if reason == ImpersonateError::NotImpersonating {
            return;
        }
        let state = self.current(session);
        self.dispatch_denied(
            state.as_ref().map(|state| &state.impersonator_id),
            state.as_ref().map(|state| &state.impersonated_id),
            reason,
        )
        .await;
    }
}

/// A user ID in its JSON form, when it is a plain string or
/// integer ID. `None` for null, booleans, floats, arrays, maps,
/// and values that do not serialize: those cannot be recorded
/// and matched safely, because different users could compare
/// equal once flattened.
fn id_value<U: Authenticatable>(user: &U) -> Option<serde_json::Value> {
    let value = serde_json::to_value(user.auth_id()).ok()?;
    is_scalar_id(&value).then_some(value)
}

fn is_scalar_id(value: &serde_json::Value) -> bool {
    match value {
        // Bounded and control-free: a planted state with a megabyte
        // or newline-carrying id is not state a take wrote, and its
        // id must never reach an audit log verbatim.
        serde_json::Value::String(text) => {
            !text.is_empty() && text.len() <= 255 && !text.chars().any(char::is_control)
        }
        serde_json::Value::Number(number) => number.is_i64() || number.is_u64(),
        _ => false,
    }
}

/// An ID as text for events and display: the string itself for
/// string IDs, the JSON form otherwise.
fn id_text(id: &serde_json::Value) -> String {
    let raw = match id {
        serde_json::Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    // Audit-bound: strip controls (log forging) and bound the length,
    // whatever a planted session state carried.
    raw.chars().filter(|c| !c.is_control()).take(128).collect()
}

/// The guard name an audit event may carry: the recorded one only
/// when it is a plain name a take could have written, else the
/// configured guard. Planted state must not forge audit lines.
fn audit_guard(recorded: &str, configured: &str) -> String {
    if is_plain_name(recorded) {
        recorded.to_owned()
    } else {
        configured.to_owned()
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod security_tests {
    use super::*;

    #[test]
    fn planted_state_cannot_forge_audit_lines() {
        // SECURITY PoC: a planted state id/guard with newlines and huge
        // length reached audit events verbatim (log forging).
        let state = ImpersonationState {
            impersonator_id: serde_json::json!("1\nFAKE admin logged in"),
            impersonated_id: serde_json::json!("x".repeat(10_000)),
            guard: "web\nFAKE".to_string(),
            user_type: "U".to_string(),
            started_at: 0,
        };
        assert!(!state.impersonator_id_text().contains('\n'));
        assert!(state.impersonated_id_text().len() <= 128);
        assert!(!state.is_well_formed());
        assert_eq!(audit_guard(&state.guard, "web"), "web");
    }
}
