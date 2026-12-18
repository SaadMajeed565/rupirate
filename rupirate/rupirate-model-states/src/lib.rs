//! Model states - typed state machines on model columns.
//!
//! A model declares its states as a Rust enum implementing
//! [`State`], its allowed moves as a [`Transitions`] map, and the
//! two together as a [`StateField`] through [`HasStates`]. New rows
//! start in the initial state, direct assignments are checked
//! against the map, and `transition_to` writes with a
//! compare-and-swap inside a transaction, so an invalid transition
//! is refused atomically and two racing transitions cannot both
//! win. Guards veto, before and after hooks run inside the
//! transaction and roll back with it, and committed hooks run after
//! the commit for external side effects. In the shape of Spatie's
//! `laravel-model-states`, rebuilt natively in Rust on Laravel
//! Rust's model hooks and transactions, with typed states instead of
//! state class names in configuration.

pub mod config;
pub mod error;
pub mod field;
pub mod has_states;
pub mod hooks;
pub mod provider;
pub mod state;
pub mod transitions;

pub use config::ModelStatesConfig;
pub use error::{ModelStatesError, ModelStatesResult};
pub use field::{StateField, States, Transition};
pub use has_states::HasStates;
pub use hooks::{Guard, TransitionFuture, TransitionHook, TransitionHooks};
pub use provider::ModelStatesServiceProvider;
pub use state::State;
pub use transitions::Transitions;
