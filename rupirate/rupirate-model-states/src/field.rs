//! A state field definition and the transition engine.

use std::future::Future;
use std::sync::{Arc, Mutex};

use laravel::db::{col, Builder, Values};
use laravel::model::{Changes, Column, Draft, Model};

use crate::config::ModelStatesConfig;
use crate::error::{clean_message, truncate, ModelStatesError, ModelStatesResult};
use crate::hooks::{Guard, TransitionFuture, TransitionHook, TransitionHooks};
use crate::state::{validate_states, State};
use crate::transitions::Transitions;

/// State defaults as a service, for code that builds
/// [`StateField`]s at runtime instead of declaring them on a model.
///
/// The provider registers one `States` built from
/// [`ModelStatesConfig`]; inject it where you need it. Models do not
/// use this service: their field carries its own settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct States {
    strict_initial: bool,
}

impl Default for States {
    fn default() -> Self {
        Self {
            strict_initial: true,
        }
    }
}

impl States {
    /// A service with the given defaults.
    #[must_use]
    pub fn new(strict_initial: bool) -> Self {
        Self { strict_initial }
    }

    /// A service built from the package configuration.
    #[must_use]
    pub fn from_config(config: &ModelStatesConfig) -> Self {
        Self::new(config.strict_initial)
    }

    /// Whether fields built by this service require new models to
    /// start in the initial state.
    #[must_use]
    pub fn strict_initial(&self) -> bool {
        self.strict_initial
    }

    /// A state field carrying this service's defaults.
    #[must_use]
    pub fn field<M: Model, S: State>(
        &self,
        column: Column<M, String>,
        initial: S,
        transitions: Transitions<S>,
    ) -> StateField<M, S> {
        let field = StateField::new(column, initial, transitions);
        if self.strict_initial {
            field
        } else {
            field.allow_any_initial_state()
        }
    }
}

/// What a transition did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transition<S: State> {
    /// The state the model was in.
    pub from: S,
    /// The state the model is in now.
    pub to: S,
    /// Whether the stored value changed. A forced transition to the
    /// current state is a no-op and reports `false`; an explicitly
    /// allowed self-transition runs its hooks and reports `true`.
    pub changed: bool,
    /// Whether the transition bypassed the allowed-transition map
    /// through `force_transition_to`.
    pub forced: bool,
}

/// One state machine on one model column: the column, the initial
/// state, the allowed transitions, and the guards and hooks.
///
/// Declare it once on the model through
/// [`HasStates`](crate::HasStates), or keep a second field as a
/// plain value for a model with two machines (an order status and a
/// payment status, say) and call the same methods on it directly:
///
/// ```ignore
/// impl Order {
///     fn payment_states() -> StateField<Self, PaymentState> {
///         StateField::new(
///             Order::payment_state,
///             PaymentState::Unpaid,
///             Transitions::new().allow(PaymentState::Unpaid, PaymentState::Paid),
///         )
///     }
/// }
///
/// Order::payment_states().transition_to(&mut order, PaymentState::Paid).await?;
/// ```
///
/// The column is a string column holding the state's
/// [`name`](State::name). Add it in a migration with the initial
/// state as the database default as a second line of defence:
///
/// ```ignore
/// table.string("state").default("pending");
/// table.index(["state"]);
/// ```
///
/// New models must start in the initial state unless the field opts
/// out with [`allow_any_initial_state`](StateField::allow_any_initial_state),
/// so a request that mass-assigns `state = "shipped"` on create is
/// refused instead of skipping the machine.
pub struct StateField<M: Model, S: State> {
    column: Column<M, String>,
    initial: S,
    transitions: Transitions<S>,
    strict_initial: bool,
    hooks: TransitionHooks<M, S>,
}

impl<M: Model, S: State> Clone for StateField<M, S> {
    fn clone(&self) -> Self {
        Self {
            column: self.column,
            initial: self.initial,
            transitions: self.transitions.clone(),
            strict_initial: self.strict_initial,
            hooks: self.hooks.clone(),
        }
    }
}

impl<M: Model, S: State> std::fmt::Debug for StateField<M, S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StateField")
            .field("column", &self.column.name())
            .field("initial", &self.initial)
            .field("transitions", &self.transitions)
            .field("strict_initial", &self.strict_initial)
            .field("hooks", &self.hooks)
            .finish()
    }
}

