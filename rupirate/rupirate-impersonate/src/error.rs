//! Why an impersonation was refused.

use std::fmt;

/// Why taking or leaving an impersonation was refused.
///
/// Every refusal is fail-closed: when a check cannot be made, the
/// impersonation does not happen and the session is left exactly
/// as it was. Messages name the rule, never the users involved, so
/// a refusal shown to a browser leaks nothing about who exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImpersonateError {
    /// Impersonation is turned off (`IMPERSONATE_ENABLED=false`).
    Disabled,
    /// Nobody is logged in, so there is no impersonator.
    NotAuthenticated,
    /// The logged-in user may not impersonate anyone.
    CannotImpersonate,
    /// The target user may not be impersonated.
    CannotBeImpersonated,
    /// The target can impersonate others, and impersonating an
    /// impersonator is not allowed. This is the privilege-escalation
    /// guard: an admin who can impersonate users must not become a
    /// more powerful admin by impersonating them.
    TargetCanImpersonate,
    /// The impersonator and the target are the same user.
    SameUser,
    /// An impersonation is already running. Impersonations do not
    /// nest: leave the current one first. Nesting would let a
    /// chain of impersonations lose track of who is really acting.
    AlreadyImpersonating,
    /// No impersonation is running, so there is nothing to leave.
    NotImpersonating,
    /// The user offered to leave as is not the impersonator recorded
    /// when the impersonation started. The impersonation keeps
    /// running; it is never handed to a different account.
    ImpersonatorMismatch,
    /// The impersonator recorded at take time no longer exists, so
    /// there is nobody to leave as. Use
    /// [`Impersonation::force_leave`](crate::Impersonation::force_leave)
    /// to end the session outright.
    ImpersonatorGone,
    /// The session is not currently acting as the impersonated
    /// user recorded at take time: a guest, or a different user,
    /// holds state that says an impersonation is running. Leaving
    /// is refused, so leftover or planted state can never hand a
    /// session to the recorded impersonator. Use
    /// [`Impersonation::force_leave`](crate::Impersonation::force_leave)
    /// to end the session outright.
    ImpersonatedMismatch,
    /// The running impersonation was recorded under a different
    /// guard or user type than this one. Leaving through the
    /// wrong guard is refused: IDs collide across guards, and one
    /// guard's impersonation must not become another guard's
    /// login.
    GuardMismatch,
    /// The impersonation state in the session does not read as
    /// state this package wrote, or its IDs are not plain string
    /// or integer IDs. It still counts as impersonating for
    /// nesting and route protection, but it cannot be left; use
    /// [`Impersonation::force_leave`](crate::Impersonation::force_leave).
    InvalidState,
}

impl ImpersonateError {
    /// The HTTP status this refusal maps to, so a refusal shown
    /// to a browser is a client error, never a `500`.
    #[must_use]
    pub fn status(&self) -> u16 {
        match self {
            Self::NotAuthenticated => 401,
            Self::AlreadyImpersonating | Self::NotImpersonating => 409,
            _ => 403,
        }
    }

    /// Convert into a framework error carrying [`status`](Self::status).
    pub fn into_laravel(self) -> laravel::Error {
        let status = self.status();
        laravel::Error::new(status, self)
    }
}

impl fmt::Display for ImpersonateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::Disabled => "impersonation is disabled",
            Self::NotAuthenticated => "nobody is logged in",
            Self::CannotImpersonate => "this user may not impersonate",
            Self::CannotBeImpersonated => "this user may not be impersonated",
            Self::TargetCanImpersonate => "a user who can impersonate may not be impersonated",
            Self::SameUser => "a user cannot impersonate themselves",
            Self::AlreadyImpersonating => "an impersonation is already running",
            Self::NotImpersonating => "no impersonation is running",
            Self::ImpersonatorMismatch => "the user offered to leave as is not the impersonator",
            Self::ImpersonatorGone => "the impersonator no longer exists",
            Self::ImpersonatedMismatch => "the session is not acting as the impersonated user",
            Self::GuardMismatch => "the impersonation belongs to a different guard",
            Self::InvalidState => "the impersonation state is not valid",
        };
        f.write_str(message)
    }
}

impl std::error::Error for ImpersonateError {}
