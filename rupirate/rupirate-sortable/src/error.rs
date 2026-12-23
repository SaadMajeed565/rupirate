//! The typed error every ordering operation returns.

use std::fmt;

/// Why an ordering operation refused to run, or failed.
///
/// The refusal variants carry a `422` status when the error reaches a
/// handler with `?`, because they describe a request the caller can
/// fix: a position outside the list, an id that is not in the scope, a
/// reorder that is not a permutation of the scope. A database failure
/// keeps its `500`.
///
/// Nothing is written when a refusal variant is returned: validation
/// happens inside the same transaction as the rewrite, and a refusal
/// rolls it back.
#[derive(Debug, Clone, laravel::errors::Status)]
pub enum SortableError {
    /// The position is outside `1..=count`. Positions are 1-based and
    /// are never clamped, so a drag-and-drop client sending `0` or a
    /// stale count learns about it instead of silently landing at an
    /// end of the list.
    #[status(422)]
    InvalidPosition {
        /// The position the caller asked for.
        position: i64,
        /// How many rows the scope holds.
        count: usize,
    },

    /// The model is not in the scope its own options describe, or the
    /// other model of a swap is in a different scope. This happens
    /// when the row was deleted, or its scope columns changed, after
    /// the model was loaded.
    #[status(422)]
    NotInScope {
        /// The key that was not found in the scope, as text.
        key: String,
    },

    /// A reorder named the same id twice.
    #[status(422)]
    DuplicateIds {
        /// The duplicated key, as text.
        key: String,
    },

    /// A reorder named ids that do not exist, or (for a scoped
    /// reorder) ids outside the scope.
    #[status(422)]
    UnknownIds {
        /// The unknown keys, as text, in the order given.
        keys: Vec<String>,
    },

    /// A scoped reorder was not a permutation of the scope: it left
    /// rows out. A partial list would strand the missing rows with
    /// order values that collide with the rewritten ones, so the
    /// whole reorder is refused.
    #[status(422)]
    IncompleteOrder {
        /// How many rows the scope holds.
        expected: usize,
        /// How many ids the caller gave.
        given: usize,
    },

    /// A partial reorder would give a row an order value another
    /// row outside the reorder already holds. Use a scoped reorder
    /// naming every row, or start the partial order past the
    /// current maximum.
    #[status(422)]
    OrderConflict {
        /// The order value that is already taken.
        value: i64,
    },

    /// A reorder named more ids than one request may carry. The cap
    /// bounds the transaction and the rewrite one call can start;
    /// reorder in scopes, not in whole tables.
    #[status(422)]
    TooManyIds {
        /// How many ids the caller gave.
        given: usize,
        /// The limit.
        max: usize,
    },

    /// A reorder named no ids at all.
    #[status(422)]
    EmptyOrder,

    /// The order values would overflow `i64`: the starting value is
    /// too close to `i64::MAX` for the number of rows, or the current
    /// maximum cannot be incremented for a new row.
    #[status(422)]
    OrderOverflow,

    /// The model's [`SortableOptions`](crate::SortableOptions) are
    /// inconsistent, such as using the key column as the order
    /// column. This is a programming error, caught before any query.
    #[status(500)]
    InvalidOptions(String),

    /// The database query failed.
    #[status(500)]
    Database(laravel::Error),
}

impl fmt::Display for SortableError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPosition { position, count } => write!(
                formatter,
                "position {position} is outside the ordered list of {count} rows \
                 (positions run from 1 to {count})"
            ),
            Self::NotInScope { key } => {
                write!(formatter, "row `{key}` is not in its ordering scope")
            }
            Self::DuplicateIds { key } => {
                write!(formatter, "the reorder names row `{key}` more than once")
            }
            Self::UnknownIds { keys } => {
                // Cap the echo: a hostile reorder must not turn the
                // error into an unbounded reflection of its input.
                const MAX_ECHOED: usize = 10;
                if keys.len() > MAX_ECHOED {
                    write!(
                        formatter,
                        "the reorder names {} unknown rows: {}, and {} more",
                        keys.len(),
                        keys[..MAX_ECHOED].join(", "),
                        keys.len() - MAX_ECHOED
                    )
                } else {
                    write!(
                        formatter,
                        "the reorder names unknown rows: {}",
                        keys.join(", ")
                    )
                }
            }
            Self::IncompleteOrder { expected, given } => write!(
                formatter,
                "a scoped reorder must name every row in the scope: \
                 {expected} rows, {given} ids given"
            ),
            Self::OrderConflict { value } => write!(
                formatter,
                "order value {value} is already held by a row outside the reorder"
            ),
            Self::TooManyIds { given, max } => write!(
                formatter,
                "the reorder names {given} rows; at most {max} are allowed in one reorder"
            ),
            Self::EmptyOrder => write!(formatter, "the reorder names no rows"),
            Self::OrderOverflow => {
                write!(
                    formatter,
                    "the order values would overflow the order column"
                )
            }
            Self::InvalidOptions(message) => {
                write!(formatter, "invalid sortable options: {message}")
            }
            Self::Database(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for SortableError {}

impl From<laravel::Error> for SortableError {
    fn from(error: laravel::Error) -> Self {
        Self::Database(error)
    }
}

/// The result of an ordering operation.
pub type SortableResult<T> = Result<T, SortableError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_ids_echo_is_capped() {
        let keys: Vec<String> = (0..25).map(|n| format!("id-{n}")).collect();
        let message = SortableError::UnknownIds { keys }.to_string();
        assert!(message.contains("25 unknown rows"), "{message}");
        assert!(message.contains("id-9"), "{message}");
        assert!(!message.contains("id-10"), "{message}");
        assert!(message.contains("and 15 more"), "{message}");
    }
}
