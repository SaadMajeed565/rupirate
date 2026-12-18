//! The engine every structural write runs through.
//!
//! One algorithm for moves, deletes, and repair: inside a
//! transaction, read the whole scoped tree in left order (locking
//! its rows where the database supports it), rebuild the tree from
//! the parent column in memory, validate and apply the operation
//! against that fresh structure, then rewrite the left, right, and
//! depth values densely - `1` to `2 * nodes` - touching only rows
//! whose values change, through temporary values so a unique index
//! never sees a collision. Two moves racing on the same tree
//! therefore serialize on the row locks (or retry on a deadlock),
//! and each validates against the tree the other left behind. Gaps
//! and duplicates left by deletes or manual edits are repaired by
//! the next structural write instead of being carried forever,
//! which is where this deliberately differs from upstream's
//! shift-by-arithmetic updates.
//!
//! The parent column is the source of truth for structure; the
//! left and right values only order siblings. A parent that points
//! outside the tree, at the node itself, or around a cycle is
//! corrupt structure: structural writes refuse and write nothing,
//! because no renumbering can invent the missing parent.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex};

use laravel::db::{col, Condition, Values};
use laravel::model::Model;

use crate::error::{NestedSetError, NestedSetResult};
use crate::options::NestedSetOptions;
use crate::tree::MAX_TREE_NODES;

/// One row's tree columns, as read from the database.
#[derive(Debug, Clone)]
pub(crate) struct NodeRow<K> {
    pub key: K,
    pub parent: Option<K>,
    pub lft: i64,
    pub rgt: i64,
    pub depth: i64,
}

/// The tree rebuilt from the parent column: root order, child
/// order per parent, and each node's parent. Sibling order is the
/// order rows were read in (left value, then key), so a renumber
/// preserves the visible order even when stored values have gaps.
#[derive(Debug, Clone)]
pub(crate) struct Structure<K> {
    pub roots: Vec<K>,
    pub children: HashMap<K, Vec<K>>,
    pub parent: HashMap<K, Option<K>>,
}

/// Where a move sends a node.
#[derive(Debug, Clone)]
pub(crate) enum Move<K> {
    AppendTo(K),
    PrependTo(K),
    Before(K),
    After(K),
    MakeRoot,
    MakeRootFirst,
    Up,
    Down,
}

/// How a delete treats the node's descendants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeleteMode {
    Subtree,
    PromoteChildren,
}

/// The values one node holds after a structural write.
#[derive(Debug, Clone)]
pub(crate) struct Assignment<K> {
    pub parent: Option<K>,
    pub lft: i64,
    pub rgt: i64,
    pub depth: i64,
}

/// Run `operation` in a transaction on the model's connection,
/// retrying the whole operation when the database cancels it for a
/// deadlock or a lock it cannot get. The typed error survives the
/// round trip through the framework's transaction callback, which
/// only carries `laravel::Error`.
pub(crate) async fn transact<M, T, F, Fut>(operation: F) -> NestedSetResult<T>
where
    M: Model,
    T: Send,
    F: Fn() -> Fut + Clone + Send,
    Fut: Future<Output = NestedSetResult<T>> + Send,
{
    let connection = match M::META.connection {
        Some(name) => laravel::db::connection(name)?,
        None => laravel::db::default_connection()?,
    };
    let captured: Arc<Mutex<Option<NestedSetError>>> = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&captured);
    let result = connection
        .transaction_with_attempts(3, async move |_tx: &mut laravel::db::Transaction<'_>| {
            // Clear any typed error an earlier attempt captured, so a
            // retry that fails differently reports its own failure.
            if let Ok(mut guard) = slot.lock() {
                *guard = None;
            }
            match operation().await {
                Ok(value) => Ok(value),
                Err(error) => {
                    if let Ok(mut guard) = slot.lock() {
                        *guard = Some(error.clone());
                    }
                    Err(laravel::Error::from(error))
                }
            }
        })
        .await;
    match result {
        Ok(value) => Ok(value),
        Err(error) => match captured.lock().ok().and_then(|mut guard| guard.take()) {
            Some(typed) => Err(typed),
            None => Err(NestedSetError::Database(error)),
        },
    }
}

