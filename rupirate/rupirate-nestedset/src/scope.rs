//! Limiting a tree to part of a table: one tenant, one menu, one
//! shop. Each scope value keeps its own tree, with its own dense
//! left and right values starting at `1`, and a move can never
//! cross from one scoped tree into another.

use std::sync::Arc;

use laravel::db::{col, Condition};
use laravel::model::{Column, Draft, Model};

/// A value a tree scope compares a column against.
///
/// Scope values are always bound as query parameters, never spliced
/// into SQL, so a tenant id or shop slug from user input cannot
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

/// The part of a table inside which one tree lives.
///
/// By default a model is one tree across its whole table. Scope it
/// when each tenant or menu keeps its own tree, the way upstream's
/// scoped nested sets do:
///
/// ```ignore
/// NestedSetOptions::create(
///     Category::parent_id,
///     Category::lft,
///     Category::rgt,
///     Category::depth,
/// )
/// .within(TreeScope::by(Category::tenant_id))
/// ```
///
/// [`TreeScope::by`] reads the value from the row being moved or
/// created, so each tenant gets its own tree and a move can never
/// cross into another tenant's tree. [`TreeScope::where_eq`] pins a
/// column to a fixed value instead. Combine them with
/// [`TreeScope::and_by`] and [`TreeScope::and_where_eq`].
///
/// Column names come from typed model columns and are checked
/// against the model's columns before any query runs, so a scope
/// cannot name a column the model does not have.
pub struct TreeScope<M> {
    rules: Vec<ScopeRule<M>>,
}

impl<M> Clone for TreeScope<M> {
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

impl<M: Model> TreeScope<M> {
    /// The whole table is one tree. This is the default; you only
    /// need it to say so explicitly.
    #[must_use]
    pub fn whole_table() -> Self {
        Self { rules: Vec::new() }
    }

    /// Scope the tree by the row's own value of `column`, such as
    /// its `tenant_id`. On create, the create must set that column;
    /// a scope column missing from the draft fails the create
    /// rather than silently joining the whole table's tree.
    #[must_use]
    pub fn by<T: ScopeColumnValue>(column: Column<M, T>) -> Self {
        Self {
            rules: vec![Self::from_row(column)],
        }
    }

    /// Scope the tree to rows where `column` equals `value`. Rows
    /// outside the fixed value are never renumbered by a move
    /// inside it.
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
    ) -> Result<Vec<Condition>, crate::NestedSetError> {
        let mut conditions = Vec::with_capacity(self.rules.len());
        for rule in &self.rules {
            match rule {
                ScopeRule::FromRow {
                    column, from_draft, ..
                } => {
                    let value = from_draft(draft).ok_or_else(|| {
                        crate::NestedSetError::InvalidOptions(format!(
                            "tree scope column `{column}` is not set on the create, \
                             so the new row cannot be placed in its tree"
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

    /// The fixed conditions only, for operations that have no row
    /// to read values from. A `by` rule contributes nothing here;
    /// the caller must supply the row.
    pub(crate) fn fixed_conditions(&self) -> Vec<Condition> {
        self.rules
            .iter()
            .filter_map(|rule| match rule {
                ScopeRule::FromRow { .. } => None,
                ScopeRule::Fixed { column, value } => Some(value.condition(column)),
            })
            .collect()
    }
}
