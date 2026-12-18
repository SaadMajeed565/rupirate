//! Per-model ordering rules: which column holds the order, which
//! rows form one sequence, and where the sequence starts.

use laravel::model::{Column, Model};

use crate::error::{SortableError, SortableResult};
use crate::scope::OrderScope;

/// A model's ordering rules, declared once in its
/// [`Sortable`](crate::Sortable) implementation.
///
/// ```ignore
/// impl Sortable for Task {
///     fn sortable_options() -> SortableOptions<Self> {
///         SortableOptions::create(Task::order_column)
///             .within(OrderScope::by(Task::project_id))
///     }
/// }
/// ```
///
/// The order column is a typed `i64` column, so it cannot name a
/// column the model does not have. Add the column in a migration,
/// with an index over the scope columns and the order column:
///
/// ```ignore
/// table.big_integer("order_column").default(0);
/// table.index(["project_id", "order_column"]);
/// ```
///
/// A unique index over the same columns is safe: rewrites move rows
/// through temporary values first, so no intermediate state collides.
/// With a unique index, two creates racing for the same next value
/// make the loser fail instead of duplicating a position; without
/// one, the next move or renumber repairs the duplicate.
pub struct SortableOptions<M: Model> {
    order_column: Column<M, i64>,
    scope: OrderScope<M>,
    sort_when_creating: bool,
    starting_at: i64,
}

impl<M: Model> Clone for SortableOptions<M> {
    fn clone(&self) -> Self {
        Self {
            order_column: self.order_column,
            scope: self.scope.clone(),
            sort_when_creating: self.sort_when_creating,
            starting_at: self.starting_at,
        }
    }
}

impl<M: Model> SortableOptions<M> {
    /// Order by `order_column`, across the whole table, sorting new
    /// rows on create, starting at `1`. Chain the other methods to
    /// change any of that.
    #[must_use]
    pub fn create(order_column: Column<M, i64>) -> Self {
        Self {
            order_column,
            scope: OrderScope::whole_table(),
            sort_when_creating: true,
            starting_at: 1,
        }
    }

    /// Keep one sequence per scope instead of one per table, such as
    /// one sequence per project. See [`OrderScope`].
    #[must_use]
    pub fn within(mut self, scope: OrderScope<M>) -> Self {
        self.scope = scope;
        self
    }

    /// Do not assign an order value on create. The row keeps whatever
    /// the create set (or the column default) until a move or a
    /// reorder places it. Upstream's `sort_when_creating = false`.
    #[must_use]
    pub fn do_not_sort_when_creating(mut self) -> Self {
        self.sort_when_creating = false;
        self
    }

    /// The order value the first row of a scope gets, and the value
    /// every dense rewrite starts from. The default is `1`; use `0`
    /// for zero-based positions.
    #[must_use]
    pub fn starting_at(mut self, starting_at: i64) -> Self {
        self.starting_at = starting_at;
        self
    }

    /// The column that holds the order value.
    #[must_use]
    pub fn order_column(&self) -> Column<M, i64> {
        self.order_column
    }

    /// The order column's name.
    #[must_use]
    pub fn order_column_name(&self) -> &'static str {
        self.order_column.name()
    }

    /// The scope one sequence lives in.
    #[must_use]
    pub fn scope(&self) -> &OrderScope<M> {
        &self.scope
    }

    /// Whether new rows are placed at the end of their scope on
    /// create.
    #[must_use]
    pub fn sorts_when_creating(&self) -> bool {
        self.sort_when_creating
    }

    /// The first order value of a scope.
    #[must_use]
    pub fn starting_value(&self) -> i64 {
        self.starting_at
    }

    /// Check the options against the model's columns. Every operation
    /// runs this before its first query, so a bad declaration fails
    /// with a clear message instead of a database error.
    ///
    /// # Errors
    ///
    /// Fails when the order column is the model's key, when a scope
    /// column is the order column, or when a named column is not a
    /// column of the model.
    pub fn validate(&self) -> SortableResult<()> {
        let order = self.order_column.name();
        if order == M::META.key.name() {
            return Err(SortableError::InvalidOptions(format!(
                "the order column `{order}` is the key of model `{}`; \
                 ordering by key needs no order column",
                M::META.name
            )));
        }
        if !M::META.columns.iter().any(|field| field.name == order) {
            return Err(SortableError::InvalidOptions(format!(
                "`{order}` is not a column of model `{}`",
                M::META.name
            )));
        }
        for column in self.scope.columns() {
            if column == order {
                return Err(SortableError::InvalidOptions(format!(
                    "the order scope compares the order column `{order}` itself"
                )));
            }
            if !M::META.columns.iter().any(|field| field.name == column) {
                return Err(SortableError::InvalidOptions(format!(
                    "order scope column `{column}` is not a column of model `{}`",
                    M::META.name
                )));
            }
        }
        Ok(())
    }
}
