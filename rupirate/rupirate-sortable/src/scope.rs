//! Limiting an ordering to part of a table: one parent, one
//! category, one tenant. Rows only ever move within their scope.

use std::sync::Arc;

use laravel::db::{col, Condition};
use laravel::model::{Column, Draft, Model};

/// A value an order scope compares a column against.
///
/// Scope values are always bound as query parameters, never spliced
/// into SQL, so a category id or tenant name from user input cannot
/// inject anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeValue {
    /// A text column value.
    Text(String),
    /// An integer column value.
    Integer(i64),
    /// A boolean column value.
    Boolean(bool),
    /// The column is NULL.
    Null,
}

impl ScopeValue {
    fn condition(&self, column: &str) -> Condition {
        match self {
            Self::Text(value) => col(column).eq(value.clone()),
            Self::Integer(value) => col(column).eq(*value),
            Self::Boolean(value) => col(column).eq(*value),
            Self::Null => col(column).is_null(),
        }
    }
}

/// A column type a scope can read from a model or a draft.
pub trait ScopeColumnValue: Clone + Send + Sync + 'static {
    /// The scope value for this column value.
    fn scope_value(&self) -> ScopeValue;
}

impl ScopeColumnValue for String {
    fn scope_value(&self) -> ScopeValue {
        ScopeValue::Text(self.clone())
    }
}

impl ScopeColumnValue for i64 {
    fn scope_value(&self) -> ScopeValue {
        ScopeValue::Integer(*self)
    }
}

impl ScopeColumnValue for i32 {
    fn scope_value(&self) -> ScopeValue {
        ScopeValue::Integer(i64::from(*self))
    }
}

impl ScopeColumnValue for bool {
    fn scope_value(&self) -> ScopeValue {
        ScopeValue::Boolean(*self)
    }
}

impl<T: ScopeColumnValue> ScopeColumnValue for Option<T> {
    fn scope_value(&self) -> ScopeValue {
        self.as_ref().map_or(ScopeValue::Null, T::scope_value)
    }
}

/// The part of a table inside which rows are ordered.
///
/// By default a model is ordered across its whole table. Scope it
/// when each parent or category keeps its own sequence, the way
/// upstream's `buildSortQuery` group scoping does:
///
/// ```ignore
/// SortableOptions::create(Task::order_column)
///     .within(OrderScope::by(Task::project_id))
/// ```
///
/// [`OrderScope::by`] reads the value from the row being moved or
/// created, so each project gets its own sequence and a move can
/// never cross into another project. [`OrderScope::where_eq`] pins a
/// column to a fixed value instead, such as only published rows.
/// Combine them with [`OrderScope::and_by`] and
/// [`OrderScope::and_where_eq`].
///
/// Column names come from typed model columns and are checked against
/// the model's columns before any query runs, so a scope cannot name
/// a column the model does not have.
pub struct OrderScope<M> {
    rules: Vec<ScopeRule<M>>,
}

impl<M> Clone for OrderScope<M> {
    fn clone(&self) -> Self {
        Self {
            rules: self.rules.clone(),
        }
    }
}

type FromModel<M> = Arc<dyn Fn(&M) -> ScopeValue + Send + Sync>;
type FromDraft<M> = Arc<dyn Fn(&Draft<M>) -> Option<ScopeValue> + Send + Sync>;

enum ScopeRule<M> {
    /// Compare the column against the value on the row itself. The
    /// accessors are type-erased closures over the typed column, so
    /// one scope can mix columns of different types.
    FromRow {
        column: &'static str,
        from_model: FromModel<M>,
        from_draft: FromDraft<M>,
    },
    /// Compare the column against a fixed value.
    Fixed {
        column: &'static str,
        value: ScopeValue,
    },
}

// Manual, so cloning a scope does not require `M: Clone`.
impl<M> Clone for ScopeRule<M> {
    fn clone(&self) -> Self {
        match self {
            Self::FromRow {
                column,
                from_model,
                from_draft,
            } => Self::FromRow {
                column,
                from_model: Arc::clone(from_model),
                from_draft: Arc::clone(from_draft),
            },
            Self::Fixed { column, value } => Self::Fixed {
                column,
                value: value.clone(),
            },
        }
    }
}

