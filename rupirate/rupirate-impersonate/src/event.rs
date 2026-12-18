//! Audit events: the trail every impersonation leaves.
//!
//! Listen with `with_events` and write the trail wherever your
//! application keeps one. With `rupirate-activitylog` installed, a
//! listener is the whole integration:
//!
//! ```ignore
//! use laravel::event::Event;
//! use rupirate::impersonate::ImpersonationStarted;
//!
//! async fn audit(event: Event<ImpersonationStarted>) {
//!     // activity().log(format!(
//!     //     "user {} started impersonating user {}",
//!     //     event.impersonator_id, event.impersonated_id
//!     // ))
//! }
//!
//! Application::configure().with_events(|events, _| {
//!     events.listen(audit);
//! })
//! ```
//!
//! IDs are carried as text, the JSON form of the user ID with
//! quotes removed for string IDs, so one event type serves every
//! user type. Events carry no session ID, no remember token, and
//! nothing else worth stealing.

use crate::error::ImpersonateError;

/// Dispatched after an impersonation starts: the session now acts
/// as `impersonated_id`, and `impersonator_id` is who really did
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpersonationStarted {
    /// The user who took the impersonation.
    pub impersonator_id: String,
    /// The user now being impersonated.
    pub impersonated_id: String,
    /// The guard name from configuration, such as `web`.
    pub guard: String,
}

/// Dispatched after an impersonation ends and the session acts as
/// the impersonator again. Also dispatched by
/// [`Impersonation::force_leave`](crate::Impersonation::force_leave),
/// with `forced` set, when the session is ended outright instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpersonationLeft {
    /// The user who took the impersonation.
    pub impersonator_id: String,
    /// The user who was being impersonated.
    pub impersonated_id: String,
    /// The guard name from configuration, such as `web`.
    pub guard: String,
    /// Whether the session was ended outright rather than handed
    /// back to the impersonator.
    pub forced: bool,
}

/// Dispatched when a take or a leave is refused: who tried, who
/// they tried to become or return to, and which rule stopped
/// them. A trail of refusals is how probing for an escalation
/// path becomes visible. Leave refusals carry the recorded
/// impersonator and impersonated IDs; a refusal whose state does
/// not parse carries `unknown`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpersonationDenied {
    /// The user who tried to impersonate, or the recorded
    /// impersonator for a refused leave, when known.
    pub impersonator_id: Option<String>,
    /// The user they tried to impersonate, or the recorded
    /// impersonated user for a refused leave.
    pub impersonated_id: String,
    /// The guard name from configuration, such as `web`.
    pub guard: String,
    /// Which rule refused the take.
    pub reason: ImpersonateError,
}