impl<M: Model, S: State> StateField<M, S> {
    /// A state machine on `column`, starting in `initial`, allowing
    /// `transitions`. New models must start in `initial`.
    #[must_use]
    pub fn new(column: Column<M, String>, initial: S, transitions: Transitions<S>) -> Self {
        Self {
            column,
            initial,
            transitions,
            strict_initial: true,
            hooks: TransitionHooks::default(),
        }
    }

    /// Let a create start in any declared state instead of only the
    /// initial state. For imports and seeds. The value is still
    /// checked against the allowlist.
    #[must_use]
    pub fn allow_any_initial_state(mut self) -> Self {
        self.strict_initial = false;
        self
    }

    /// Add a guard: a synchronous check that can veto a transition
    /// with a reason. Guards run in the order added, inside the
    /// transition transaction, before anything is written.
    #[must_use]
    pub fn guard<F>(mut self, guard: F) -> Self
    where
        F: Fn(&M, S, S) -> Result<(), String> + Send + Sync + 'static,
    {
        self.hooks.guards.push(Arc::new(guard) as Guard<M, S>);
        self
    }

    /// Add a hook that runs inside the transition transaction,
    /// before the new state is written. Returning an error stops
    /// the transition and rolls back anything the hook wrote to the
    /// same connection. Use it for checks that must read fresh
    /// database state.
    #[must_use]
    pub fn before_transition<F>(mut self, hook: F) -> Self
    where
        F: Fn(M, S, S) -> TransitionFuture + Send + Sync + 'static,
    {
        self.hooks
            .before
            .push(Arc::new(hook) as TransitionHook<M, S>);
        self
    }

    /// Add a hook that runs inside the transition transaction,
    /// after the new state is written. Returning an error rolls the
    /// whole transition back, including the hook's own writes to
    /// the same connection: an audit row written here exists exactly
    /// when the transition does.
    #[must_use]
    pub fn after_transition<F>(mut self, hook: F) -> Self
    where
        F: Fn(M, S, S) -> TransitionFuture + Send + Sync + 'static,
    {
        self.hooks
            .after
            .push(Arc::new(hook) as TransitionHook<M, S>);
        self
    }

    /// Add a hook that runs after the transition commits, through
    /// the framework's `after_commit`. This is where external side
    /// effects belong: mail, HTTP calls, queue pushes. A failure is
    /// reported as
    /// [`CommittedHookFailed`](ModelStatesError::CommittedHookFailed)
    /// and does not undo the transition.
    #[must_use]
    pub fn on_committed<F>(mut self, hook: F) -> Self
    where
        F: Fn(M, S, S) -> TransitionFuture + Send + Sync + 'static,
    {
        self.hooks
            .committed
            .push(Arc::new(hook) as TransitionHook<M, S>);
        self
    }

    /// The column that holds the state.
    #[must_use]
    pub fn column(&self) -> Column<M, String> {
        self.column
    }

    /// The state new models start in.
    #[must_use]
    pub fn initial(&self) -> S {
        self.initial
    }

    /// The allowed-transition map.
    #[must_use]
    pub fn transitions(&self) -> &Transitions<S> {
        &self.transitions
    }

    /// Whether new models must start in the initial state.
    #[must_use]
    pub fn strict_initial(&self) -> bool {
        self.strict_initial
    }

    /// Check the definition against the model and the state enum.
    /// Every operation runs this before its first query, so a bad
    /// declaration fails with a clear message instead of a database
    /// error or a silently unreachable state.
    ///
    /// # Errors
    ///
    /// Fails when the state names are malformed or duplicated, when
    /// the initial state is missing from the allowlist, when a
    /// transition names a state outside the allowlist, or when the
    /// column is the model's key or not a column of the model.
    pub fn validate(&self) -> ModelStatesResult<()> {
        validate_states::<S>().map_err(ModelStatesError::InvalidDefinition)?;
        if !S::all().contains(&self.initial) {
            return Err(ModelStatesError::InvalidDefinition(format!(
                "initial state `{}` is not in the allowlist `all()`",
                self.initial.name()
            )));
        }
        for (from, to) in self.transitions.pairs() {
            for state in [from, to] {
                if !S::all().contains(state) {
                    return Err(ModelStatesError::InvalidDefinition(format!(
                        "transition names state `{}` which is not in the allowlist `all()`",
                        state.name()
                    )));
                }
            }
        }
        let column = self.column.name();
        if column == M::META.key.name() {
            return Err(ModelStatesError::InvalidDefinition(format!(
                "the state column `{column}` is the key of model `{}`",
                M::META.name
            )));
        }
        if !M::META.columns.iter().any(|field| field.name == column) {
            return Err(ModelStatesError::InvalidDefinition(format!(
                "`{column}` is not a column of model `{}`",
                M::META.name
            )));
        }
        Ok(())
    }

