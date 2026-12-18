//! Sortable - ordered models with an order column.
//!
//! A model implements [`Sortable`] with its [`SortableOptions`]
//! (order column, optional [`OrderScope`], starting value) and calls
//! `sort_creating` from its `Hooks`, so new rows land at the end of
//! their scope. Moves - up, down, to start, to end, to a position,
//! swap - and the drag-and-drop [`Sortable::reorder_scope`] run in a
//! transaction, validate against the scope as it is when read, and
//! rewrite the scope densely, so gaps and duplicates never
//! accumulate and two racing reorders cannot corrupt the sequence.
//! In the shape of Spatie's `eloquent-sortable`, rebuilt on Laravel
//! Rust's model hooks and query builder.

pub mod config;
pub mod error;
pub mod options;
pub mod ordering;
pub mod provider;
pub mod scope;
pub mod sortable;

pub use config::SortableConfig;
pub use error::{SortableError, SortableResult};
pub use options::SortableOptions;
pub use ordering::{Ordering, MAX_REORDER_IDS};
pub use provider::SortableServiceProvider;
pub use scope::{OrderScope, ScopeColumnValue, ScopeValue};
pub use sortable::Sortable;
