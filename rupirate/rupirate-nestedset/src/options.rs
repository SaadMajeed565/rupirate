//! Per-model tree rules: which columns hold the parent, left,
//! right, and depth values, which rows form one tree, and how deep
//! the tree may nest.

use laravel::model::{Column, Model};

use crate::error::{NestedSetError, NestedSetResult};
use crate::scope::TreeScope;

/// The default maximum depth: roots are depth `0`, so a tree may
/// nest 100 levels below its roots. Deep enough for any menu or
/// category tree, shallow enough that a runaway append loop or a
/// hostile client nesting nodes forever hits a refusal instead of
/// an unbounded tree.
pub const DEFAULT_MAX_DEPTH: i64 = 100;

/// A model's tree rules, declared once in its
/// [`NestedSet`](crate::NestedSet) implementation.
///
/// ```ignore
/// impl NestedSet for Category {
///     fn nested_set_options() -> NestedSetOptions<Self> {
///         NestedSetOptions::create(
///             Category::parent_id,
///             Category::lft,
///             Category::rgt,
///             Category::depth,
///         )
///         .within(TreeScope::by(Category::tenant_id))
///     }
/// }
/// ```
///
/// The parent column is a nullable column of the model's key type,
/// and the left, right, and depth columns are `i64` columns, so
/// they cannot name columns the model does not have. Add them in a
/// migration, with indexes over the scope columns and the left
/// value, and over the parent column:
///
/// ```ignore
/// table.big_integer("parent_id").nullable();
/// table.big_integer("lft").default(0);
/// table.big_integer("rgt").default(0);
/// table.big_integer("depth").default(0);
/// table.index(["tenant_id", "lft"]);
/// table.index(["parent_id"]);
/// ```
///
/// Unique indexes over (scope, `lft`) and (scope, `rgt`) are safe:
/// structural rewrites move rows through temporary values first,
/// so no intermediate state collides. With unique indexes, two
/// creates racing for the same root position make the loser fail
/// instead of duplicating a value; without them, the next move or
/// `fix_tree` repairs the duplicate.
pub struct NestedSetOptions<M: Model> {
    parent_column: Column<M, Option<M::Key>>,
    left_column: Column<M, i64>,
    right_column: Column<M, i64>,
    depth_column: Column<M, i64>,
    scope: TreeScope<M>,
    place_when_creating: bool,
    max_depth: i64,
}

impl<M: Model> Clone for NestedSetOptions<M> {
    fn clone(&self) -> Self {
        Self {
            parent_column: self.parent_column,
            left_column: self.left_column,
            right_column: self.right_column,
            depth_column: self.depth_column,
            scope: self.scope.clone(),
            place_when_creating: self.place_when_creating,
            max_depth: self.max_depth,
        }
    }
}

impl<M: Model> NestedSetOptions<M> {
    /// A tree over `parent_column`, `left_column`, `right_column`,
    /// and `depth_column`, across the whole table, placing new
    /// rows as roots on create, nesting at most
    /// [`DEFAULT_MAX_DEPTH`] deep. Chain the other methods to
    /// change any of that.
    #[must_use]
    pub fn create(
        parent_column: Column<M, Option<M::Key>>,
        left_column: Column<M, i64>,
        right_column: Column<M, i64>,
        depth_column: Column<M, i64>,
    ) -> Self {
        Self {
            parent_column,
            left_column,
            right_column,
            depth_column,
            scope: TreeScope::whole_table(),
            place_when_creating: true,
            max_depth: DEFAULT_MAX_DEPTH,
        }
    }

    /// Keep one tree per scope instead of one per table, such as
    /// one tree per tenant. See [`TreeScope`].
    #[must_use]
    pub fn within(mut self, scope: TreeScope<M>) -> Self {
        self.scope = scope;
        self
    }

    /// Do not place new rows on create. The row keeps whatever the
    /// create set (or the column defaults) until a move or
    /// `fix_tree` places it. For imports that load a whole tree and
    /// then repair it once.
    #[must_use]
    pub fn do_not_place_when_creating(mut self) -> Self {
        self.place_when_creating = false;
        self
    }