    /// Parse a name from a request or another untrusted source
    /// against the allowlist.
    ///
    /// # Errors
    ///
    /// Fails with [`UnknownState`](ModelStatesError::UnknownState)
    /// for anything that is not a declared state name.
    pub fn parse_state(&self, name: &str) -> ModelStatesResult<S> {
        self.validate()?;
        S::from_name(name).ok_or_else(|| ModelStatesError::unknown(name))
    }

    /// The model's current state, parsed against the allowlist.
    ///
    /// # Errors
    ///
    /// Fails with [`UnknownState`](ModelStatesError::UnknownState)
    /// when the stored value is not a declared state, such as a
    /// value written by hand or left over from a removed state.
    /// Repair such a row with
    /// [`repair_state`](StateField::repair_state).
    pub fn current_state(&self, model: &M) -> ModelStatesResult<S> {
        self.validate()?;
        let raw = self.column.get(model);
        S::from_name(raw).ok_or_else(|| ModelStatesError::unknown(raw))
    }

    /// Whether the model is in `state`. An unrecognised stored value
    /// is in no state, so this is `false` rather than an error.
    #[must_use]
    pub fn is_in_state(&self, model: &M, state: S) -> bool {
        self.column.get(model) == state.name()
    }

    /// Whether the model can move to `to` from the state it is
    /// loaded in. This checks the map only; guards and hooks can
    /// still refuse, and another writer can still win the race.
    ///
    /// # Errors
    ///
    /// Fails when the stored value is not a declared state.
    pub fn can_transition_to(&self, model: &M, to: S) -> ModelStatesResult<bool> {
        let from = self.current_state(model)?;
        Ok(self.transitions.can(from, to))
    }

    /// The states the model can move to next.
    ///
    /// # Errors
    ///
    /// Fails when the stored value is not a declared state.
    pub fn allowed_next_states(&self, model: &M) -> ModelStatesResult<Vec<S>> {
        let from = self.current_state(model)?;
        Ok(self.transitions.allowed_from(from))
    }

    /// Rows in `state`, as a query you can keep building on.
    pub fn where_state(&self, state: S) -> Builder<M> {
        laravel::model::__query::<M>().filter(self.column.eq(state.name().to_string()))
    }

    /// Rows in any of `states`, as a query you can keep building
    /// on. An empty list matches no rows.
    pub fn where_state_in(&self, states: &[S]) -> Builder<M> {
        let names: Vec<String> = states
            .iter()
            .map(|state| state.name().to_string())
            .collect();
        laravel::model::__query::<M>().filter(self.column.is_in(names))
    }

    /// Rows not in `state`, as a query you can keep building on.
    pub fn where_state_not(&self, state: S) -> Builder<M> {
        laravel::model::__query::<M>().filter(self.column.ne(state.name().to_string()))
    }

    /// Set or validate the state on a create. Call from
    /// `Hooks::creating`.
    ///
    /// A create that does not set the column starts in the initial
    /// state. A create that sets it must name a declared state, and
    /// under strict initial states (the default) that state must be
    /// the initial one.
    ///
    /// # Errors
    ///
    /// Fails when the set value is unknown or is not the initial
    /// state under strict rules; the error stops the insert.
    pub fn creating(&self, draft: &mut Draft<M>) -> ModelStatesResult<()> {
        self.validate()?;
        match draft.get(self.column) {
            None => {
                draft.set(self.column, self.initial.name().to_string());
                Ok(())
            }
            Some(raw) => {
                let state = S::from_name(raw).ok_or_else(|| ModelStatesError::unknown(raw))?;
                if self.strict_initial && state != self.initial {
                    return Err(ModelStatesError::InitialStateNotAllowed {
                        state: state.name().to_string(),
                        initial: self.initial.name().to_string(),
                    });
                }
                Ok(())
            }
        }
    }

