//! `AllowedFilter`: one filter an endpoint accepts, and how its
//! values become a condition.

use std::sync::Arc;

use laravel::db::{col, Builder, Condition, IntoExpr};
use laravel::model::{Column, Model, Relation};

use crate::error::{truncate_value, QueryBuilderError, QueryBuilderResult};
use crate::params::Limits;

/// A comparison operator for operator filters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operator {
    /// `=`
    Equal,
    /// `!=` (also sent as `<>`)
    NotEqual,
    /// `<`
    LessThan,
    /// `<=`
    LessThanOrEqual,
    /// `>`
    GreaterThan,
    /// `>=`
    GreaterThanOrEqual,
}

impl Operator {
    /// The symbol a client sends as the value prefix.
    #[must_use]
    pub fn symbol(&self) -> &'static str {
        match self {
            Self::Equal => "=",
            Self::NotEqual => "!=",
            Self::LessThan => "<",
            Self::LessThanOrEqual => "<=",
            Self::GreaterThan => ">",
            Self::GreaterThanOrEqual => ">=",
        }
    }

    /// Split an operator prefix off a value, longest match first so
    /// `>=` is never read as `>` with a value of `=...`.
    fn split_prefix(value: &str) -> Option<(Self, &str)> {
        for (symbol, operator) in [
            (">=", Self::GreaterThanOrEqual),
            ("<=", Self::LessThanOrEqual),
            ("!=", Self::NotEqual),
            ("<>", Self::NotEqual),
            (">", Self::GreaterThan),
            ("<", Self::LessThan),
            ("=", Self::Equal),
        ] {
            if let Some(rest) = value.strip_prefix(symbol) {
                return Some((operator, rest));
            }
        }
        None
    }

    fn condition(self, column: &str, value: impl IntoExpr) -> Condition {
        let column = col(column);
        match self {
            Self::Equal => column.eq(value),
            Self::NotEqual => column.ne(value),
            Self::LessThan => column.lt(value),
            Self::LessThanOrEqual => column.le(value),
            Self::GreaterThan => column.gt(value),
            Self::GreaterThanOrEqual => column.ge(value),
        }
    }
}

/// A column type a filter value can be parsed as. Parsing is strict:
/// the whole value must be the number or boolean, with no trailing
/// text for an operator or a statement to hide in.
pub trait FilterValueType: IntoExpr + Send + Sync + Sized + 'static {
    /// Parse one client value, or say what was expected.
    ///
    /// # Errors
    ///
    /// Returns the expectation text, such as `an integer`, when the
    /// value does not parse.
    fn parse_filter_value(value: &str) -> Result<Self, &'static str>;
}

impl FilterValueType for String {
    fn parse_filter_value(value: &str) -> Result<Self, &'static str> {
        Ok(value.to_string())
    }
}

macro_rules! integer_filter_values {
    ($($type:ty),*) => {$(
        impl FilterValueType for $type {
            fn parse_filter_value(value: &str) -> Result<Self, &'static str> {
                value.parse().map_err(|_| "an integer")
            }
        }
    )*};
}

integer_filter_values!(i64, i32, i16, u64, u32, u16);

impl FilterValueType for f64 {
    fn parse_filter_value(value: &str) -> Result<Self, &'static str> {
        // `f64::from_str` accepts `inf` and `NaN`; neither is a
        // value a column comparison should ever be handed.
        let parsed: f64 = value.parse().map_err(|_| "a number")?;
        if parsed.is_finite() {
            Ok(parsed)
        } else {
            Err("a finite number")
        }
    }
}

impl FilterValueType for f32 {
    fn parse_filter_value(value: &str) -> Result<Self, &'static str> {
        let parsed: f32 = value.parse().map_err(|_| "a number")?;
        if parsed.is_finite() {
            Ok(parsed)
        } else {
            Err("a finite number")
        }
    }
}

macro_rules! temporal_filter_values {
    ($($type:ty => $expected:literal),*) => {$(
        impl FilterValueType for $type {
            fn parse_filter_value(value: &str) -> Result<Self, &'static str> {
                value.parse().map_err(|_| $expected)
            }
        }
    )*}
}

// The framework's date and time column types, parsed in their
// ISO 8601 forms: `2026-01-01`, `12:30:00`, `2026-01-01T12:30:00`,
// and `2026-01-01T12:30:00Z` for a timestamp.
temporal_filter_values!(
    laravel::time::civil::Date => "a date (`2026-01-01`)",
    laravel::time::civil::Time => "a time (`12:30:00`)",
    laravel::time::civil::DateTime => "a date and time (`2026-01-01T12:30:00`)",
    laravel::time::Timestamp => "a timestamp (`2026-01-01T12:30:00Z`)"
);

