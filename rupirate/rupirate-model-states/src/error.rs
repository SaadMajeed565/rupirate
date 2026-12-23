//! The typed error every state operation returns.

use std::fmt;

/// Why a state operation refused to run, or failed.
///
/// The refusal variants carry a `422` status when the error reaches a
/// handler with `?`, because they describe a request the caller can
/// fix: a transition the machine does not allow, a state name that is
/// not on the allowlist, a guard that said no. A database failure and
/// a broken state definition keep their `500`.
///
/// Nothing is written when a refusal variant is returned. A transition
/// validates, runs its hooks, and writes inside one transaction, and
/// a refusal rolls the whole thing back.
#[derive(Debug, Clone, laravel::errors::Status)]
pub enum ModelStatesError {
    /// The stored value, or a name handed in from a request, is not
    /// one of the declared states. The value is truncated for display
    /// so a hostile or corrupt column cannot flood logs through this
    /// error.
    #[status(422)]
    UnknownState {
        /// The unrecognised value, truncated to 128 characters.
        value: String,
    },

    /// The machine does not allow moving from `from` to `to`.
    #[status(422)]
    InvalidTransition {
        /// The state the model is in.
        from: String,
        /// The state the caller asked for.
        to: String,
        /// The states reachable from `from`, in declaration order.
        allowed: Vec<String>,
    },

    /// A create tried to start in a state other than the initial
    /// state while strict initial states are on. Starting mid-machine
    /// would skip every transition rule, so it is refused unless the
    /// field opts out with `allow_any_initial_state`.
    #[status(422)]
    InitialStateNotAllowed {
        /// The state the create asked for.
        state: String,
        /// The declared initial state.
        initial: String,
    },

    /// A guard rejected the transition.
    #[status(422)]
    GuardRejected {
        /// The state the model is in.
        from: String,
        /// The state the caller asked for.
        to: String,
        /// The guard's reason.
        message: String,
    },

    /// A before or after transition hook failed. The transition is
    /// rolled back, including anything the hook wrote to the same
    /// database connection.
    #[status(422)]
    HookFailed {
        /// Which phase failed: `"before"` or `"after"`.
        phase: &'static str,
        /// The hook's reason.
        message: String,
    },

    /// A committed hook failed after the transition committed. The
    /// state change stands; do not retry the transition. Retry the
    /// hook's own work instead.
    #[status(500)]
    CommittedHookFailed {
        /// The hook's reason.
        message: String,
    },

    /// The row changed state between the model being loaded and the
    /// transition writing. The compare-and-swap update matched no
    /// row, so the other writer's state stands and this transition
    /// wrote nothing. Reload the model and decide again.
    #[status(409)]
    ConcurrentTransition {
        /// The state this transition expected to move from.
        expected: String,
        /// The state the row is actually in now, truncated for
        /// display when it is not a declared state.
        actual: String,
    },

    /// The model's row no longer exists.
    #[status(404)]
    NotFound {
        /// The key that was not found, as text.
        key: String,
    },

    /// The state definition itself is inconsistent: duplicate or
    /// malformed state names, an initial state missing from the
    /// allowlist, or the state column is the model's key. This is a
    /// programming error, caught before any query.
    #[status(500)]
    InvalidDefinition(String),

    /// The database query failed.
    #[status(500)]
    Database(laravel::Error),
}

impl ModelStatesError {
    pub(crate) fn unknown(value: &str) -> Self {
        Self::UnknownState {
            value: truncate(value),
        }
    }
}

/// Bound a guard/hook message before it reaches an error (and
/// from there a log or response): controls stripped, capped.
pub(crate) fn clean_message(message: &str) -> String {
    let cleaned: String = message
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(512)
        .collect();
    cleaned.trim().to_owned()
}

/// Bound how much of an untrusted value an error carries.
pub(crate) fn truncate(value: &str) -> String {
    const MAX: usize = 128;
    if value.chars().count() <= MAX {
        return value.to_string();
    }
    let mut truncated: String = value.chars().take(MAX).collect();
    truncated.push_str("...");
    truncated
}

impl fmt::Display for ModelStatesError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownState { value } => {
                write!(formatter, "`{value}` is not a declared state")
            }
            Self::InvalidTransition { from, to, allowed } => {
                if allowed.is_empty() {
                    write!(
                        formatter,
                        "cannot transition from `{from}` to `{to}`: `{from}` is a final state"
                    )
                } else {
                    write!(
                        formatter,
                        "cannot transition from `{from}` to `{to}`; allowed: {}",
                        allowed.join(", ")
                    )
                }
            }
            Self::InitialStateNotAllowed { state, initial } => write!(
                formatter,
                "a new model must start in `{initial}`, not `{state}`"
            ),
            Self::GuardRejected { from, to, message } => write!(
                formatter,
                "transition from `{from}` to `{to}` was rejected: {message}"
            ),
            Self::HookFailed { phase, message } => {
                write!(formatter, "the {phase} transition hook failed: {message}")
            }
            Self::CommittedHookFailed { message } => write!(
                formatter,
                "the transition committed, but a committed hook failed: {message}"
            ),
            Self::ConcurrentTransition { expected, actual } => write!(
                formatter,
                "the model changed state concurrently: expected `{expected}`, found `{actual}`; reload and retry"
            ),
            Self::NotFound { key } => write!(formatter, "row `{key}` no longer exists"),
            Self::InvalidDefinition(message) => {
                write!(formatter, "invalid state definition: {message}")
            }
            Self::Database(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for ModelStatesError {}

impl From<laravel::Error> for ModelStatesError {
    fn from(error: laravel::Error) -> Self {
        Self::Database(error)
    }
}

/// The result of a state operation.
pub type ModelStatesResult<T> = Result<T, ModelStatesError>;