    /// Validate a direct state change made through a model update.
    /// Call from `Hooks::updating` so assigning the column and
    /// saving cannot bypass the transition map:
    ///
    /// ```ignore
    /// async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
    ///     Self::state_field().updating(changes)?;
    ///     Ok(())
    /// }
    /// ```
    ///
    /// Guards and hooks do not run for a direct update; use
    /// [`transition_to`](StateField::transition_to) when they
    /// should.
    ///
    /// # Errors
    ///
    /// Fails when the old or new value is not a declared state, or
    /// when the change is not an allowed transition.
    pub fn updating(&self, changes: &Changes<M>) -> ModelStatesResult<()> {
        self.validate()?;
        if !changes.has(self.column) {
            return Ok(());
        }
        let old_raw = changes.old(self.column);
        let new_raw = changes.new(self.column);
        if old_raw == new_raw {
            return Ok(());
        }
        let from = S::from_name(old_raw).ok_or_else(|| ModelStatesError::unknown(old_raw))?;
        let to = S::from_name(new_raw).ok_or_else(|| ModelStatesError::unknown(new_raw))?;
        if self.transitions.can(from, to) {
            Ok(())
        } else {
            Err(self.invalid_transition(from, to))
        }
    }

    /// Move the model to `to`, if the machine allows it.
    ///
    /// The write is a compare-and-swap inside a transaction: the row
    /// is updated only while it still holds the state the model was
    /// loaded in, so two racing transitions cannot both win. The
    /// loser gets
    /// [`ConcurrentTransition`](ModelStatesError::ConcurrentTransition)
    /// and writes nothing. On success the model's own state field is
    /// updated; on any failure it is left exactly as loaded.
    ///
    /// # Errors
    ///
    /// Fails when the transition is not allowed, a guard or hook
    /// refuses, the stored value is unknown, the row changed state
    /// concurrently or was deleted, or the query fails.
    pub async fn transition_to(&self, model: &mut M, to: S) -> ModelStatesResult<Transition<S>> {
        self.transition(model, to, false).await
    }

    /// Move the model to `to` without checking the
    /// allowed-transition map. Guards, hooks, the allowlist, and
    /// the compare-and-swap still apply. For admin corrections and
    /// data fixes; name the call site accordingly. Forcing to the
    /// current state is a no-op that runs no hooks.
    ///
    /// # Errors
    ///
    /// Fails the same way
    /// [`transition_to`](StateField::transition_to) does, apart
    /// from the map check.
    pub async fn force_transition_to(
        &self,
        model: &mut M,
        to: S,
    ) -> ModelStatesResult<Transition<S>> {
        self.transition(model, to, true).await
    }

    /// Put a row whose stored value is not a declared state back
    /// into a known state. This is the repair path for a value
    /// written by hand, an import, or a state that was removed from
    /// the enum. It bypasses the map, guards, and hooks, because
    /// there is no known `from` state to hand them, but the write is
    /// still a compare-and-swap on the exact stored value. Returns
    /// whether the stored value changed.
    ///
    /// # Errors
    ///
    /// Fails when the row changed concurrently or was deleted, or
    /// when the query fails.
    pub async fn repair_state(&self, model: &mut M, to: S) -> ModelStatesResult<bool> {
        self.validate()?;
        self.validate_target(to)?;
        let raw = self.column.get(model).clone();
        if raw == to.name() {
            return Ok(false);
        }
        // Repair is only for a stored value that is not a declared
        // state. A known state must move through the transition
        // map (or `force_transition_to`): repair must not become a
        // guard/hook bypass for ordinary rows.
        if S::from_name(&raw).is_some() {
            return Err(ModelStatesError::InvalidDefinition(format!(
                "repair_state only repairs an unknown stored state; \
                 `{}` is a declared state, use transition_to or force_transition_to",
                truncate(&raw)
            )));
        }
        let key = M::META.key.get(model).clone();
        let field = self.clone();
        let raw_for_write = raw.clone();
        transact::<M, _, _, _>(move || {
            let field = field.clone();
            let key = key.clone();
            let raw = raw_for_write.clone();
            async move {
                let updated = cas_update::<M, S>(&field, &key, &raw, to).await?;
                if updated != 1 {
                    return Err(field.concurrent_or_missing(&key, &raw).await);
                }
                Ok(())
            }
        })
        .await?;
        *self.column.__get_mut(model) = to.name().to_string();
        Ok(true)
    }

    fn validate_target(&self, to: S) -> ModelStatesResult<()> {
        if S::all().contains(&to) {
            Ok(())
        } else {
            Err(ModelStatesError::InvalidDefinition(format!(
                "state `{}` is not in the allowlist `all()`",
                to.name()
            )))
        }
    }