impl FilterValueType for bool {
    fn parse_filter_value(value: &str) -> Result<Self, &'static str> {
        match value.to_ascii_lowercase().as_str() {
            "true" | "1" => Ok(true),
            "false" | "0" => Ok(false),
            _ => Err("a boolean (`true`, `false`, `1`, or `0`)"),
        }
    }
}

/// The values a callback filter receives: exactly what the client
/// sent, before any comma splitting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterValue {
    values: Vec<String>,
}

impl FilterValue {
    /// Every value sent for the filter.
    #[must_use]
    pub fn values(&self) -> &[String] {
        &self.values
    }

    /// The first value sent, or an empty string when there is none.
    #[must_use]
    pub fn first(&self) -> &str {
        self.values.first().map_or("", String::as_str)
    }

    /// Every value, with comma-separated lists split into their
    /// parts, the way the built-in filters read them.
    #[must_use]
    pub fn split(&self) -> Vec<&str> {
        self.values
            .iter()
            .flat_map(|value| value.split(','))
            .collect()
    }
}

type ApplyFilter<M> =
    dyn Fn(Builder<M>, &str, &[String], &Limits) -> QueryBuilderResult<Builder<M>> + Send + Sync;
type ValidateFilter = dyn Fn(&str, &[String], &Limits) -> QueryBuilderResult<()> + Send + Sync;

/// One filter an endpoint allows: the public name a client sends,
/// and the condition its values become.
///
/// The public name and the column are separate on purpose. The
/// client only ever names the filter; the column comes from a typed
/// model column in your code, so an unlisted name can never become
/// an identifier in SQL, and renaming a column does not change your
/// API.
///
/// ```ignore
/// AllowedFilter::exact("author_id", Post::author_id)
/// AllowedFilter::partial("title", Post::title)
/// AllowedFilter::dynamic_operator("votes", Post::votes, [Operator::GreaterThan])
/// ```
pub struct AllowedFilter<M: Model> {
    name: String,
    apply: Arc<ApplyFilter<M>>,
    validate: Arc<ValidateFilter>,
    definition_error: Option<String>,
    default_value: Option<String>,
    ignore_values: Vec<String>,
}

impl<M: Model> Clone for AllowedFilter<M> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            apply: Arc::clone(&self.apply),
            validate: Arc::clone(&self.validate),
            definition_error: self.definition_error.clone(),
            default_value: self.default_value.clone(),
            ignore_values: self.ignore_values.clone(),
        }
    }
}

