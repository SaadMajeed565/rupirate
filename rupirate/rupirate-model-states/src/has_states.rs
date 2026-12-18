//! The `HasStates` trait a model implements.

use std::future::Future;

use laravel::db::Builder;
use laravel::model::{Changes, Draft, Model};

use crate::error::ModelStatesResult;
use crate::field::{StateField, Transition};
use crate::state::State;

/// A model with a state machine on one column.
///
/// Implement `state_field`, then call `states_creating` from the
/// model's `Hooks` so new rows start in the initial state, and
/// `states_updating` so a direct assignment cannot bypass the
/// transition map:
///
/// ```ignore
/// #[model(hooks)]
/// pub struct Order {
///     pub id: i64,
///     pub state: String,
///     pub total: i64,
/// }
///
/// impl HasStates for Order {
///     type State = OrderState;
///
///     fn state_field() -> StateField<Self, OrderState> {
///         StateField::new(
///             Order::state,
///             OrderState::Pending,
///             Transitions::new()
///                 .allow(OrderState::Pending, OrderState::Paid)
///                 .allow(OrderState::Paid, OrderState::Shipped),
///         )
///     }
/// }
///
/// impl Hooks for Order {
///     async fn creating(order: &mut Draft<Self>) -> laravel::Result<()> {
///         Order::states_creating(order)
///     }
///
///     async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
///         Order::states_updating(changes)
///     }
/// }
/// ```
///
/// Then move orders with `order.transition_to(OrderState::Paid).await?`.
/// A model with a second machine keeps that [`StateField`] as a
/// plain value and calls its methods directly.
///
/// Writes through a query (`Order::query().filter(..).update(..)`,
/// `insert`, `upsert`) run no hooks in Laravel Rust, so they bypass
/// the machine. Transition through this trait, or accept that query
/// writes are an admin path.
pub trait HasStates: Model {
    /// The state enum for this model's machine.
    type State: State;

    /// The model's state field definition.
    fn state_field() -> StateField<Self, Self::State>;

    /// Set or validate the state on a create. Call from
    /// `Hooks::creating`.
    ///
    /// # Errors
    ///
    /// Fails when the create sets an unknown state, or a
    /// non-initial state under strict initial states. The error
    /// stops the insert.
    fn states_creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        Self::state_field().creating(draft)?;
        Ok(())
    }

    /// Validate a direct state change on a model update. Call from
    /// `Hooks::updating`.
    ///
    /// # Errors
    ///
    /// Fails when the change is not an allowed transition or names
    /// an unknown state. The error stops the update.
    fn states_updating(changes: &Changes<Self>) -> laravel::Result<()> {
        Self::state_field().updating(changes)?;
        Ok(())
    }

    /// The model's current state.
    ///
    /// # Errors
    ///
    /// Fails when the stored value is not a declared state.
    fn current_state(&self) -> ModelStatesResult<Self::State> {
        Self::state_field().current_state(self)
    }

    /// Whether the model is in `state`.
    #[must_use]
    fn is_in_state(&self, state: Self::State) -> bool {
        Self::state_field().is_in_state(self, state)
    }

    /// Whether the model can move to `to` from its loaded state.
    /// Guards, hooks, and races can still refuse the real
    /// transition.
    ///
    /// # Errors
    ///
    /// Fails when the stored value is not a declared state.
    fn can_transition_to(&self, to: Self::State) -> ModelStatesResult<bool> {
        Self::state_field().can_transition_to(self, to)
    }

    /// The states the model can move to next.
    ///
    /// # Errors
    ///
    /// Fails when the stored value is not a declared state.
    fn allowed_next_states(&self) -> ModelStatesResult<Vec<Self::State>> {
        Self::state_field().allowed_next_states(self)
    }

    /// Rows in `state`, as a query you can keep building on.
    fn where_state(state: Self::State) -> Builder<Self> {
        Self::state_field().where_state(state)
    }

    /// Rows in any of `states`, as a query you can keep building
    /// on.
    fn where_state_in(states: &[Self::State]) -> Builder<Self> {
        Self::state_field().where_state_in(states)
    }

    /// Move the model to `to`, if the machine allows it. See
    /// [`StateField::transition_to`].
    ///
    /// # Errors
    ///
    /// Fails when the transition is not allowed, a guard or hook
    /// refuses, or the row changed state concurrently.
    fn transition_to(
        &mut self,
        to: Self::State,
    ) -> impl Future<Output = ModelStatesResult<Transition<Self::State>>> + Send + '_ {
        let field = Self::state_field();
        async move { field.transition_to(self, to).await }
    }

    /// Move the model to `to` without checking the
    /// allowed-transition map. See
    /// [`StateField::force_transition_to`].
    ///
    /// # Errors
    ///
    /// Fails the same way `transition_to` does, apart from the map
    /// check.
    fn force_transition_to(
        &mut self,
        to: Self::State,
    ) -> impl Future<Output = ModelStatesResult<Transition<Self::State>>> + Send + '_ {
        let field = Self::state_field();
        async move { field.force_transition_to(self, to).await }
    }
}