    fn invalid_transition(&self, from: S, to: S) -> ModelStatesError {
        ModelStatesError::InvalidTransition {
            from: from.name().to_string(),
            to: to.name().to_string(),
            allowed: self
                .transitions
                .allowed_from(from)
                .iter()
                .map(|state| state.name().to_string())
                .collect(),
        }
    }

    async fn concurrent_or_missing(&self, key: &M::Key, expected_raw: &str) -> ModelStatesError {
        match fresh_row::<M>(key).await {
            Ok(Some(row)) => ModelStatesError::ConcurrentTransition {
                expected: truncate(expected_raw),
                actual: truncate(self.column.get(&row)),
            },
            Ok(None) => ModelStatesError::NotFound {
                key: key.to_string(),
            },
            Err(error) => error,
        }
    }

    async fn transition(
        &self,
        model: &mut M,
        to: S,
        force: bool,
    ) -> ModelStatesResult<Transition<S>> {
        self.validate()?;
        self.validate_target(to)?;
        let raw = self.column.get(model).clone();
        let from = S::from_name(&raw).ok_or_else(|| ModelStatesError::unknown(&raw))?;
        if from == to && force && !self.transitions.can(from, to) {
            return Ok(Transition {
                from,
                to,
                changed: false,
                forced: true,
            });
        }
        if !force && !self.transitions.can(from, to) {
            return Err(self.invalid_transition(from, to));
        }

        let key = M::META.key.get(model).clone();
        let snapshot = model.clone();
        let field = self.clone();
        let result = transact_with_committed::<M, S, _, _>(self.clone(), from, to, move || {
            let field = field.clone();
            let key = key.clone();
            let raw = raw.clone();
            let snapshot = snapshot.clone();
            async move {
                for guard in &field.hooks.guards {
                    guard(&snapshot, from, to).map_err(|message| {
                        ModelStatesError::GuardRejected {
                            from: from.name().to_string(),
                            to: to.name().to_string(),
                            message: clean_message(&message),
                        }
                    })?;
                }
                for hook in &field.hooks.before {
                    hook(snapshot.clone(), from, to).await.map_err(|message| {
                        ModelStatesError::HookFailed {
                            phase: "before",
                            message: clean_message(&message),
                        }
                    })?;
                }
                let updated = cas_update::<M, S>(&field, &key, &raw, to).await?;
                if updated != 1 {
                    return Err(field.concurrent_or_missing(&key, &raw).await);
                }
                let mut after_model = snapshot.clone();
                *field.column.__get_mut(&mut after_model) = to.name().to_string();
                for hook in &field.hooks.after {
                    hook(after_model.clone(), from, to)
                        .await
                        .map_err(|message| ModelStatesError::HookFailed {
                            phase: "after",
                            message: clean_message(&message),
                        })?;
                }
                // A hook must not move, rewrite, or delete the row
                // behind the transition's back. Verify the row
                // still holds the state this transition wrote, or
                // roll everything back.
                match fresh_row::<M>(&key).await? {
                    Some(row) if field.column.get(&row) == to.name() => {}
                    Some(row) => {
                        return Err(ModelStatesError::ConcurrentTransition {
                            expected: to.name().to_string(),
                            actual: truncate(field.column.get(&row)),
                        });
                    }
                    None => {
                        return Err(ModelStatesError::NotFound {
                            key: key.to_string(),
                        });
                    }
                }
                Ok(after_model)
            }
        })
        .await;
        // The model is only updated once the transaction has
        // committed, so a rolled-back transition leaves it as
        // loaded. A committed-hook failure still committed, so the
        // model is updated before that error is returned.
        match &result {
            Ok(_) | Err(ModelStatesError::CommittedHookFailed { .. }) => {
                *self.column.__get_mut(model) = to.name().to_string();
            }
            Err(_) => {}
        }
        result?;
        Ok(Transition {
            from,
            to,
            changed: true,
            forced: force,
        })
    }
}

/// The compare-and-swap write: set the state only while the row
/// still holds `expected_raw`.
async fn cas_update<M: Model, S: State>(
    field: &StateField<M, S>,
    key: &M::Key,
    expected_raw: &str,
    to: S,
) -> ModelStatesResult<u64> {
    let updated = laravel::model::__query::<M>()
        .filter(col(M::META.key.name()).eq(key.clone()))
        .filter(field.column.eq(expected_raw.to_string()))
        .update_values(Values::new().set(field.column.name(), to.name().to_string()))
        .await?;
    Ok(updated)
}