impl<M: Model> AllowedFilter<M> {
    /// The public name a client sends in `filter[name]=value`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    fn new(
        name: impl Into<String>,
        apply: impl Fn(Builder<M>, &str, &[String], &Limits) -> QueryBuilderResult<Builder<M>>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        // The default validation is the value limit, so even a
        // callback filter cannot be handed an unbounded list.
        Self::new_validated(name, apply, |filter, values, limits| {
            expand_values(filter, values, limits).map(|_| ())
        })
    }

    fn new_validated(
        name: impl Into<String>,
        apply: impl Fn(Builder<M>, &str, &[String], &Limits) -> QueryBuilderResult<Builder<M>>
            + Send
            + Sync
            + 'static,
        validate: impl Fn(&str, &[String], &Limits) -> QueryBuilderResult<()> + Send + Sync + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            apply: Arc::new(apply),
            validate: Arc::new(validate),
            definition_error: None,
            default_value: None,
            ignore_values: Vec::new(),
        }
    }

    /// A definition problem found when this filter was declared,
    /// for the builder's validation to report.
    pub(crate) fn definition_error(&self) -> Option<&str> {
        self.definition_error.as_deref()
    }

    /// Check the values without applying anything, so a refusal
    /// happens before any clause (or callback) runs.
    pub(crate) fn validate_values(
        &self,
        values: &[String],
        limits: &Limits,
    ) -> QueryBuilderResult<()> {
        (self.validate)(&self.name, values, limits)
    }

    /// Apply this filter with `value` when the client does not send
    /// it, upstream's `->default()`. A sent value replaces the
    /// default entirely.
    #[must_use]
    pub fn default(mut self, value: impl Into<String>) -> Self {
        self.default_value = Some(value.into());
        self
    }

    /// Ignore the filter when the client sends exactly `value`,
    /// upstream's `->ignore()`: `filter[status]=all` means "do not
    /// filter by status".
    #[must_use]
    pub fn ignore(mut self, value: impl Into<String>) -> Self {
        self.ignore_values.push(value.into());
        self
    }

    pub(crate) fn default_value(&self) -> Option<&str> {
        self.default_value.as_deref()
    }

    pub(crate) fn is_ignored(&self, values: &[String]) -> bool {
        values.len() == 1 && self.ignore_values.iter().any(|ignore| ignore == &values[0])
    }

    pub(crate) fn apply(
        &self,
        query: Builder<M>,
        values: &[String],
        limits: &Limits,
    ) -> QueryBuilderResult<Builder<M>> {
        (self.apply)(query, &self.name, values, limits)
    }

    /// An exact match on `column`. Comma-separated values become an
    /// `IN` list: `filter[status]=draft,published`. Values are
    /// parsed as the column's type, so `filter[votes]=many` on an
    /// integer column is a `400`, not a database error.
    pub fn exact<T: FilterValueType>(name: impl Into<String>, column: Column<M, T>) -> Self {
        Self::exact_on::<T>(name, column.name())
    }

    /// An exact match on a nullable column. Rows where the column is
    /// NULL never match a sent value.
    pub fn exact_nullable<T: FilterValueType>(
        name: impl Into<String>,
        column: Column<M, Option<T>>,
    ) -> Self {
        Self::exact_on::<T>(name, column.name())
    }

    fn exact_on<T: FilterValueType>(name: impl Into<String>, column_name: &'static str) -> Self {
        Self::new_validated(
            name,
            move |query, filter, values, limits| {
                let values = expand_values(filter, values, limits)?;
                let mut parsed = Vec::with_capacity(values.len());
                for value in &values {
                    parsed.push(parse_value::<T>(filter, value)?);
                }
                Ok(query.filter(col(column_name).is_in(parsed)))
            },
            validate_parsed::<T>,
        )
    }

    /// A substring match on a text column: `filter[title]=hello`
    /// keeps titles containing `hello`, case-insensitively where the
    /// database's `LIKE` is. `%`, `_`, and `\` in the value match
    /// only themselves, so a client cannot widen the match with
    /// wildcards. Comma-separated values match any of them.
    pub fn partial(name: impl Into<String>, column: Column<M, String>) -> Self {
        Self::partial_on(name, column.name())
    }

    /// A substring match on a nullable text column.
    pub fn partial_nullable(name: impl Into<String>, column: Column<M, Option<String>>) -> Self {
        Self::partial_on(name, column.name())
    }

    fn partial_on(name: impl Into<String>, column_name: &'static str) -> Self {
        Self::new(name, move |query, filter, values, limits| {
            let values = expand_text_values(filter, values, limits)?;
            let condition = values
                .iter()
                .map(|value| col(column_name).contains(value.as_str()))
                .reduce(|left, right| left | right);
            Ok(match condition {
                Some(condition) => query.filter(condition),
                None => query,
            })
        })
    }

    /// A prefix match on a text column, with the same wildcard
    /// escaping as [`partial`](AllowedFilter::partial).
    pub fn begins_with(name: impl Into<String>, column: Column<M, String>) -> Self {
        let column_name = column.name();
        Self::new(name, move |query, filter, values, limits| {
            let values = expand_text_values(filter, values, limits)?;
            let condition = values
                .iter()
                .map(|value| col(column_name).starts_with(value.as_str()))
                .reduce(|left, right| left | right);
            Ok(match condition {
                Some(condition) => query.filter(condition),
                None => query,
            })
        })
    }

    /// A suffix match on a text column, with the same wildcard
    /// escaping as [`partial`](AllowedFilter::partial).
    pub fn ends_with(name: impl Into<String>, column: Column<M, String>) -> Self {
        let column_name = column.name();
        Self::new(name, move |query, filter, values, limits| {
            let values = expand_text_values(filter, values, limits)?;
            let condition = values
                .iter()
                .map(|value| col(column_name).ends_with(value.as_str()))
                .reduce(|left, right| left | right);
            Ok(match condition {
                Some(condition) => query.filter(condition),
                None => query,
            })
        })
    }

    /// A comparison with a fixed operator: every value is compared
    /// with `operator`, so `filter[since]=2026-01-01` can mean
    /// "created at or after". Comma-separated values must all hold,
    /// which makes ranges expressible with two filters or one
    /// dynamic filter.
    pub fn operator<T: FilterValueType>(
        name: impl Into<String>,
        column: Column<M, T>,
        operator: Operator,
    ) -> Self {
        let column_name = column.name();
        Self::new_validated(
            name,
            move |query, filter, values, limits| {
                let values = expand_values(filter, values, limits)?;
                let mut query = query;
                for value in &values {
                    let parsed = parse_value::<T>(filter, value)?;
                    query = query.filter(operator.condition(column_name, parsed));
                }
                Ok(query)
            },
            validate_parsed::<T>,
        )
    }

    /// A comparison where the client picks the operator from the
    /// allowed set by prefixing the value: `filter[votes]=>=100`.
    /// An operator outside the set is refused, and a value with no
    /// prefix is refused unless [`Operator::Equal`] is allowed, in
    /// which case it means equality. Comma-separated comparisons
    /// must all hold: `filter[votes]=>=10,<=20` is a range.
    pub fn dynamic_operator<T: FilterValueType>(
        name: impl Into<String>,
        column: Column<M, T>,
        allowed: impl IntoIterator<Item = Operator>,
    ) -> Self {
        let column_name = column.name();
        let allowed: Vec<Operator> = allowed.into_iter().collect();
        let definition_error = if allowed.is_empty() {
            Some("a dynamic operator filter allows no operators".to_string())
        } else {
            let mut seen = std::collections::HashSet::new();
            allowed
                .iter()
                .find(|operator| !seen.insert(**operator))
                .map(|operator| {
                    format!("operator `{}` is allowed more than once", operator.symbol())
                })
        };
        let validate_allowed = allowed.clone();
        let mut filter = Self::new_validated(
            name,
            move |query, filter, values, limits| {
                let values = expand_values(filter, values, limits)?;
                let mut query = query;
                for value in &values {
                    let (operator, rest) = resolve_operator(filter, value, &allowed)?;
                    let parsed = parse_value::<T>(filter, rest)?;
                    query = query.filter(operator.condition(column_name, parsed));
                }
                Ok(query)
            },
            move |filter, values, limits| {
                for value in &expand_values(filter, values, limits)? {
                    let (_, rest) = resolve_operator(filter, value, &validate_allowed)?;
                    parse_value::<T>(filter, rest)?;
                }
                Ok(())
            },
        );
        filter.definition_error = definition_error;
        filter
    }

    /// A filter of your own: the closure receives the query and the
    /// values exactly as sent, and returns the query with its
    /// clauses added. This is upstream's callback filter and its
    /// scope filter in one: a model scope is a closure that calls
    /// it.
    ///
    /// ```ignore
    /// AllowedFilter::callback("published", |query, _value| {
    ///     query.filter(Post::published.eq(true))
    /// })
    /// ```
    pub fn callback(
        name: impl Into<String>,
        callback: impl Fn(Builder<M>, &FilterValue) -> Builder<M> + Send + Sync + 'static,
    ) -> Self {
        Self::new(name, move |query, _filter, values, _limits| {
            let value = FilterValue {
                values: values.to_vec(),
            };
            Ok(callback(query, &value))
        })
    }

    /// A callback filter that can refuse its values with a typed
    /// error.
    pub fn try_callback(
        name: impl Into<String>,
        callback: impl Fn(Builder<M>, &FilterValue) -> QueryBuilderResult<Builder<M>>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self::new(name, move |query, _filter, values, _limits| {
            let value = FilterValue {
                values: values.to_vec(),
            };
            callback(query, &value)
        })
    }

    /// An exact match on a related model's column:
    /// `filter[author_name]=Taylor` keeps posts whose author is
    /// Taylor, as an `EXISTS` subquery. Comma-separated values match
    /// any of them.
    pub fn relation_exact<R, T>(
        name: impl Into<String>,
        relation: R,
        column: Column<R::Related, T>,
    ) -> Self
    where
        R: Relation<M>,
        T: FilterValueType,
    {
        let column_name = column.name();
        Self::new_validated(
            name,
            move |query, filter, values, limits| {
                let values = expand_values(filter, values, limits)?;
                let mut parsed = Vec::with_capacity(values.len());
                for value in &values {
                    parsed.push(parse_value::<T>(filter, value)?);
                }
                Ok(query.filter(relation.exists_where(col(column_name).is_in(parsed))))
            },
            validate_parsed::<T>,
        )
    }

    /// A substring match on a related model's text column, with the
    /// same wildcard escaping as [`partial`](AllowedFilter::partial).
    pub fn relation_partial<R>(
        name: impl Into<String>,
        relation: R,
        column: Column<R::Related, String>,
    ) -> Self
    where
        R: Relation<M>,
    {
        let column_name = column.name();
        Self::new(name, move |query, filter, values, limits| {
            let values = expand_text_values(filter, values, limits)?;
            let condition = values
                .iter()
                .map(|value| col(column_name).contains(value.as_str()))
                .reduce(|left, right| left | right);
            Ok(match condition {
                Some(condition) => query.filter(relation.exists_where(condition)),
                None => query,
            })
        })
    }
}

