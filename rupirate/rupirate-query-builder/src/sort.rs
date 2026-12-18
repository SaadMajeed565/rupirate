//! `AllowedSort`: one sort an endpoint accepts.

use std::sync::Arc;

use laravel::db::{col, Builder};
use laravel::model::{Column, IntoCount, Model, Relation};

/// The direction of one requested sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortDirection {
    /// Smallest first: `sort=title`.
    Ascending,
    /// Largest first: `sort=-title`.
    Descending,
}

type ApplySort<M> = dyn Fn(Builder<M>, SortDirection) -> Builder<M> + Send + Sync;

/// One sort an endpoint allows: the public name a client sends, and
/// the ordering it becomes.
///
/// ```ignore
/// AllowedSort::field("title", Post::title)
/// AllowedSort::field("created_at", Post::created_at)
/// ```
///
/// Clients send `sort=title` for ascending and `sort=-title` for
/// descending, and comma-separate several sorts. The column comes
/// from a typed model column in your code, so an unlisted sort name
/// can never become an identifier in SQL.
pub struct AllowedSort<M: Model> {
    name: String,
    apply: Arc<ApplySort<M>>,
}

impl<M: Model> Clone for AllowedSort<M> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            apply: Arc::clone(&self.apply),
        }
    }
}

impl<M: Model> AllowedSort<M> {
    /// The public name a client sends in `sort=name` or `sort=-name`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    fn new(
        name: impl Into<String>,
        apply: impl Fn(Builder<M>, SortDirection) -> Builder<M> + Send + Sync + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            apply: Arc::new(apply),
        }
    }

    pub(crate) fn apply(&self, query: Builder<M>, direction: SortDirection) -> Builder<M> {
        (self.apply)(query, direction)
    }

    /// Sort by a model column.
    pub fn field<T>(name: impl Into<String>, column: Column<M, T>) -> Self {
        let column_name = column.name();
        Self::new(name, move |query, direction| match direction {
            SortDirection::Ascending => query.order_by(col(column_name).asc()),
            SortDirection::Descending => query.order_by(col(column_name).desc()),
        })
    }

    /// Sort by how many related rows each model has, and load that
    /// count: `sort=-comments_count` puts the most-commented first.
    /// The count is available on the relation field afterwards, the
    /// same as after `with_count`.
    pub fn relation_count<R: Relation<M> + IntoCount<M>>(
        name: impl Into<String>,
        relation: R,
    ) -> Self {
        Self::new(name, move |query, direction| {
            let query = query.with_count(relation);
            match direction {
                SortDirection::Ascending => query.order_by(relation.count().asc()),
                SortDirection::Descending => query.order_by(relation.count().desc()),
            }
        })
    }

    /// A sort of your own: the closure receives the query and the
    /// requested direction, and returns the query with its ordering
    /// added. Upstream's callback sort.
    pub fn callback(
        name: impl Into<String>,
        callback: impl Fn(Builder<M>, SortDirection) -> Builder<M> + Send + Sync + 'static,
    ) -> Self {
        Self::new(name, callback)
    }
}

/// One parsed sort request: a name and its direction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SortRequest {
    pub name: String,
    pub direction: SortDirection,
}

/// Parse one `sort` token: an optional `-` for descending, then the
/// name. A bare `-`, an empty name, or a `+` prefix the client
/// invented is refused by the caller as an unknown sort, because the
/// name will not be on the allow-list.
pub(crate) fn parse_sort_token(token: &str) -> SortRequest {
    match token.strip_prefix('-') {
        Some(name) => SortRequest {
            name: name.to_string(),
            direction: SortDirection::Descending,
        },
        None => SortRequest {
            name: token.to_string(),
            direction: SortDirection::Ascending,
        },
    }
}
