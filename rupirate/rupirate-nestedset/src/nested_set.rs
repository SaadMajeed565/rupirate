//! The `NestedSet` trait a model implements.

use std::future::Future;

use laravel::db::{col, Builder, Condition};
use laravel::model::{Changes, Draft, Model};

use crate::engine::{self, DeleteMode, Move};
use crate::error::{NestedSetError, NestedSetResult};
use crate::integrity::{TreeIntegrity, TreeReport};
use crate::options::NestedSetOptions;

/// A model whose rows form a nested-set tree.
///
/// Implement `nested_set_options`, then call `tree_creating` from
/// the model's `Hooks` so new rows land as roots at the end of
/// their tree, `tree_updating` so a direct assignment cannot
/// corrupt the tree columns, and `tree_deleting` so a plain delete
/// cannot orphan descendants:
///
/// ```ignore
/// #[model(hooks)]
/// pub struct Category {
///     pub id: i64,
///     pub tenant_id: i64,
///     pub name: String,
///     pub parent_id: Option<i64>,
///     pub lft: i64,
///     pub rgt: i64,
///     pub depth: i64,
/// }
///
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
///
/// impl Hooks for Category {
///     async fn creating(category: &mut Draft<Self>) -> laravel::Result<()> {
///         Category::tree_creating(category).await
///     }
///
///     async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
///         Category::tree_updating(changes)
///     }
///
///     async fn deleting(&self) -> laravel::Result<()> {
///         self.tree_deleting().await
///     }
/// }
/// ```
///
/// Create a node, then place it with `append_to` (or
/// `prepend_to`, `insert_before`, `insert_after`). A create that
/// sets `parent_id` itself is refused: the framework runs the
/// creating hook before the insert, outside a transaction, so
/// shifting a subtree to make room there could not be made atomic
/// with the insert. `append_to` after the create is one call and
/// fully transactional.
///
/// Writes through a query (`Category::query().filter(..).update(..)`,
/// `insert`, `upsert`) run no hooks in Laravel Rust, so they place
/// no rows either. Import rows that way if you must, then run
/// `fix_tree` once to number them from the parent column.
pub trait NestedSet: Model {
    /// The model's tree rules.
    fn nested_set_options() -> NestedSetOptions<Self>;