impl<M: Model> OrderScope<M> {
    /// The whole table is one sequence. This is the default; you only
    /// need it to say so explicitly.
    #[must_use]
    pub fn whole_table() -> Self {
        Self { rules: Vec::new() }
    }

    /// Scope ordering by the row's own value of `column`, such as its
    /// `project_id`. On create, the create must set that column; a
    /// scope column missing from the draft fails the create rather
    /// than silently ordering against the whole table.
    #[must_use]
    pub fn by<T: ScopeColumnValue>(column: Column<M, T>) -> Self {
        Self {
            rules: vec![Self::from_row(column)],
        }
    }

    /// Scope ordering to rows where `column` equals `value`, such as
    /// only published posts. Rows outside the fixed value are never
    /// renumbered by a move inside it.
    #[must_use]
    pub fn where_eq<T: ScopeColumnValue>(column: Column<M, T>, value: T) -> Self {
        Self {
            rules: vec![ScopeRule::Fixed {
                column: column.name(),
                value: value.scope_value(),
            }],
        }
    }

    /// Add another row-value column to the scope.
    #[must_use]
    pub fn and_by<T: ScopeColumnValue>(mut self, column: Column<M, T>) -> Self {
        self.rules.push(Self::from_row(column));
        self
    }

    /// Add another fixed column value to the scope.
    #[must_use]
    pub fn and_where_eq<T: ScopeColumnValue>(mut self, column: Column<M, T>, value: T) -> Self {
        self.rules.push(ScopeRule::Fixed {
            column: column.name(),
            value: value.scope_value(),
        });
        self
    }

    fn from_row<T: ScopeColumnValue>(column: Column<M, T>) -> ScopeRule<M> {
        ScopeRule::FromRow {
            column: column.name(),
            // `Column::get` is the framework's own accessor for a
            // typed column; it is hidden from the docs because
            // application code reads fields directly, but a generic
            // package has no field to read.
            from_model: Arc::new(move |model| column.get(model).scope_value()),
            from_draft: Arc::new(move |draft| draft.get(column).map(T::scope_value)),
        }
    }

    /// Whether this scope covers the whole table.
    #[must_use]
    pub fn is_whole_table(&self) -> bool {
        self.rules.is_empty()
    }

    /// The column names this scope compares, for validation against
    /// the model's columns.
    pub(crate) fn columns(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.rules.iter().map(|rule| match rule {
            ScopeRule::FromRow { column, .. } | ScopeRule::Fixed { column, .. } => *column,
        })
    }

    /// The scope conditions for a row being created.
    pub(crate) fn conditions_for_draft(
        &self,
        draft: &Draft<M>,
    ) -> Result<Vec<Condition>, crate::SortableError> {
        let mut conditions = Vec::with_capacity(self.rules.len());
        for rule in &self.rules {
            match rule {
                ScopeRule::FromRow {
                    column, from_draft, ..
                } => {
                    let value = from_draft(draft).ok_or_else(|| {
                        crate::SortableError::InvalidOptions(format!(
                            "order scope column `{column}` is not set on the create, \
                             so the new row cannot be placed in its scope"
                        ))
                    })?;
                    conditions.push(value.condition(column));
                }
                ScopeRule::Fixed { column, value } => {
                    conditions.push(value.condition(column));
                }
            }
        }
        Ok(conditions)
    }

    /// The scope conditions for an existing model.
    pub(crate) fn conditions_for_model(&self, model: &M) -> Vec<Condition> {
        self.rules
            .iter()
            .map(|rule| match rule {
                ScopeRule::FromRow {
                    column, from_model, ..
                } => from_model(model).condition(column),
                ScopeRule::Fixed { column, value } => value.condition(column),
            })
            .collect()
    }

    /// The fixed conditions only, for operations that have no row to
    /// read values from. A `by` rule contributes nothing here; the
    /// caller must supply the row (a scoped reorder does).
    pub(crate) fn fixed_conditions(&self) -> Vec<Condition> {
        self.rules
            .iter()
            .filter_map(|rule| match rule {
                ScopeRule::FromRow { .. } => None,
                ScopeRule::Fixed { column, value } => Some(value.condition(column)),
            })
            .collect()
    }

    /// Whether any rule reads its value from the row.
    pub(crate) fn reads_from_row(&self) -> bool {
        self.rules
            .iter()
            .any(|rule| matches!(rule, ScopeRule::FromRow { .. }))
    }
}