pub(crate) fn key_of<M: Model>(model: &M) -> M::Key {
    M::META.key.get(model).clone()
}

pub(crate) fn node_row<M: Model>(options: &NestedSetOptions<M>, model: &M) -> NodeRow<M::Key> {
    NodeRow {
        key: key_of(model),
        parent: options.parent_column().get(model).clone(),
        lft: *options.left_column().get(model),
        rgt: *options.right_column().get(model),
        depth: *options.depth_column().get(model),
    }
}

/// Read the scoped tree's rows in left order, key as tiebreak so
/// duplicate left values still read in a stable sequence. `lock`
/// takes row locks where the database has them; SQLite has none
/// and serializes writers itself.
pub(crate) async fn fetch_scope<M: Model>(
    options: &NestedSetOptions<M>,
    conditions: &[Condition],
    lock: bool,
) -> NestedSetResult<Vec<M>> {
    let mut query = laravel::model::__query::<M>();
    for condition in conditions {
        query = query.filter(condition.clone());
    }
    // Count before loading, so a hostile or runaway tree is
    // refused without pulling the whole scope into memory.
    let count = query.clone().count().await?;
    if count as usize > MAX_TREE_NODES {
        return Err(NestedSetError::TreeTooLarge {
            given: count as usize,
            max: MAX_TREE_NODES,
        });
    }
    let query = query
        .order_by(col(options.left_column_name()).asc())
        .order_by(col(M::META.key.name()).asc());
    let query = if lock { query.lock_for_update() } else { query };
    let rows = query.get().await?;
    if rows.len() > MAX_TREE_NODES {
        return Err(NestedSetError::TreeTooLarge {
            given: rows.len(),
            max: MAX_TREE_NODES,
        });
    }
    Ok(rows)
}

pub(crate) fn rows_of<M: Model>(
    options: &NestedSetOptions<M>,
    models: &[M],
) -> Vec<NodeRow<M::Key>> {
    models
        .iter()
        .map(|model| node_row(options, model))
        .collect()
}