/// Split comma-separated values and enforce the value limit. Values
/// are not trimmed: a space is part of the value the client sent.
/// The operator a dynamic filter value asks for, checked against
/// the allowed set.
fn resolve_operator<'a>(
    filter: &str,
    value: &'a str,
    allowed: &[Operator],
) -> QueryBuilderResult<(Operator, &'a str)> {
    match Operator::split_prefix(value) {
        Some((operator, rest)) => {
            if allowed.contains(&operator) {
                Ok((operator, rest))
            } else {
                Err(QueryBuilderError::InvalidOperator {
                    filter: filter.to_string(),
                    operator: operator.symbol().to_string(),
                    allowed: allowed
                        .iter()
                        .map(|operator| operator.symbol().to_string())
                        .collect(),
                })
            }
        }
        None => {
            if allowed.contains(&Operator::Equal) {
                Ok((Operator::Equal, value))
            } else {
                Err(QueryBuilderError::InvalidOperator {
                    filter: filter.to_string(),
                    operator: String::new(),
                    allowed: allowed
                        .iter()
                        .map(|operator| operator.symbol().to_string())
                        .collect(),
                })
            }
        }
    }
}

/// Validation for the typed filters: every value must parse as the
/// column's type, checked before any clause is applied.
fn validate_parsed<T: FilterValueType>(
    filter: &str,
    values: &[String],
    limits: &Limits,
) -> QueryBuilderResult<()> {
    for value in &expand_values(filter, values, limits)? {
        parse_value::<T>(filter, value)?;
    }
    Ok(())
}

