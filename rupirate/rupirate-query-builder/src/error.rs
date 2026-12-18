//! The typed error invalid query parameters produce.

use std::fmt;

/// Why a query string was refused.
///
/// Every refusal variant carries a `400` status when the error
/// reaches a handler with `?`, matching upstream's
/// `InvalidFilterQuery`, `InvalidSortQuery`, and friends: the client
/// asked for something the endpoint does not allow, and the message
/// names what is allowed instead. Nothing reaches SQL on refusal:
/// validation of the whole parameter set happens before any clause
/// is applied, and unlisted names are never turned into identifiers.
///
/// `InvalidDefinition` is the exception: it is a `500`, because the
/// endpoint's own allow-list is inconsistent.
#[derive(Debug, Clone, PartialEq, Eq, laravel::errors::Status)]
pub enum QueryBuilderError {
    /// `filter[name]` named a filter that is not allowed.
    #[status(400)]
    InvalidFilter {
        /// The filter name the client asked for.
        filter: String,
        /// The filter names the endpoint allows.
        allowed: Vec<String>,
    },

    /// `sort` named a sort that is not allowed.
    #[status(400)]
    InvalidSort {
        /// The sort name the client asked for, without its `-`.
        sort: String,
        /// The sort names the endpoint allows.
        allowed: Vec<String>,
    },

    /// `include` named an include that is not allowed, or a nested
    /// path under an include that has no such child.
    #[status(400)]
    InvalidInclude {
        /// The include path the client asked for.
        include: String,
        /// The include names allowed at that level.
        allowed: Vec<String>,
    },

    /// `fields[table]` named a field, or a table, that is not
    /// allowed.
    #[status(400)]
    InvalidField {
        /// The field or table the client asked for.
        field: String,
        /// The field names allowed for that table.
        allowed: Vec<String>,
    },

    /// `append` named a computed attribute that is not allowed.
    #[status(400)]
    InvalidAppend {
        /// The append name the client asked for.
        append: String,
        /// The append names the endpoint allows.
        allowed: Vec<String>,
    },

    /// A filter value could not be read as the column's type, such
    /// as `filter[votes]=many` on an integer column.
    #[status(400)]
    InvalidFilterValue {
        /// The filter whose value was refused.
        filter: String,
        /// The refused value, truncated for display.
        value: String,
        /// What the value was expected to be.
        expected: String,
    },

    /// A dynamic operator filter was given an operator outside its
    /// allowed set, or no operator at all.
    #[status(400)]
    InvalidOperator {
        /// The filter whose operator was refused.
        filter: String,
        /// The operator the client sent, empty when none was sent.
        operator: String,
        /// The operators the filter allows, as symbols.
        allowed: Vec<String>,
    },

    /// One filter carried more comma-separated values than the
    /// limit, which bounds the size of the generated `IN` list.
    #[status(400)]
    TooManyValues {
        /// The filter that carried too many values.
        filter: String,
        /// How many values were sent.
        count: usize,
        /// The limit.
        max: usize,
    },

    /// The parameter set carried more filters, sorts, includes, or
    /// fields than the limit.
    #[status(400)]
    TooManyParameters {
        /// Which parameter kind overflowed: `filter`, `sort`,
        /// `include`, or `fields`.
        parameter: String,
        /// How many were sent.
        count: usize,
        /// The limit.
        max: usize,
    },

    /// The query string itself could not be parsed: bad percent
    /// encoding, a `filter` without a bracketed name, a repeated
    /// `sort`, and so on.
    #[status(400)]
    MalformedQuery {
        /// What was wrong with the query string.
        reason: String,
    },

    /// The endpoint's allow-list is inconsistent: a duplicated name,
    /// a default sort that is not allowed, a field that is not a
    /// column of the model. A programming error, caught before any
    /// clause is applied.
    #[status(500)]
    InvalidDefinition(String),
}

fn allowed_list(allowed: &[String]) -> String {
    if allowed.is_empty() {
        "none".to_string()
    } else {
        allowed.join(", ")
    }
}

impl fmt::Display for QueryBuilderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFilter { filter, allowed } => write!(
                formatter,
                "filter `{filter}` is not allowed; allowed filters: {}",
                allowed_list(allowed)
            ),
            Self::InvalidSort { sort, allowed } => write!(
                formatter,
                "sort `{sort}` is not allowed; allowed sorts: {}",
                allowed_list(allowed)
            ),
            Self::InvalidInclude { include, allowed } => write!(
                formatter,
                "include `{include}` is not allowed; allowed includes: {}",
                allowed_list(allowed)
            ),
            Self::InvalidField { field, allowed } => write!(
                formatter,
                "field `{field}` is not allowed; allowed fields: {}",
                allowed_list(allowed)
            ),
            Self::InvalidAppend { append, allowed } => write!(
                formatter,
                "append `{append}` is not allowed; allowed appends: {}",
                allowed_list(allowed)
            ),
            Self::InvalidFilterValue {
                filter,
                value,
                expected,
            } => write!(
                formatter,
                "filter `{filter}` value `{value}` is not {expected}"
            ),
            Self::InvalidOperator {
                filter,
                operator,
                allowed,
            } => {
                if operator.is_empty() {
                    write!(
                        formatter,
                        "filter `{filter}` needs an operator prefix; allowed operators: {}",
                        allowed_list(allowed)
                    )
                } else {
                    write!(
                        formatter,
                        "operator `{operator}` is not allowed for filter `{filter}`; \
                         allowed operators: {}",
                        allowed_list(allowed)
                    )
                }
            }
            Self::TooManyValues { filter, count, max } => write!(
                formatter,
                "filter `{filter}` carries {count} values; at most {max} are allowed"
            ),
            Self::TooManyParameters {
                parameter,
                count,
                max,
            } => write!(
                formatter,
                "{count} `{parameter}` parameters were sent; at most {max} are allowed"
            ),
            Self::MalformedQuery { reason } => write!(formatter, "malformed query: {reason}"),
            Self::InvalidDefinition(message) => {
                write!(formatter, "invalid query builder definition: {message}")
            }
        }
    }
}

impl std::error::Error for QueryBuilderError {}

/// The result of applying query parameters.
pub type QueryBuilderResult<T> = Result<T, QueryBuilderError>;

/// Truncate a client-supplied value for an error message, so a
/// megabyte-long value does not become a megabyte-long response.
pub(crate) fn truncate_value(value: &str) -> String {
    const MAX: usize = 64;
    if value.chars().count() <= MAX {
        value.to_string()
    } else {
        let truncated: String = value.chars().take(MAX).collect();
        format!("{truncated}...")
    }
}