/// Rebuild the tree from the parent column. Returns every
/// structural problem found instead of a structure when the parent
/// column cannot describe a tree: a parent outside the scope, a
/// node that is its own parent, or nodes no root can reach (a
/// parent cycle).
pub(crate) fn build_structure<K>(rows: &[NodeRow<K>]) -> Result<Structure<K>, Vec<String>>
where
    K: Clone + Eq + std::hash::Hash + std::fmt::Display,
{
    let keys: HashSet<&K> = rows.iter().map(|row| &row.key).collect();
    let mut problems = Vec::new();
    let mut structure = Structure {
        roots: Vec::new(),
        children: HashMap::new(),
        parent: HashMap::new(),
    };
    for row in rows {
        structure.parent.insert(row.key.clone(), row.parent.clone());
        match &row.parent {
            None => structure.roots.push(row.key.clone()),
            Some(parent) if *parent == row.key => {
                problems.push(format!("node `{}` is its own parent", row.key));
            }
            Some(parent) if !keys.contains(parent) => {
                problems.push(format!(
                    "node `{}` has parent `{parent}`, which is not in the tree",
                    row.key
                ));
            }
            Some(parent) => {
                structure
                    .children
                    .entry(parent.clone())
                    .or_default()
                    .push(row.key.clone());
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    // Every node must be reachable from a root. A parent cycle is
    // a set of nodes whose parents all exist but that no root
    // reaches.
    let mut reached: HashSet<&K> = HashSet::new();
    let mut stack: Vec<&K> = structure.roots.iter().collect();
    while let Some(key) = stack.pop() {
        if reached.insert(key) {
            if let Some(children) = structure.children.get(key) {
                stack.extend(children.iter());
            }
        }
    }
    if reached.len() != rows.len() {
        let mut unreachable: Vec<String> = rows
            .iter()
            .filter(|row| !reached.contains(&row.key))
            .map(|row| row.key.to_string())
            .collect();
        unreachable.sort();
        problems.push(format!(
            "nodes {} form a parent cycle or hang below one",
            unreachable.join(", ")
        ));
        return Err(problems);
    }
    Ok(structure)
}

/// Every key in `key`'s subtree, `key` included.
pub(crate) fn subtree_keys<K>(structure: &Structure<K>, key: &K) -> HashSet<K>
where
    K: Clone + Eq + std::hash::Hash,
{
    let mut keys = HashSet::new();
    let mut stack = vec![key.clone()];
    while let Some(current) = stack.pop() {
        if keys.insert(current.clone()) {
            if let Some(children) = structure.children.get(&current) {
                stack.extend(children.iter().cloned());
            }
        }
    }
    keys
}

/// Dense left, right, and depth values for the whole structure:
/// a depth-first walk assigning `1..=2 * nodes`. Iterative, so a
/// corrupt or hostile deep chain cannot overflow the call stack
/// before the depth check refuses it.
pub(crate) fn assign<K>(structure: &Structure<K>) -> HashMap<K, Assignment<K>>
where
    K: Clone + Eq + std::hash::Hash,
{
    let mut assignments: HashMap<K, Assignment<K>> = HashMap::new();
    let mut next: i64 = 1;
    // (key, depth, entered) - the second visit assigns the right
    // value after every descendant has been numbered.
    let mut stack: Vec<(K, i64, bool)> = structure
        .roots
        .iter()
        .rev()
        .map(|key| (key.clone(), 0, false))
        .collect();
    while let Some((key, depth, entered)) = stack.pop() {
        if entered {
            if let Some(assignment) = assignments.get_mut(&key) {
                assignment.rgt = next;
            }
            next += 1;
            continue;
        }
        assignments.insert(
            key.clone(),
            Assignment {
                parent: structure.parent.get(&key).cloned().unwrap_or(None),
                lft: next,
                rgt: 0,
                depth,
            },
        );
        next += 1;
        stack.push((key.clone(), depth, true));
        if let Some(children) = structure.children.get(&key) {
            for child in children.iter().rev() {
                stack.push((child.clone(), depth + 1, false));
            }
        }
    }
    assignments
}

fn sibling_list<'a, K>(structure: &'a mut Structure<K>, parent: &Option<K>) -> &'a mut Vec<K>
where
    K: Clone + Eq + std::hash::Hash,
{
    match parent {
        None => &mut structure.roots,
        Some(parent) => structure.children.entry(parent.clone()).or_default(),
    }
}

fn detach<K>(structure: &mut Structure<K>, key: &K)
where
    K: Clone + Eq + std::hash::Hash,
{
    let parent = structure.parent.get(key).cloned().unwrap_or(None);
    sibling_list(structure, &parent).retain(|candidate| candidate != key);
}

/// Apply a move to the in-memory structure. Returns whether the
/// node's place changed. Refusals write nothing: the caller only
/// persists the structure after this succeeds.
pub(crate) fn apply_move<K>(
    structure: &mut Structure<K>,
    key: &K,
    movement: &Move<K>,
) -> NestedSetResult<bool>
where
    K: Clone + Eq + std::hash::Hash + std::fmt::Display,
{
    if !structure.parent.contains_key(key) {
        return Err(NestedSetError::NotInTree {
            key: key.to_string(),
        });
    }
    let subtree = subtree_keys(structure, key);
    let target_of = |target: &K| -> NestedSetResult<()> {
        if !structure.parent.contains_key(target) {
            return Err(NestedSetError::NotInTree {
                key: target.to_string(),
            });
        }
        Ok(())
    };
    let into_subtree = |target: &K| NestedSetError::MoveIntoOwnSubtree {
        key: key.to_string(),
        target: target.to_string(),
    };

    match movement {
        Move::AppendTo(target) | Move::PrependTo(target) => {
            target_of(target)?;
            if subtree.contains(target) {
                return Err(into_subtree(target));
            }
            let append = matches!(movement, Move::AppendTo(_));
            let siblings = structure.children.get(target).cloned().unwrap_or_default();
            let already = structure.parent.get(key) == Some(&Some(target.clone()))
                && if append {
                    siblings.last() == Some(key)
                } else {
                    siblings.first() == Some(key)
                };
            if already {
                return Ok(false);
            }
            detach(structure, key);
            let list = sibling_list(structure, &Some(target.clone()));
            if append {
                list.push(key.clone());
            } else {
                list.insert(0, key.clone());
            }
            structure.parent.insert(key.clone(), Some(target.clone()));
            Ok(true)
        }
        Move::Before(target) | Move::After(target) => {
            target_of(target)?;
            if target == key {
                return Err(NestedSetError::InvalidMove(format!(
                    "node `{key}` cannot be inserted next to itself"
                )));
            }
            if subtree.contains(target) {
                return Err(into_subtree(target));
            }
            let before = matches!(movement, Move::Before(_));
            let new_parent = structure.parent.get(target).cloned().unwrap_or(None);
            let siblings = match &new_parent {
                None => structure.roots.clone(),
                Some(parent) => structure.children.get(parent).cloned().unwrap_or_default(),
            };
            let position = |wanted: &K| siblings.iter().position(|candidate| candidate == wanted);
            let already = structure.parent.get(key) == Some(&new_parent)
                && match (position(key), position(target)) {
                    (Some(mine), Some(theirs)) => {
                        if before {
                            mine + 1 == theirs
                        } else {
                            theirs + 1 == mine
                        }
                    }
                    _ => false,
                };
            if already {
                return Ok(false);
            }
            detach(structure, key);
            let list = sibling_list(structure, &new_parent);
            let index = list
                .iter()
                .position(|candidate| candidate == target)
                .unwrap_or(list.len());
            list.insert(if before { index } else { index + 1 }, key.clone());
            structure.parent.insert(key.clone(), new_parent);
            Ok(true)
        }
        Move::MakeRoot | Move::MakeRootFirst => {
            let first = matches!(movement, Move::MakeRootFirst);
            let already = structure.parent.get(key) == Some(&None)
                && if first {
                    structure.roots.first() == Some(key)
                } else {
                    structure.roots.last() == Some(key)
                };
            if already {
                return Ok(false);
            }
            detach(structure, key);
            if first {
                structure.roots.insert(0, key.clone());
            } else {
                structure.roots.push(key.clone());
            }
            structure.parent.insert(key.clone(), None);
            Ok(true)
        }
        Move::Up | Move::Down => {
            let parent = structure.parent.get(key).cloned().unwrap_or(None);
            let list = sibling_list(structure, &parent);
            let Some(index) = list.iter().position(|candidate| candidate == key) else {
                return Ok(false);
            };
            let other = if matches!(movement, Move::Up) {
                index.checked_sub(1)
            } else if index + 1 < list.len() {
                Some(index + 1)
            } else {
                None
            };
            match other {
                Some(other) => {
                    list.swap(index, other);
                    Ok(true)
                }
                None => Ok(false),
            }
        }
    }
}

/// A range of temporary values disjoint from every current and
/// final left/right value, for the first phase of a rewrite.
/// Prefers below both ranges; falls back above both when the
/// values sit near `i64::MIN`.
fn temporary_values(
    current: &[i64],
    final_values: &[i64],
    count: usize,
) -> NestedSetResult<Vec<i64>> {
    let count_i64 = i64::try_from(count).map_err(|_| NestedSetError::TreeOverflow)?;
    let lowest = current
        .iter()
        .chain(final_values.iter())
        .min()
        .copied()
        .unwrap_or(0);
    if let Some(start) = lowest.checked_sub(count_i64 + 1) {
        return Ok((0..count_i64).map(|offset| start + offset).collect());
    }
    let highest = current
        .iter()
        .chain(final_values.iter())
        .max()
        .copied()
        .unwrap_or(0);
    let start = highest
        .checked_add(1)
        .filter(|start| start.checked_add(count_i64 - 1).is_some())
        .ok_or(NestedSetError::TreeOverflow)?;
    Ok((0..count_i64).map(|offset| start + offset).collect())
}

/// Write `assignments` for rows in the scope, in two phases
/// through temporary left/right values so a unique index over the
/// scope and left (or right) columns never sees a transient
/// collision. Rows already holding their final values are not
/// touched. A row that no longer matches the scope fails the
/// whole rewrite. Returns how many rows were rewritten.
pub(crate) async fn rewrite<M: Model>(
    options: &NestedSetOptions<M>,
    conditions: &[Condition],
    current: &[NodeRow<M::Key>],
    assignments: &HashMap<M::Key, Assignment<M::Key>>,
) -> NestedSetResult<usize> {
    let current_by_key: HashMap<&M::Key, &NodeRow<M::Key>> =
        current.iter().map(|row| (&row.key, row)).collect();
    let changed: Vec<(&M::Key, &Assignment<M::Key>)> = assignments
        .iter()
        .filter(|(key, assignment)| match current_by_key.get(key) {
            Some(row) => {
                row.parent != assignment.parent
                    || row.lft != assignment.lft
                    || row.rgt != assignment.rgt
                    || row.depth != assignment.depth
            }
            None => true,
        })
        .collect();
    if changed.is_empty() {
        return Ok(0);
    }
    let current_values: Vec<i64> = current.iter().flat_map(|row| [row.lft, row.rgt]).collect();
    let final_values: Vec<i64> = assignments
        .values()
        .flat_map(|assignment| [assignment.lft, assignment.rgt])
        .collect();
    let temporary = temporary_values(&current_values, &final_values, changed.len() * 2)?;

    // Phase one: park every changed row on temporary values.
    for (index, (key, _)) in changed.iter().enumerate() {
        let updated = scoped_update::<M>(conditions, key)
            .update_values(
                Values::new()
                    .set(options.left_column_name(), temporary[index * 2])
                    .set(options.right_column_name(), temporary[index * 2 + 1]),
            )
            .await?;
        if updated != 1 {
            return Err(NestedSetError::NotInTree {
                key: key.to_string(),
            });
        }
    }
    // Phase two: write the final parent, left, right, and depth.
    // A root's parent is written as a null expression: a generic
    // key type has no `Option<Key>` value conversion to rely on.
    for (key, assignment) in &changed {
        let values = match &assignment.parent {
            Some(parent) => Values::new().set(options.parent_column_name(), parent.clone()),
            None => Values::new().set(options.parent_column_name(), None::<laravel::db::Expr>),
        };
        let updated = scoped_update::<M>(conditions, key)
            .update_values(
                values
                    .set(options.left_column_name(), assignment.lft)
                    .set(options.right_column_name(), assignment.rgt)
                    .set(options.depth_column_name(), assignment.depth),
            )
            .await?;
        if updated != 1 {
            return Err(NestedSetError::NotInTree {
                key: key.to_string(),
            });
        }
    }
    Ok(changed.len())
}

fn scoped_update<M: Model>(conditions: &[Condition], key: &M::Key) -> laravel::db::Builder<M> {
    let mut query = laravel::model::__query::<M>().filter(col(M::META.key.name()).eq(key.clone()));
    for condition in conditions {
        query = query.filter(condition.clone());
    }
    query
}

/// Move one node. Returns whether its place changed, and the
/// values it holds afterwards.
pub(crate) async fn move_node<M: Model>(
    options: NestedSetOptions<M>,
    conditions: Vec<Condition>,
    key: M::Key,
    movement: Move<M::Key>,
) -> NestedSetResult<(bool, Assignment<M::Key>)> {
    options.validate()?;
    transact::<M, _, _, _>(move || {
        let options = options.clone();
        let conditions = conditions.clone();
        let key = key.clone();
        let movement = movement.clone();
        async move {
            let models = fetch_scope::<M>(&options, &conditions, true).await?;
            let rows = rows_of(&options, &models);
            let mut structure = build_structure(&rows)
                .map_err(|problems| NestedSetError::CorruptTree { problems })?;
            let changed = apply_move(&mut structure, &key, &movement)?;
            let assignments = assign(&structure);
            // The depth limit binds the moved subtree, not parts
            // of the tree this move does not touch.
            let subtree = subtree_keys(&structure, &key);
            let deepest = subtree
                .iter()
                .filter_map(|member| assignments.get(member))
                .map(|assignment| assignment.depth)
                .max()
                .unwrap_or(0);
            if deepest > options.maximum_depth() {
                return Err(NestedSetError::DepthExceeded {
                    depth: deepest,
                    max: options.maximum_depth(),
                });
            }
            rewrite::<M>(&options, &conditions, &rows, &assignments).await?;
            let assignment =
                assignments
                    .get(&key)
                    .cloned()
                    .ok_or_else(|| NestedSetError::NotInTree {
                        key: key.to_string(),
                    })?;
            Ok((changed, assignment))
        }
    })
    .await
}

/// Delete one node, with its subtree or promoting its children
/// into its place. Returns how many rows were deleted.
pub(crate) async fn delete_node<M: Model>(
    options: NestedSetOptions<M>,
    conditions: Vec<Condition>,
    key: M::Key,
    mode: DeleteMode,
) -> NestedSetResult<usize> {
    options.validate()?;
    transact::<M, _, _, _>(move || {
        let options = options.clone();
        let conditions = conditions.clone();
        let key = key.clone();
        async move {
            let models = fetch_scope::<M>(&options, &conditions, true).await?;
            let rows = rows_of(&options, &models);
            let mut structure = build_structure(&rows)
                .map_err(|problems| NestedSetError::CorruptTree { problems })?;
            if !structure.parent.contains_key(&key) {
                return Err(NestedSetError::NotInTree {
                    key: key.to_string(),
                });
            }
            let parent = structure.parent.get(&key).cloned().unwrap_or(None);
            let removed: Vec<M::Key> = match mode {
                DeleteMode::Subtree => subtree_keys(&structure, &key).into_iter().collect(),
                DeleteMode::PromoteChildren => vec![key.clone()],
            };
            // Splice the children into the node's place, in order,
            // before detaching it.
            if mode == DeleteMode::PromoteChildren {
                let children = structure.children.get(&key).cloned().unwrap_or_default();
                let list = sibling_list(&mut structure, &parent);
                if let Some(index) = list.iter().position(|candidate| candidate == &key) {
                    list.splice(index..index, children.iter().cloned());
                }
                for child in &children {
                    structure.parent.insert(child.clone(), parent.clone());
                }
            }
            detach(&mut structure, &key);
            for gone in &removed {
                structure.parent.remove(gone);
                structure.children.remove(gone);
            }

            let mut query = laravel::model::__query::<M>()
                .filter(col(M::META.key.name()).is_in(removed.clone()));
            for condition in &conditions {
                query = query.filter(condition.clone());
            }
            let deleted = query.delete().await?;
            if deleted != removed.len() as u64 {
                return Err(NestedSetError::NotInTree {
                    key: key.to_string(),
                });
            }
            let assignments = assign(&structure);
            let remaining: Vec<NodeRow<M::Key>> = rows
                .into_iter()
                .filter(|row| !removed.contains(&row.key))
                .collect();
            rewrite::<M>(&options, &conditions, &remaining, &assignments).await?;
            Ok(removed.len())
        }
    })
    .await
}

/// The left and right values a new root at the end of the tree
/// gets: after the current maximum right value. Refuses when the
/// tree is full or the stored values are too corrupt to extend.
pub(crate) async fn next_root_values<M: Model>(
    options: &NestedSetOptions<M>,
    conditions: &[Condition],
) -> NestedSetResult<(i64, i64)> {
    options.validate()?;
    let mut query = laravel::model::__query::<M>();
    for condition in conditions {
        query = query.filter(condition.clone());
    }
    let count = query.clone().count().await?;
    if count as usize >= MAX_TREE_NODES {
        return Err(NestedSetError::TreeTooLarge {
            given: count as usize,
            max: MAX_TREE_NODES,
        });
    }
    let maximum: Option<i64> = query.max(options.right_column_name()).await?;
    match maximum {
        None => Ok((1, 2)),
        Some(maximum) => {
            let lft = maximum.checked_add(1).ok_or(NestedSetError::TreeOverflow)?;
            let rgt = lft.checked_add(1).ok_or(NestedSetError::TreeOverflow)?;
            Ok((lft, rgt))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: i64, parent: Option<i64>, lft: i64) -> NodeRow<i64> {
        NodeRow {
            key,
            parent,
            lft,
            rgt: lft + 1,
            depth: 0,
        }
    }

    fn sample() -> Structure<i64> {
        // 1 +- 2 +- 4
        //   |    +- 5
        //   +- 3
        // 6
        let rows = vec![
            row(1, None, 1),
            row(2, Some(1), 2),
            row(4, Some(2), 3),
            row(5, Some(2), 5),
            row(3, Some(1), 8),
            row(6, None, 11),
        ];
        build_structure(&rows).unwrap()
    }

    #[test]
    fn assign_is_dense() {
        let assignments = assign(&sample());
        assert_eq!(assignments[&1].lft, 1);
        assert_eq!(assignments[&1].rgt, 10);
        assert_eq!(assignments[&2].depth, 1);
        assert_eq!(assignments[&4].depth, 2);
        assert_eq!(assignments[&6].lft, 11);
        assert_eq!(assignments[&6].rgt, 12);
    }

    #[test]
    fn move_into_subtree_is_refused() {
        let mut structure = sample();
        assert!(matches!(
            apply_move(&mut structure, &1, &Move::AppendTo(4)),
            Err(NestedSetError::MoveIntoOwnSubtree { .. })
        ));
        assert!(matches!(
            apply_move(&mut structure, &2, &Move::Before(4)),
            Err(NestedSetError::MoveIntoOwnSubtree { .. })
        ));
        assert!(matches!(
            apply_move(&mut structure, &2, &Move::AppendTo(2)),
            Err(NestedSetError::MoveIntoOwnSubtree { .. })
        ));
        assert!(matches!(
            apply_move(&mut structure, &2, &Move::Before(2)),
            Err(NestedSetError::InvalidMove(_))
        ));
        assert!(matches!(
            apply_move(&mut structure, &2, &Move::AppendTo(99)),
            Err(NestedSetError::NotInTree { .. })
        ));
    }

    #[test]
    fn cycles_and_orphans_are_corrupt() {
        let cycle = vec![row(1, Some(2), 1), row(2, Some(1), 2)];
        assert!(build_structure(&cycle).is_err());
        let orphan = vec![row(1, Some(99), 1)];
        assert!(build_structure(&orphan).is_err());
        let selfish = vec![row(1, Some(1), 1)];
        assert!(build_structure(&selfish).is_err());
    }

    #[test]
    fn sibling_moves_report_change() {
        let mut structure = sample();
        assert!(!apply_move(&mut structure, &3, &Move::Down).unwrap());
        assert!(apply_move(&mut structure, &3, &Move::Up).unwrap());
        assert_eq!(structure.children[&1], vec![3, 2]);
        assert!(!apply_move(&mut structure, &6, &Move::MakeRoot).unwrap());
        assert!(apply_move(&mut structure, &3, &Move::MakeRoot).unwrap());
        assert_eq!(structure.roots, vec![1, 6, 3]);
    }
}
