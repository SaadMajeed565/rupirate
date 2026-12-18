//! Guards and transition hooks.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use laravel::model::Model;

use crate::state::State;

/// The future a transition hook returns. Return `Err(reason)` to
/// stop the transition; the reason reaches the caller in
/// [`HookFailed`](crate::ModelStatesError::HookFailed).
pub type TransitionFuture = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

/// A synchronous check that can veto a transition, such as "an order
/// with no items cannot be paid". The guard sees the loaded model;
/// for a check that must read fresh database state, use a before
/// hook, which runs inside the transition transaction.
pub type Guard<M, S> = Arc<dyn Fn(&M, S, S) -> Result<(), String> + Send + Sync>;

/// An asynchronous hook that runs around a transition. It receives a
/// copy of the model (before the change for a before hook, after it
/// for an after hook), the state being left, and the state being
/// entered. Mutating the copy changes nothing; hooks validate and
/// record, they do not edit the model.
pub type TransitionHook<M, S> = Arc<dyn Fn(M, S, S) -> TransitionFuture + Send + Sync>;

/// The guards and hooks attached to a state field, in the order they
/// were added.
///
/// Ordering inside one transition:
///
/// 1. Guards, in order. The first rejection stops everything.
/// 2. Before hooks, in order, inside the transaction, before the
///    state column is written.
/// 3. The compare-and-swap write of the new state.
/// 4. After hooks, in order, still inside the transaction. A failure
///    here rolls back the state change and anything any hook wrote
///    to the same database connection.
///
/// 5. Committed hooks, in order, after the transaction commits
///    (through the framework's `after_commit`). This is where
///    external side effects belong: mail, HTTP calls, queue pushes.
///    A failure here cannot undo the transition; it is reported as
///    [`CommittedHookFailed`](crate::ModelStatesError::CommittedHookFailed)
///    so the caller knows not to retry the transition itself, and
///    the remaining committed hooks do not run.
///
/// Guards and before/after hooks can run more than once when the
/// database retries a deadlocked transaction, so keep them
/// idempotent. Committed hooks run once, after a successful commit.
#[derive(Clone)]
pub struct TransitionHooks<M: Model, S: State> {
    pub(crate) guards: Vec<Guard<M, S>>,
    pub(crate) before: Vec<TransitionHook<M, S>>,
    pub(crate) after: Vec<TransitionHook<M, S>>,
    pub(crate) committed: Vec<TransitionHook<M, S>>,
}

impl<M: Model, S: State> Default for TransitionHooks<M, S> {
    fn default() -> Self {
        Self {
            guards: Vec::new(),
            before: Vec::new(),
            after: Vec::new(),
            committed: Vec::new(),
        }
    }
}

impl<M: Model, S: State> std::fmt::Debug for TransitionHooks<M, S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TransitionHooks")
            .field("guards", &self.guards.len())
            .field("before", &self.before.len())
            .field("after", &self.after.len())
            .field("committed", &self.committed.len())
            .finish()
    }
}