async fn fresh_row<M: Model>(key: &M::Key) -> ModelStatesResult<Option<M>> {
    let row = laravel::model::__query::<M>()
        .filter(col(M::META.key.name()).eq(key.clone()))
        .first()
        .await?;
    Ok(row)
}

/// Run `operation` in a transaction on the model's connection,
/// retrying the whole operation when the database cancels it for a
/// deadlock or a lock it cannot get. The typed error survives the
/// round trip through the framework's transaction callback, which
/// only carries `laravel::Error`.
pub(crate) async fn transact<M, T, F, Fut>(operation: F) -> ModelStatesResult<T>
where
    M: Model,
    T: Send,
    F: Fn() -> Fut + Clone + Send,
    Fut: Future<Output = ModelStatesResult<T>> + Send,
{
    let connection = match M::META.connection {
        Some(name) => laravel::db::connection(name)?,
        None => laravel::db::default_connection()?,
    };
    let captured: Arc<Mutex<Option<ModelStatesError>>> = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&captured);
    let result = connection
        .transaction_with_attempts(3, async move |_tx: &mut laravel::db::Transaction<'_>| {
            // Clear any typed error an earlier attempt captured, so a
            // retry that fails differently reports its own failure.
            if let Ok(mut guard) = slot.lock() {
                *guard = None;
            }
            match operation().await {
                Ok(value) => Ok(value),
                Err(error) => {
                    if let Ok(mut guard) = slot.lock() {
                        *guard = Some(error.clone());
                    }
                    Err(laravel::Error::from(error))
                }
            }
        })
        .await;
    match result {
        Ok(value) => Ok(value),
        Err(error) => match captured.lock().ok().and_then(|mut guard| guard.take()) {
            Some(typed) => Err(typed),
            None => Err(ModelStatesError::Database(error)),
        },
    }
}

/// Like [`transact`], and registers the field's committed hooks
/// with the transaction's `after_commit` once the operation has
/// succeeded inside the transaction. The operation returns the
/// model as it stands after the transition, which is what the
/// committed hooks receive. A committed hook failure is captured as
/// a typed error so the caller can tell "committed, but the hook
/// failed" apart from a rolled-back transition.
async fn transact_with_committed<M, S, F, Fut>(
    field: StateField<M, S>,
    from: S,
    to: S,
    operation: F,
) -> ModelStatesResult<M>
where
    M: Model,
    S: State,
    F: Fn() -> Fut + Clone + Send,
    Fut: Future<Output = ModelStatesResult<M>> + Send,
{
    let connection = match M::META.connection {
        Some(name) => laravel::db::connection(name)?,
        None => laravel::db::default_connection()?,
    };
    let captured: Arc<Mutex<Option<ModelStatesError>>> = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&captured);
    let result = connection
        .transaction_with_attempts(3, async move |tx: &mut laravel::db::Transaction<'_>| {
            if let Ok(mut guard) = slot.lock() {
                *guard = None;
            }
            match operation().await {
                Ok(after_model) => {
                    if !field.hooks.committed.is_empty() {
                        let hooks = field.hooks.committed.clone();
                        let hook_slot = Arc::clone(&slot);
                        let hook_model = after_model.clone();
                        tx.after_commit(async move || {
                            for hook in &hooks {
                                if let Err(message) = hook(hook_model.clone(), from, to).await {
                                    let error = ModelStatesError::CommittedHookFailed {
                                        message: clean_message(&message),
                                    };
                                    if let Ok(mut guard) = hook_slot.lock() {
                                        *guard = Some(error.clone());
                                    }
                                    return Err(laravel::Error::from(error));
                                }
                            }
                            Ok(())
                        })
                        .await?;
                    }
                    Ok(after_model)
                }
                Err(error) => {
                    if let Ok(mut guard) = slot.lock() {
                        *guard = Some(error.clone());
                    }
                    Err(laravel::Error::from(error))
                }
            }
        })
        .await;
    match result {
        Ok(value) => Ok(value),
        Err(error) => match captured.lock().ok().and_then(|mut guard| guard.take()) {
            Some(typed) => Err(typed),
            None => Err(ModelStatesError::Database(error)),
        },
    }
}
