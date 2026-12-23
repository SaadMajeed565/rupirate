//! The `Sortable` trait a model implements to be ordered.

use std::future::Future;

use laravel::db::Builder;
use laravel::model::{Column, Draft, Model};

use crate::error::SortableResult;
use crate::options::SortableOptions;
use crate::ordering::{self, Move};

/// A model whose rows keep an explicit order: tasks in a project,
/// menu items, gallery images.
///
/// Implement `sortable_options`, then call `sort_creating` from the
/// model's `Hooks` so new rows land at the end of their scope. The
/// framework runs `Hooks` on every single-model create, which is
/// where placement belongs:
///
/// ```ignore
/// #[model(hooks)]
/// pub struct Task {
///     pub id: i64,
///     pub project_id: i64,
///     pub title: String,
///     pub order_column: i64,
/// }
///
/// impl Sortable for Task {
///     fn sortable_options() -> SortableOptions<Self> {
///         SortableOptions::create(Task::order_column)
///             .within(OrderScope::by(Task::project_id))
///     }
/// }
///
/// impl Hooks for Task {
///     async fn creating(task: &mut Draft<Self>) -> laravel::Result<()> {
///         Task::sort_creating(task).await
///     }
/// }
/// ```
///
/// Moves (`move_order_up`, `move_to_position`, `reorder_scope`, and
/// friends) run in a transaction, validate against the scope as it
/// is when the transaction reads it, and rewrite the scope densely,
/// so gaps and duplicates never accumulate. Each move updates the
/// model's own order field to its new value.
///
/// Writes through a query (`Task::query().filter(..).update(..)`,
/// `insert`, `upsert`) run no hooks in Laravel Rust, so they place
/// no rows either. Place those rows with a reorder, or set the order
/// column yourself.
pub trait Sortable: Model {
    /// The model's ordering rules.
    fn sortable_options() -> SortableOptions<Self>;

