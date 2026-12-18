//! Limiting uniqueness to part of a table: one tenant, one category,
//! one locale.

use std::sync::Arc;

use laravel::db::{col, Condition};
use laravel::model::{Column, Draft, Model};

/// A value a uniqueness scope compares a column against.
///
/// Scope values are always bound as query parameters, never spliced
/// into SQL, so a tenant id or category name from user input cannot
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

/// The part of a table inside which slugs must be unique.
///
/// By default a slug is unique across the whole table. Scope it when
/// the same slug may exist once per tenant, per category, or per
/// locale:
///
/// ```ignore
/// SlugOptions::create(Post::slug)
///     .generate_slugs_from(Post::title)
///     .unique_within(SlugScope::by(Post::tenant_id))
/// ```
///
/// [`SlugScope::by`] reads the value from the row being saved, so each
/// tenant gets its own slug space. [`SlugScope::where_eq`] pins a
/// column to a fixed value instead. Combine them with
/// [`SlugScope::and_by`] and [`SlugScope::and_where_eq`].
///
/// Column names come from typed model columns and are checked against
/// the model's columns before any query runs, so a scope cannot name
/// a column the model does not have.
pub struct SlugScope<M> {
    rules: Vec<ScopeRule<M>>,
}

type DraftReader<M> = Arc<dyn Fn(&Draft<M>) -> Option<ScopeValue> + Send + Sync>;

enum ScopeRule<M> {
    /// Compare the column against the value on the row being saved.
    FromRow {
        column: &'static str,
        from_model: Arc<dyn Fn(&M) -> ScopeValue + Send + Sync>,
        from_draft: DraftReader<M>,
    },
    /// Compare the column against a fixed value.
    Fixed {
        column: &'static str,
        value: ScopeValue,
    },
}

impl<M: Model> SlugScope<M> {
    /// Scope uniqueness by the row's own value of `column`, such as
    /// its `tenant_id`. On create, the create must set that column;
    /// a scope column missing from the draft fails the create rather
    /// than silently checking the whole table.
    #[must_use]
    pub fn by<T: ScopeColumnValue>(column: Column<M, T>) -> Self {
        Self {
            rules: vec![Self::from_row(column)],
        }
    }

    /// Scope uniqueness to rows where `column` equals `value`, such
    /// as only published posts.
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

    /// The column names this scope compares, for validation against
    /// the model's columns.
    pub(crate) fn columns(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.rules.iter().map(|rule| match rule {
            ScopeRule::FromRow { column, .. } | ScopeRule::Fixed { column, .. } => *column,
        })
    }

    /// The scope conditions for a row being created.
    pub(crate) fn conditions_for_draft(&self, draft: &Draft<M>) -> laravel::Result<Vec<Condition>> {
        let mut conditions = Vec::with_capacity(self.rules.len());
        for rule in &self.rules {
            match rule {
                ScopeRule::FromRow {
                    column, from_draft, ..
                } => {
                    let value = from_draft(draft).ok_or_else(|| {
                        laravel::Error::msg(format!(
                            "slug scope column `{column}` is not set on the create, \
                             so slug uniqueness cannot be scoped by it"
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
}
