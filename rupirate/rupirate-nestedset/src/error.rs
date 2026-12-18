//! The typed error every tree operation returns.

use std::fmt;

/// Why a tree operation refused to run, or failed.
///
/// The refusal variants carry a `422` status when the error reaches
/// a handler with `?`, because they describe a request the caller
/// can fix: a move into the node's own subtree, a target in another
/// tree, a depth past the limit. A database failure and a broken
/// options declaration keep their `500`.
///
/// Nothing is written when a refusal variant is returned. A
/// structural write validates against the tree inside the same
/// transaction that rewrites it, and a refusal rolls it back.
#[derive(Debug, Clone, laravel::errors::Status)]
pub enum NestedSetError {
    /// The move would put the node inside its own subtree (or make
    /// it its own parent), which would detach the subtree from the
    /// tree and create a cycle.
    #[status(422)]
    MoveIntoOwnSubtree {
        /// The node being moved, as text.
        key: String,
        /// The target inside its subtree, as text.
        target: String,
    },

    /// The move itself makes no sense, such as inserting a node
    /// before itself.
    #[status(422)]
    InvalidMove(String),

    /// The node, or the move target, is not in the tree its scope
    /// describes: the row was deleted, its scope columns changed,
    /// or the target belongs to another scope's tree. A move can
    /// never cross from one scoped tree into another.
    #[status(422)]
    NotInTree {
        /// The key that was not found in the tree, as text.
        key: String,
    },

    /// The tree's parent structure is broken: a parent that is not
    /// in the tree, a node that is its own ancestor, or a parent
    /// cycle. Structural writes refuse until the parent column is
    /// repaired by hand; `fix_tree` repairs left, right, and depth
    /// values, but it cannot invent a parent.
    #[status(422)]
    CorruptTree {
        /// What is broken, one entry per problem found.
        problems: Vec<String>,
    },

    /// The move or create would nest deeper than the options
    /// allow. Roots are depth `0`.
    #[status(422)]
    DepthExceeded {
        /// The depth the operation would reach.
        depth: i64,
        /// The maximum depth the options allow.
        max: i64,
    },

    /// The scoped tree holds more nodes than one structural write
    /// may read and rewrite. Scope the tree (one tree per tenant or
    /// menu) instead of growing one tree without bound.
    #[status(422)]
    TreeTooLarge {
        /// How many nodes the tree holds.
        given: usize,
        /// The limit.
        max: usize,
    },

    /// A plain model delete was refused because the node still has
    /// descendants, which would be left pointing at a parent that
    /// no longer exists. Use `delete_subtree` or
    /// `delete_promoting_children` instead.
    #[status(422)]
    HasDescendants {
        /// The node that still has descendants, as text.
        key: String,
        /// How many direct children it has.
        children: u64,
    },

    /// The left and right values would overflow `i64`. This means
    /// the stored values are corrupt (a real tree is dense from
    /// `1`); run `fix_tree` to renumber from the parent column.
    #[status(422)]
    TreeOverflow,

    /// The model's [`NestedSetOptions`](crate::NestedSetOptions)
    /// are inconsistent, such as using the key column as the left
    /// column, or a create tried to set the tree columns itself.
    /// This is a programming error, caught before any query.
    #[status(500)]
    InvalidOptions(String),

    /// The database query failed.
    #[status(500)]
    Database(laravel::Error),
}

impl fmt::Display for NestedSetError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MoveIntoOwnSubtree { key, target } => write!(
                formatter,
                "node `{key}` cannot move into its own subtree (target `{target}`)"
            ),
            Self::InvalidMove(message) => write!(formatter, "invalid move: {message}"),
            Self::NotInTree { key } => {
                write!(formatter, "row `{key}` is not in its tree")
            }
            Self::CorruptTree { problems } => write!(
                formatter,
                "the tree structure is corrupt: {}",
                problems.join("; ")
            ),
            Self::DepthExceeded { depth, max } => write!(
                formatter,
                "the tree would nest to depth {depth}, past the maximum of {max}"
            ),
            Self::TreeTooLarge { given, max } => write!(
                formatter,
                "the tree holds {given} nodes; at most {max} are allowed in one structural write"
            ),
            Self::HasDescendants { key, children } => write!(
                formatter,
                "node `{key}` still has {children} children; delete the subtree or promote the children instead"
            ),
            Self::TreeOverflow => write!(
                formatter,
                "the left and right values would overflow; the stored values are corrupt, run fix_tree"
            ),
            Self::InvalidOptions(message) => {
                write!(formatter, "invalid nested set options: {message}")
            }
            Self::Database(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for NestedSetError {}

impl From<laravel::Error> for NestedSetError {
    fn from(error: laravel::Error) -> Self {
        Self::Database(error)
    }
}

/// The result of a tree operation.
pub type NestedSetResult<T> = Result<T, NestedSetError>;