    /// Place a new row at the end of its scope. Call from
    /// `Hooks::creating`.
    ///
    /// A create that sets the order column itself keeps its value,
    /// and a model that opted out with
    /// [`SortableOptions::do_not_sort_when_creating`] is left alone.
    ///
    /// # Errors
    ///
    /// Fails when the scope cannot be read from the draft, when the
    /// order values would overflow, or when the query fails; the
    /// error stops the insert.
    fn sort_creating(
        draft: &mut Draft<Self>,
    ) -> impl Future<Output = laravel::Result<()>> + Send + '_ {
        async move {
            let options = Self::sortable_options();
            if !options.sorts_when_creating() {
                return Ok(());
            }
            if draft.get(options.order_column()).is_some() {
                return Ok(());
            }
            let conditions = options.scope().conditions_for_draft(draft)?;
            let value = ordering::next_order_value(&options, &conditions).await?;
            draft.set(options.order_column(), value);
            Ok(())
        }
    }

    /// The scope's rows in order, as a query you can keep building
    /// on. Upstream's `ordered` scope; the key breaks ties so
    /// duplicate order values still read stably.
    fn ordered() -> Builder<Self> {
        let options = Self::sortable_options();
        let mut query = laravel::model::__query::<Self>();
        // Fixed scope conditions apply, as in every other query;
        // for a `by` scope, filter to one sequence yourself.
        for condition in options.scope().fixed_conditions() {
            query = query.filter(condition);
        }
        query
            .order_by(laravel::db::col(options.order_column_name()).asc())
            .order_by(laravel::db::col(Self::META.key.name()).asc())
    }

    /// The scope's rows in reverse order. Upstream's
    /// `ordered('desc')`.
    fn ordered_desc() -> Builder<Self> {
        let options = Self::sortable_options();
        let mut query = laravel::model::__query::<Self>();
        for condition in options.scope().fixed_conditions() {
            query = query.filter(condition);
        }
        query
            .order_by(laravel::db::col(options.order_column_name()).desc())
            .order_by(laravel::db::col(Self::META.key.name()).desc())
    }

    /// The order value currently on the model. This is the loaded
    /// value; another request may have moved the row since.
    fn order_value(&self) -> i64 {
        *Self::sortable_options().order_column().get(self)
    }

    /// Move the row one place up. Returns `false` when it is already
    /// first. Upstream's `moveOrderUp`.
    ///
    /// # Errors
    ///
    /// Fails when the row is no longer in its scope, or when the
    /// query fails.
    fn move_order_up(&mut self) -> impl Future<Output = SortableResult<bool>> + Send + '_ {
        movement(self, Move::Up)
    }

    /// Move the row one place down. Returns `false` when it is
    /// already last. Upstream's `moveOrderDown`.
    ///
    /// # Errors
    ///
    /// Fails when the row is no longer in its scope, or when the
    /// query fails.
    fn move_order_down(&mut self) -> impl Future<Output = SortableResult<bool>> + Send + '_ {
        movement(self, Move::Down)
    }

    /// Move the row to the start of its scope. Returns `false` when
    /// it is already first. Upstream's `moveToStart`.
    ///
    /// # Errors
    ///
    /// Fails when the row is no longer in its scope, or when the
    /// query fails.
    fn move_to_start(&mut self) -> impl Future<Output = SortableResult<bool>> + Send + '_ {
        movement(self, Move::Start)
    }

    /// Move the row to the end of its scope. Returns `false` when it
    /// is already last. Upstream's `moveToEnd`.
    ///
    /// # Errors
    ///
    /// Fails when the row is no longer in its scope, or when the
    /// query fails.
    fn move_to_end(&mut self) -> impl Future<Output = SortableResult<bool>> + Send + '_ {
        movement(self, Move::End)
    }

    /// Move the row to a 1-based `position` in its scope, shifting
    /// the rows between. Returns `false` when it is already there.
    ///
    /// A position outside `1..=count` is an error, never clamped:
    /// a client working from a stale list should learn that, not
    /// silently drop the row at an end.
    ///
    /// # Errors
    ///
    /// Fails with [`InvalidPosition`](crate::SortableError::InvalidPosition)
    /// for an out-of-range position, when the row is no longer in
    /// its scope, or when the query fails.
    fn move_to_position(
        &mut self,
        position: i64,
    ) -> impl Future<Output = SortableResult<bool>> + Send + '_ {
        movement(self, Move::Position(position))
    }

    /// Swap places with `other`, which must be in the same scope.
    /// Both models' order fields are updated. Returns `false` when
    /// swapping a row with itself. Upstream's `swapOrder`.
    ///
    /// # Errors
    ///
    /// Fails when either row is not in the scope, or when the query
    /// fails.
    fn swap_order<'a>(
        &'a mut self,
        other: &'a mut Self,
    ) -> impl Future<Output = SortableResult<bool>> + Send + 'a {
        async move {
            let options = Self::sortable_options();
            let conditions = options.scope().conditions_for_model(self);
            let key = Self::META.key.get(self).clone();
            let other_key = Self::META.key.get(other).clone();
            let (moved, value, other_value) =
                ordering::move_row(options.clone(), conditions, key, Move::Swap(other_key)).await?;
            *options.order_column().__get_mut(self) = value;
            if let Some(other_value) = other_value {
                *options.order_column().__get_mut(other) = other_value;
            }
            Ok(moved)
        }
    }

    /// Reorder this row's whole scope from an explicit id list: the
    /// drag-and-drop endpoint. The list must be a permutation of the
    /// scope - every row exactly once - so a stale or partial list
    /// is refused whole instead of stranding rows. Returns how many
    /// rows the scope holds.
    ///
    /// # Errors
    ///
    /// Fails on duplicate, unknown, out-of-scope, or missing ids, or
    /// when the query fails. Nothing is written on failure.
    fn reorder_scope(
        &self,
        ids: Vec<Self::Key>,
    ) -> impl Future<Output = SortableResult<usize>> + Send + '_ {
        async move {
            let options = Self::sortable_options();
            let conditions = options.scope().conditions_for_model(self);
            ordering::reorder_scope(options, conditions, ids).await
        }
    }

    /// Rewrite this row's scope densely in its current sequence,
    /// repairing gaps and duplicates left by deletes or manual
    /// edits. Returns how many rows the scope holds.
    ///
    /// # Errors
    ///
    /// Fails when the query fails.
    fn renumber_scope(&self) -> impl Future<Output = SortableResult<usize>> + Send + '_ {
        async move {
            let options = Self::sortable_options();
            let conditions = options.scope().conditions_for_model(self);
            ordering::renumber(options, conditions).await
        }
    }

    /// The row's 1-based position in its scope, read fresh, or
    /// `None` when the row is no longer in the scope.
    ///
    /// # Errors
    ///
    /// Fails when the query fails.
    fn order_position(&self) -> impl Future<Output = SortableResult<Option<usize>>> + Send + '_ {
        async move {
            let options = Self::sortable_options();
            let conditions = options.scope().conditions_for_model(self);
            let key = Self::META.key.get(self).clone();
            ordering::position(&options, &conditions, &key).await
        }
    }

    /// Whether the row is first in its scope.
    ///
    /// # Errors
    ///
    /// Fails when the query fails.
    fn is_first_in_order(&self) -> impl Future<Output = SortableResult<bool>> + Send + '_ {
        async move { Ok(self.order_position().await? == Some(1)) }
    }

    /// Whether the row is last in its scope.
    ///
    /// # Errors
    ///
    /// Fails when the query fails.
    fn is_last_in_order(&self) -> impl Future<Output = SortableResult<bool>> + Send + '_ {
        async move {
            Ok(self.next_in_order().await?.is_none() && self.order_position().await?.is_some())
        }
    }

    /// The row after this one in its scope, if any.
    ///
    /// # Errors
    ///
    /// Fails when the query fails.
    fn next_in_order(&self) -> impl Future<Output = SortableResult<Option<Self>>> + Send + '_ {
        async move {
            let options = Self::sortable_options();
            let conditions = options.scope().conditions_for_model(self);
            let key = Self::META.key.get(self).clone();
            ordering::neighbour(&options, &conditions, &key, 1).await
        }
    }

    /// The row before this one in its scope, if any.
    ///
    /// # Errors
    ///
    /// Fails when the query fails.
    fn previous_in_order(&self) -> impl Future<Output = SortableResult<Option<Self>>> + Send + '_ {
        async move {
            let options = Self::sortable_options();
            let conditions = options.scope().conditions_for_model(self);
            let key = Self::META.key.get(self).clone();
            ordering::neighbour(&options, &conditions, &key, -1).await
        }
    }

    /// Assign order values to the named rows in the given sequence,
    /// starting at the model's starting value. Upstream's
    /// `setNewOrder`.
    ///
    /// Rows not named are untouched, so this refuses when an
    /// untouched row already holds a value being assigned; name
    /// every row of the scope (or use
    /// [`reorder_scope`](Sortable::reorder_scope), which checks
    /// exactly that). A model whose scope reads values from a row
    /// cannot use this: there is no row to read from, so use
    /// `reorder_scope` on a model in the scope.
    ///
    /// # Errors
    ///
    /// Fails on empty, duplicate, or unknown ids, on a value
    /// conflict, or when the query fails. Nothing is written on
    /// failure.
    fn set_new_order(ids: Vec<Self::Key>) -> impl Future<Output = SortableResult<usize>> + Send {
        async move {
            let options = Self::sortable_options();
            let starting_at = options.starting_value();
            ordering::set_new_order(options, ids, starting_at).await
        }
    }

    /// [`set_new_order`](Sortable::set_new_order) starting at an
    /// explicit value. A
    /// start past the current maximum places a partial list after
    /// everything else without conflicts.
    ///
    /// # Errors
    ///
    /// Fails the same way `set_new_order` does.
    fn set_new_order_starting_at(
        ids: Vec<Self::Key>,
        starting_at: i64,
    ) -> impl Future<Output = SortableResult<usize>> + Send {
        async move { ordering::set_new_order(Self::sortable_options(), ids, starting_at).await }
    }

    /// [`set_new_order`](Sortable::set_new_order) keyed by a custom
    /// column instead of the model key: reorder by slug, uuid, or any
    /// unique column.
    ///
    /// # Errors
    ///
    /// Fails on empty, duplicate, or unknown values, when the
    /// column is the order column, on a value conflict, or when the
    /// query fails.
    fn set_new_order_by<T>(
        column: Column<Self, T>,
        values: Vec<T>,
    ) -> impl Future<Output = SortableResult<usize>> + Send
    where
        T: Clone
            + Eq
            + std::hash::Hash
            + std::fmt::Display
            + laravel::db::IntoExpr
            + Send
            + Sync
            + 'static,
    {
        async move {
            let options = Self::sortable_options();
            let starting_at = options.starting_value();
            ordering::set_new_order_by(options, column, values, starting_at).await
        }
    }
}

/// The shared body of the move methods.
async fn movement<M: Sortable>(model: &mut M, movement: Move<M::Key>) -> SortableResult<bool> {
    let options = M::sortable_options();
    let conditions = options.scope().conditions_for_model(model);
    let key = M::META.key.get(model).clone();
    let (moved, value, _) = ordering::move_row(options.clone(), conditions, key, movement).await?;
    *options.order_column().__get_mut(model) = value;
    Ok(moved)
}