fn expand_values(
    filter: &str,
    values: &[String],
    limits: &Limits,
) -> QueryBuilderResult<Vec<String>> {
    if values.is_empty() {
        // Never let an empty value list become "no condition": that
        // would silently return unfiltered rows.
        return Err(QueryBuilderError::InvalidFilterValue {
            filter: filter.to_string(),
            value: String::new(),
            expected: "a value".to_string(),
        });
    }
    // Stop at limit+1 instead of materializing every comma-split
    // value first (a raised query-length limit must not reopen this).
    let mut expanded: Vec<String> = Vec::new();
    for value in values {
        for part in value.split(',') {
            expanded.push(part.to_string());
            if expanded.len() > limits.max_filter_values {
                return Err(QueryBuilderError::TooManyValues {
                    filter: filter.to_string(),
                    count: expanded.len(),
                    max: limits.max_filter_values,
                });
            }
        }
    }
    Ok(expanded)
}

/// Like [`expand_values`] for text-match filters, dropping empty
/// alternatives: `filter[title]=hello,` must not OR in a
/// contains("") that matches every row. All-empty is an error,
/// never an unfiltered query.
fn expand_text_values(
    filter: &str,
    values: &[String],
    limits: &Limits,
) -> QueryBuilderResult<Vec<String>> {
    let expanded: Vec<String> = expand_values(filter, values, limits)?
        .into_iter()
        .filter(|value| !value.is_empty())
        .collect();
    if expanded.is_empty() {
        return Err(QueryBuilderError::InvalidFilterValue {
            filter: filter.to_string(),
            value: String::new(),
            expected: "a non-empty value".to_string(),
        });
    }
    Ok(expanded)
}

fn parse_value<T: FilterValueType>(filter: &str, value: &str) -> QueryBuilderResult<T> {
    T::parse_filter_value(value).map_err(|expected| QueryBuilderError::InvalidFilterValue {
        filter: filter.to_string(),
        value: truncate_value(value),
        expected: expected.to_string(),
    })
}

/// Whether a developer-supplied public name is safe to accept from a
/// client: non-empty, no parameter syntax, no whitespace. Dots are
/// allowed for names like `author.name`.
pub(crate) fn validate_public_name(kind: &str, name: &str) -> QueryBuilderResult<()> {
    let valid = !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| !c.is_whitespace() && !"[],=&".contains(c));
    if valid {
        Ok(())
    } else {
        Err(QueryBuilderError::InvalidDefinition(format!(
            "{kind} name `{name}` is empty or contains parameter syntax"
        )))
    }
}