    /// The deepest level a node may sit at. Roots are depth `0`,
    /// so `max_depth(0)` allows roots only. The default is
    /// [`DEFAULT_MAX_DEPTH`].
    #[must_use]
    pub fn max_depth(mut self, max_depth: i64) -> Self {
        self.max_depth = max_depth;
        self
    }

    /// The column that holds the parent key, or NULL for a root.
    #[must_use]
    pub fn parent_column(&self) -> Column<M, Option<M::Key>> {
        self.parent_column
    }

    /// The column that holds the left value.
    #[must_use]
    pub fn left_column(&self) -> Column<M, i64> {
        self.left_column
    }

    /// The column that holds the right value.
    #[must_use]
    pub fn right_column(&self) -> Column<M, i64> {
        self.right_column
    }

    /// The column that holds the depth.
    #[must_use]
    pub fn depth_column(&self) -> Column<M, i64> {
        self.depth_column
    }

    /// The parent column's name.
    #[must_use]
    pub fn parent_column_name(&self) -> &'static str {
        self.parent_column.name()
    }

    /// The left column's name.
    #[must_use]
    pub fn left_column_name(&self) -> &'static str {
        self.left_column.name()
    }

    /// The right column's name.
    #[must_use]
    pub fn right_column_name(&self) -> &'static str {
        self.right_column.name()
    }

    /// The depth column's name.
    #[must_use]
    pub fn depth_column_name(&self) -> &'static str {
        self.depth_column.name()
    }

    /// The scope one tree lives in.
    #[must_use]
    pub fn scope(&self) -> &TreeScope<M> {
        &self.scope
    }

    /// Whether new rows are placed as roots on create.
    #[must_use]
    pub fn places_when_creating(&self) -> bool {
        self.place_when_creating
    }

    /// The deepest level a node may sit at.
    #[must_use]
    pub fn maximum_depth(&self) -> i64 {
        self.max_depth
    }

    /// Check the options against the model's columns. Every
    /// operation runs this before its first query, so a bad
    /// declaration fails with a clear message instead of a database
    /// error.
    ///
    /// # Errors
    ///
    /// Fails when a tree column is the model's key, when two tree
    /// columns are the same column, when a scope column is a tree
    /// column, when a named column is not a column of the model, or
    /// when the maximum depth is negative.
    pub fn validate(&self) -> NestedSetResult<()> {
        if self.max_depth < 0 {
            return Err(NestedSetError::InvalidOptions(format!(
                "the maximum depth {} is negative; roots are depth 0",
                self.max_depth
            )));
        }
        let tree_columns = [
            self.parent_column_name(),
            self.left_column_name(),
            self.right_column_name(),
            self.depth_column_name(),
        ];
        for (index, column) in tree_columns.iter().enumerate() {
            if *column == M::META.key.name() {
                return Err(NestedSetError::InvalidOptions(format!(
                    "the tree column `{column}` is the key of model `{}`",
                    M::META.name
                )));
            }
            if tree_columns[..index].contains(column) {
                return Err(NestedSetError::InvalidOptions(format!(
                    "the tree column `{column}` is declared twice"
                )));
            }
            if !M::META.columns.iter().any(|field| field.name == *column) {
                return Err(NestedSetError::InvalidOptions(format!(
                    "`{column}` is not a column of model `{}`",
                    M::META.name
                )));
            }
        }
        for column in self.scope.columns() {
            if tree_columns.contains(&column) {
                return Err(NestedSetError::InvalidOptions(format!(
                    "the tree scope compares the tree column `{column}` itself"
                )));
            }
            if column == M::META.key.name() {
                return Err(NestedSetError::InvalidOptions(format!(
                    "the tree scope compares the key column `{column}`"
                )));
            }
            if !M::META.columns.iter().any(|field| field.name == column) {
                return Err(NestedSetError::InvalidOptions(format!(
                    "tree scope column `{column}` is not a column of model `{}`",
                    M::META.name
                )));
            }
        }
        Ok(())
    }
}