    /// Place a new row as a root at the end of its tree. Call from
    /// `Hooks::creating`.
    ///
    /// # Errors
    ///
    /// Fails when the create sets the parent, left, right, or
    /// depth column itself (place the node with `append_to` after
    /// creating it), when a scope column is missing from the
    /// draft, when the tree is full, or when the query fails. The
    /// error stops the insert.
    fn tree_creating(
        draft: &mut Draft<Self>,
    ) -> impl Future<Output = laravel::Result<()>> + Send + '_ {
        async move {
            let options = Self::nested_set_options();
            if !options.places_when_creating() {
                return Ok(());
            }
            options.validate()?;
            if draft.get(options.left_column()).is_some()
                || draft.get(options.right_column()).is_some()
                || draft.get(options.depth_column()).is_some()
            {
                return Err(NestedSetError::InvalidOptions(
                    "a create cannot set the left, right, or depth column; \
                     create the node, then place it with append_to or a move"
                        .to_string(),
                )
                .into());
            }
            if let Some(Some(_)) = draft.get(options.parent_column()) {
                return Err(NestedSetError::InvalidOptions(
                    "a create cannot set the parent column; create the node as a root, \
                     then call append_to(parent)"
                        .to_string(),
                )
                .into());
            }
            let conditions = options.scope().conditions_for_draft(draft)?;
            let (lft, rgt) = engine::next_root_values::<Self>(&options, &conditions).await?;
            // The parent column stays unset, so the insert writes
            // its NULL default: a new node is a root.
            draft.set(options.left_column(), lft);
            draft.set(options.right_column(), rgt);
            draft.set(options.depth_column(), 0);
            Ok(())
        }
    }

    /// Refuse a direct change to the tree columns. Call from
    /// `Hooks::updating` so assigning `parent_id` and saving
    /// cannot bypass the move operations and corrupt the left and
    /// right values.
    ///
    /// # Errors
    ///
    /// Fails when the update changes the parent, left, right, or
    /// depth column. The error stops the update.
    fn tree_updating(changes: &Changes<Self>) -> laravel::Result<()> {
        let options = Self::nested_set_options();
        options.validate()?;
        let parent_changed = changes.has(options.parent_column())
            && changes.old(options.parent_column()) != changes.new(options.parent_column());
        let value_changed = |column: laravel::model::Column<Self, i64>| {
            changes.has(column) && changes.old(column) != changes.new(column)
        };
        // A scope column change hops the node (and strands its
        // subtree) into another tree with colliding values.
        let scope_changed = options
            .scope()
            .columns()
            .any(|column| changes.columns().any(|name| name == column));
        if parent_changed
            || scope_changed
            || value_changed(options.left_column())
            || value_changed(options.right_column())
            || value_changed(options.depth_column())
        {
            return Err(NestedSetError::InvalidOptions(
                "the parent, left, right, and depth columns are managed by the tree; \
                 move the node with append_to, insert_before, make_root, or a sibling move"
                    .to_string(),
            )
            .into());
        }
        Ok(())
    }

    /// Refuse a plain delete of a node that still has children,
    /// which would leave them pointing at a parent that no longer
    /// exists. Call from `Hooks::deleting`. Deleting a leaf this
    /// way leaves a gap in the numbering; `delete_subtree`
    /// renumbers, and `fix_tree` repairs a gap.
    ///
    /// # Errors
    ///
    /// Fails when the node still has direct children, or when the
    /// query fails. The error stops the delete.
    fn tree_deleting(&self) -> impl Future<Output = laravel::Result<()>> + Send + '_ {
        async move {
            let options = Self::nested_set_options();
            options.validate()?;
            let conditions = options.scope().conditions_for_model(self);
            let key = engine::key_of(self);
            let mut query = laravel::model::__query::<Self>()
                .filter(col(options.parent_column_name()).eq(key.clone()));
            for condition in &conditions {
                query = query.filter(condition.clone());
            }
            let children = query.count().await?;
            if children > 0 {
                return Err(NestedSetError::HasDescendants {
                    key: key.to_string(),
                    children,
                }
                .into());
            }
            Ok(())
        }
    }

    /// The whole table in tree order (depth-first), as a query you
    /// can keep building on. Upstream's `defaultOrder`. Fixed
    /// scope conditions are applied; for a `by` scope, filter to
    /// one tree yourself, such as `.filter(Category::tenant_id.eq(1))`.
    fn tree_ordered() -> Builder<Self> {
        let options = Self::nested_set_options();
        let mut query = laravel::model::__query::<Self>();
        for condition in options.scope().fixed_conditions() {
            query = query.filter(condition);
        }
        query
            .order_by(col(options.left_column_name()).asc())
            .order_by(col(Self::META.key.name()).asc())
    }

    /// The roots, in order, as a query you can keep building on.
    /// Fixed scope conditions are applied; for a `by` scope,
    /// filter to one tree yourself.
    fn tree_roots() -> Builder<Self> {
        let options = Self::nested_set_options();
        let mut query =
            laravel::model::__query::<Self>().filter(col(options.parent_column_name()).is_null());
        for condition in options.scope().fixed_conditions() {
            query = query.filter(condition);
        }
        query
            .order_by(col(options.left_column_name()).asc())
            .order_by(col(Self::META.key.name()).asc())
    }

    /// The parent key on the loaded model, or `None` for a root.
    fn parent_key(&self) -> Option<Self::Key> {
        Self::nested_set_options().parent_column().get(self).clone()
    }

    /// The left value on the loaded model.
    fn left_value(&self) -> i64 {
        *Self::nested_set_options().left_column().get(self)
    }

    /// The right value on the loaded model.
    fn right_value(&self) -> i64 {
        *Self::nested_set_options().right_column().get(self)
    }

    /// The depth on the loaded model. Roots are depth `0`.
    fn tree_depth(&self) -> i64 {
        *Self::nested_set_options().depth_column().get(self)
    }

    /// Whether the loaded model is a root.
    fn is_root(&self) -> bool {
        self.parent_key().is_none()
    }

    /// Whether the loaded model has no descendants, by its stored
    /// values.
    fn is_leaf(&self) -> bool {
        self.right_value().checked_sub(self.left_value()) == Some(1)
    }

    /// How many descendants the loaded model's stored values
    /// bound. `0` when the stored values cannot bound a subtree;
    /// `verify_tree` reports that corruption properly.
    fn descendant_count(&self) -> i64 {
        match self.right_value().checked_sub(self.left_value()) {
            Some(span) if span >= 1 && span % 2 == 1 => (span - 1) / 2,
            _ => 0,
        }
    }

    /// Whether this node bounds `other`, by the loaded values.
    /// Both models must be from the same tree; values from
    /// different scoped trees are not comparable.
    fn is_ancestor_of(&self, other: &Self) -> bool {
        self.left_value() < other.left_value() && self.right_value() > other.right_value()
    }

    /// Whether `other` bounds this node, by the loaded values.
    /// Both models must be from the same tree.
    fn is_descendant_of(&self, other: &Self) -> bool {
        other.is_ancestor_of(self)
    }

    /// The node's ancestors, root first. Read fresh from the
    /// database, so a stale loaded model still answers for the
    /// tree as it is.
    ///
    /// # Errors
    ///
    /// Fails when the row is no longer in its tree, or when the
    /// query fails.
    fn ancestors(&self) -> impl Future<Output = NestedSetResult<Vec<Self>>> + Send + '_ {
        async move {
            let (options, conditions, fresh) = self.fresh().await?;
            let row = engine::node_row(&options, &fresh);
            let mut query = laravel::model::__query::<Self>()
                .filter(col(options.left_column_name()).lt(row.lft))
                .filter(col(options.right_column_name()).gt(row.rgt));
            for condition in &conditions {
                query = query.filter(condition.clone());
            }
            Ok(query
                .order_by(col(options.left_column_name()).asc())
                .limit(crate::tree::MAX_TREE_NODES as u64)
                .get()
                .await?)
        }
    }

    /// The node's descendants, in tree order. Read fresh.
    ///
    /// # Errors
    ///
    /// Fails when the row is no longer in its tree, or when the
    /// query fails.
    fn descendants(&self) -> impl Future<Output = NestedSetResult<Vec<Self>>> + Send + '_ {
        async move {
            let (options, conditions, fresh) = self.fresh().await?;
            let row = engine::node_row(&options, &fresh);
            let mut query = laravel::model::__query::<Self>()
                .filter(col(options.left_column_name()).gt(row.lft))
                .filter(col(options.right_column_name()).lt(row.rgt));
            for condition in &conditions {
                query = query.filter(condition.clone());
            }
            Ok(query
                .order_by(col(options.left_column_name()).asc())
                .limit(crate::tree::MAX_TREE_NODES as u64)
                .get()
                .await?)
        }
    }

    /// The node's direct children, in order. Read fresh.
    ///
    /// # Errors
    ///
    /// Fails when the row is no longer in its tree, or when the
    /// query fails.
    fn children(&self) -> impl Future<Output = NestedSetResult<Vec<Self>>> + Send + '_ {
        async move {
            let (options, conditions, fresh) = self.fresh().await?;
            let key = engine::key_of(&fresh);
            let mut query =
                laravel::model::__query::<Self>().filter(col(options.parent_column_name()).eq(key));
            for condition in &conditions {
                query = query.filter(condition.clone());
            }
            Ok(query
                .order_by(col(options.left_column_name()).asc())
                .order_by(col(Self::META.key.name()).asc())
                .limit(crate::tree::MAX_TREE_NODES as u64)
                .get()
                .await?)
        }
    }

    /// The node's siblings, in order, not including itself. Read
    /// fresh.
    ///
    /// # Errors
    ///
    /// Fails when the row is no longer in its tree, or when the
    /// query fails.
    fn siblings(&self) -> impl Future<Output = NestedSetResult<Vec<Self>>> + Send + '_ {
        async move {
            let (options, conditions, fresh) = self.fresh().await?;
            let row = engine::node_row(&options, &fresh);
            let parent_condition = match &row.parent {
                Some(parent) => col(options.parent_column_name()).eq(parent.clone()),
                None => col(options.parent_column_name()).is_null(),
            };
            let mut query = laravel::model::__query::<Self>()
                .filter(parent_condition)
                .filter(col(Self::META.key.name()).ne(row.key));
            for condition in &conditions {
                query = query.filter(condition.clone());
            }
            Ok(query
                .order_by(col(options.left_column_name()).asc())
                .order_by(col(Self::META.key.name()).asc())
                .limit(crate::tree::MAX_TREE_NODES as u64)
                .get()
                .await?)
        }
    }

    /// The node's parent, or `None` for a root. Read fresh.
    ///
    /// # Errors
    ///
    /// Fails when the row is no longer in its tree, when its
    /// parent is missing from the tree, or when the query fails.
    fn parent_node(&self) -> impl Future<Output = NestedSetResult<Option<Self>>> + Send + '_ {
        async move {
            let (options, conditions, fresh) = self.fresh().await?;
            let row = engine::node_row(&options, &fresh);
            let Some(parent) = row.parent else {
                return Ok(None);
            };
            let mut query = laravel::model::__query::<Self>()
                .filter(col(Self::META.key.name()).eq(parent.clone()));
            for condition in &conditions {
                query = query.filter(condition.clone());
            }
            match query.first().await? {
                Some(model) => Ok(Some(model)),
                None => Err(NestedSetError::NotInTree {
                    key: parent.to_string(),
                }),
            }
        }
    }

    /// Make the node the last child of `parent`, with its whole
    /// subtree. Returns `false` when it already is. Upstream's
    /// `appendToNode`. The node's own tree fields are updated;
    /// reload `parent` if you need its new values.
    ///
    /// # Errors
    ///
    /// Fails when `parent` is inside the node's subtree, when
    /// either row is not in the same tree, when the move would
    /// nest past the maximum depth, or when the query fails.
    /// Nothing is written on failure.
    fn append_to(
        &mut self,
        parent: &Self,
    ) -> impl Future<Output = NestedSetResult<bool>> + Send + '_ {
        movement(self, Move::AppendTo(engine::key_of(parent)))
    }

    /// Make the node the first child of `parent`, with its whole
    /// subtree. Returns `false` when it already is. Upstream's
    /// `prependToNode`.
    ///
    /// # Errors
    ///
    /// Fails the same way [`append_to`](NestedSet::append_to)
    /// does.
    fn prepend_to(
        &mut self,
        parent: &Self,
    ) -> impl Future<Output = NestedSetResult<bool>> + Send + '_ {
        movement(self, Move::PrependTo(engine::key_of(parent)))
    }

    /// Move the node, with its subtree, to just before `sibling`,
    /// under `sibling`'s parent. Returns `false` when it is
    /// already there. Upstream's `beforeNode`.
    ///
    /// # Errors
    ///
    /// Fails when `sibling` is the node itself or inside its
    /// subtree, when either row is not in the same tree, when the
    /// move would nest past the maximum depth, or when the query
    /// fails.
    fn insert_before(
        &mut self,
        sibling: &Self,
    ) -> impl Future<Output = NestedSetResult<bool>> + Send + '_ {
        movement(self, Move::Before(engine::key_of(sibling)))
    }

    /// Move the node, with its subtree, to just after `sibling`,
    /// under `sibling`'s parent. Returns `false` when it is
    /// already there. Upstream's `afterNode`.
    ///
    /// # Errors
    ///
    /// Fails the same way
    /// [`insert_before`](NestedSet::insert_before) does.
    fn insert_after(
        &mut self,
        sibling: &Self,
    ) -> impl Future<Output = NestedSetResult<bool>> + Send + '_ {
        movement(self, Move::After(engine::key_of(sibling)))
    }

    /// Make the node the last root, with its whole subtree.
    /// Returns `false` when it already is. Upstream's `makeRoot`.
    ///
    /// # Errors
    ///
    /// Fails when the row is not in its tree, or when the query
    /// fails.
    fn make_root(&mut self) -> impl Future<Output = NestedSetResult<bool>> + Send + '_ {
        movement(self, Move::MakeRoot)
    }

    /// Make the node the first root, with its whole subtree.
    /// Returns `false` when it already is.
    ///
    /// # Errors
    ///
    /// Fails when the row is not in its tree, or when the query
    /// fails.
    fn make_root_first(&mut self) -> impl Future<Output = NestedSetResult<bool>> + Send + '_ {
        movement(self, Move::MakeRootFirst)
    }

    /// Swap the node with the sibling before it. Returns `false`
    /// when it is already first. Upstream's `up`.
    ///
    /// # Errors
    ///
    /// Fails when the row is not in its tree, or when the query
    /// fails.
    fn move_up(&mut self) -> impl Future<Output = NestedSetResult<bool>> + Send + '_ {
        movement(self, Move::Up)
    }

    /// Swap the node with the sibling after it. Returns `false`
    /// when it is already last. Upstream's `down`.
    ///
    /// # Errors
    ///
    /// Fails when the row is not in its tree, or when the query
    /// fails.
    fn move_down(&mut self) -> impl Future<Output = NestedSetResult<bool>> + Send + '_ {
        movement(self, Move::Down)
    }

    /// Delete the node and every descendant, then renumber the
    /// tree densely. Returns how many rows were deleted. This is
    /// the delete upstream performs by default; here it is
    /// explicit, so a plain model delete never silently takes a
    /// subtree with it.
    ///
    /// # Errors
    ///
    /// Fails when the row is not in its tree, when the tree
    /// structure is corrupt, or when the query fails. Nothing is
    /// deleted on failure.
    fn delete_subtree(&mut self) -> impl Future<Output = NestedSetResult<usize>> + Send + '_ {
        deletion(self, DeleteMode::Subtree)
    }

    /// Delete the node only, promoting its children into its
    /// place under its parent, in order, then renumber the tree
    /// densely. Returns `1`.
    ///
    /// # Errors
    ///
    /// Fails the same way
    /// [`delete_subtree`](NestedSet::delete_subtree) does.
    fn delete_promoting_children(
        &mut self,
    ) -> impl Future<Output = NestedSetResult<usize>> + Send + '_ {
        deletion(self, DeleteMode::PromoteChildren)
    }

    /// Check this node's tree without writing: every stored left,
    /// right, and depth value against the dense values the parent
    /// column assigns. Upstream's `countErrors`, with the errors
    /// spelled out.
    ///
    /// # Errors
    ///
    /// Fails when the options are invalid, the tree is too large,
    /// or the query fails. A corrupt tree is a report, not an
    /// error.
    fn verify_tree(&self) -> impl Future<Output = NestedSetResult<TreeReport>> + Send + '_ {
        async move {
            let options = Self::nested_set_options();
            let conditions = options.scope().conditions_for_model(self);
            TreeIntegrity::check(&options, &conditions).await
        }
    }

    /// Repair this node's tree: renumber it densely from the
    /// parent column, preserving sibling order, and report what
    /// was wrong and how many rows were rewritten. Upstream's
    /// `fixTree`.
    ///
    /// # Errors
    ///
    /// Fails with `CorruptTree`, writing nothing, when the parent
    /// column itself is broken (a missing parent or a cycle).
    /// Also fails when the options are invalid, the tree is too
    /// large, or the query fails.
    fn fix_tree(&self) -> impl Future<Output = NestedSetResult<TreeReport>> + Send + '_ {
        async move {
            let options = Self::nested_set_options();
            let conditions = options.scope().conditions_for_model(self);
            TreeIntegrity::fix(options, conditions).await
        }
    }

    /// The options, this node's scope conditions, and the row as
    /// it is now. Not part of the public API surface beyond this
    /// trait's own methods.
    #[doc(hidden)]
    fn fresh(
        &self,
    ) -> impl Future<Output = NestedSetResult<(NestedSetOptions<Self>, Vec<Condition>, Self)>> + Send + '_
    {
        async move {
            let options = Self::nested_set_options();
            options.validate()?;
            let conditions = options.scope().conditions_for_model(self);
            let key = engine::key_of(self);
            let mut query = laravel::model::__query::<Self>()
                .filter(col(Self::META.key.name()).eq(key.clone()));
            for condition in &conditions {
                query = query.filter(condition.clone());
            }
            match query.first().await? {
                Some(model) => Ok((options, conditions, model)),
                None => Err(NestedSetError::NotInTree {
                    key: key.to_string(),
                }),
            }
        }
    }
}

async fn movement<M: NestedSet>(model: &mut M, movement: Move<M::Key>) -> NestedSetResult<bool> {
    let options = M::nested_set_options();
    let conditions = options.scope().conditions_for_model(model);
    let key = engine::key_of(model);
    let (changed, assignment) =
        engine::move_node(options.clone(), conditions, key, movement).await?;
    *options.parent_column().__get_mut(model) = assignment.parent;
    *options.left_column().__get_mut(model) = assignment.lft;
    *options.right_column().__get_mut(model) = assignment.rgt;
    *options.depth_column().__get_mut(model) = assignment.depth;
    Ok(changed)
}

async fn deletion<M: NestedSet>(model: &mut M, mode: DeleteMode) -> NestedSetResult<usize> {
    let options = M::nested_set_options();
    let conditions = options.scope().conditions_for_model(model);
    let key = engine::key_of(model);
    engine::delete_node(options, conditions, key, mode).await
}
