//! The `Ordering` service and the engine every move runs through.
//!
//! One engine, one algorithm: inside a transaction, read the scope
//! in order (locking its rows where the database supports it),
//! validate the request against that fresh state, then rewrite the
//! scope densely - `starting_at`, `starting_at + 1`, and so on -
//! touching only rows whose value changes, through temporary values
//! so a unique index never sees a collision. Two reorders racing on
//! the same scope therefore serialize on the row locks (or retry on
//! a deadlock), and each validates against the state the other left
//! behind. Gaps and duplicates left by deletes or manual edits are
//! repaired by the next move instead of being carried forever,
//! rather than shifted by one and left dense only by luck.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex};

use laravel::db::{col, Builder, Condition, IntoExpr, Values};
use laravel::model::{Column, Model};

use crate::config::SortableConfig;
use crate::error::{SortableError, SortableResult};
use crate::options::SortableOptions;

/// Ordering defaults as a service, for code that builds
/// [`SortableOptions`] at runtime instead of declaring them on a
/// model: an admin screen ordering several models the same way, an
/// import placing rows as it creates them.
///
/// The provider registers one `Ordering` built from
/// [`SortableConfig`]; inject it where you need it. Models do not use
/// this service: their options carry their own settings, so two
/// models can order differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ordering {
    starting_at: i64,
    sort_when_creating: bool,
}

impl Default for Ordering {
    fn default() -> Self {
        Self {
            starting_at: 1,
            sort_when_creating: true,
        }
    }
}

impl Ordering {
    /// A service with the given defaults.
    #[must_use]
    pub fn new(starting_at: i64, sort_when_creating: bool) -> Self {
        Self {
            starting_at,
            sort_when_creating,
        }
    }

    /// A service built from the package configuration.
    #[must_use]
    pub fn from_config(config: &SortableConfig) -> Self {
        Self::new(config.starting_at, config.sort_when_creating)
    }

    /// The first order value of a scope.
    #[must_use]
    pub fn starting_at(&self) -> i64 {
        self.starting_at
    }

    /// Whether options built by this service sort on create.
    #[must_use]
    pub fn sorts_when_creating(&self) -> bool {
        self.sort_when_creating
    }

    /// Options for ordering model `M` by `order_column`, carrying
    /// this service's defaults. Chain `.within(..)` on the result to
    /// scope the sequence.
    #[must_use]
    pub fn options<M: Model>(&self, order_column: Column<M, i64>) -> SortableOptions<M> {
        let options = SortableOptions::create(order_column).starting_at(self.starting_at);
        if self.sort_when_creating {
            options
        } else {
            options.do_not_sort_when_creating()
        }
    }
}

/// The most ids one reorder call may name. A scope larger than
/// this is reordered in parts, or renumbered; one request must not
/// start an unbounded transaction and rewrite.
pub const MAX_REORDER_IDS: usize = 10_000;

fn check_reorder_size(given: usize) -> SortableResult<()> {
    if given > MAX_REORDER_IDS {
        return Err(SortableError::TooManyIds {
            given,
            max: MAX_REORDER_IDS,
        });
    }
    Ok(())
}

/// Where a move sends a row.
#[derive(Debug, Clone)]
pub(crate) enum Move<K> {
    Up,
    Down,
    Start,
    End,
    Position(i64),
    Swap(K),
}

/// Run `operation` in a transaction on the model's connection,
/// retrying the whole operation when the database cancels it for a
/// deadlock or a lock it cannot get. The typed error survives the
/// round trip through the framework's transaction callback, which
/// only carries `laravel::Error`.
pub(crate) async fn transact<M, T, F, Fut>(operation: F) -> SortableResult<T>
where
    M: Model,
    T: Send,
    F: Fn() -> Fut + Clone + Send,
    Fut: Future<Output = SortableResult<T>> + Send,
{
    let connection = match M::META.connection {
        Some(name) => laravel::db::connection(name)?,
        None => laravel::db::default_connection()?,
    };
    let captured: Arc<Mutex<Option<SortableError>>> = Arc::new(Mutex::new(None));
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
            None => Err(SortableError::Database(error)),
        },
    }
}

/// The scope query: the scope's rows, in order, key as tiebreak so
/// duplicate order values still read in a stable sequence.
fn scope_query<M: Model>(options: &SortableOptions<M>, conditions: &[Condition]) -> Builder<M> {
    let mut query = laravel::model::__query::<M>();
    for condition in conditions {
        query = query.filter(condition.clone());
    }
    query
        .order_by(col(options.order_column_name()).asc())
        .order_by(col(M::META.key.name()).asc())
}

/// Read the scope's rows in order. `lock` takes row locks where the
/// database has them; SQLite has none and serializes writers itself.
/// The most rows one scope read loads. Moves and renumbers
/// rewrite the scope densely, so an unbounded scope is an
/// unbounded transaction; past this, order in smaller scopes.
pub const MAX_SCOPE_ROWS: usize = 100_000;

async fn fetch_scope<M: Model>(
    options: &SortableOptions<M>,
    conditions: &[Condition],
    lock: bool,
) -> SortableResult<Vec<M>> {
    let query = scope_query(options, conditions);
    // Count before loading, so a runaway scope is refused
    // without pulling it into memory.
    let count = query.clone().count().await?;
    if count as usize > MAX_SCOPE_ROWS {
        return Err(SortableError::TooManyIds {
            given: count as usize,
            max: MAX_SCOPE_ROWS,
        });
    }
    let query = if lock { query.lock_for_update() } else { query };
    let rows = query.get().await?;
    if rows.len() > MAX_SCOPE_ROWS {
        return Err(SortableError::TooManyIds {
            given: rows.len(),
            max: MAX_SCOPE_ROWS,
        });
    }
    Ok(rows)
}

fn key_of<M: Model>(model: &M) -> M::Key {
    M::META.key.get(model).clone()
}

fn order_of<M: Model>(options: &SortableOptions<M>, model: &M) -> i64 {
    *options.order_column().get(model)
}

/// The dense values for `count` rows starting at `starting_at`,
/// checked against overflow.
fn dense_values(starting_at: i64, count: usize) -> SortableResult<Vec<i64>> {
    let count_i64 = i64::try_from(count).map_err(|_| SortableError::OrderOverflow)?;
    if count > 0 {
        starting_at
            .checked_add(count_i64 - 1)
            .ok_or(SortableError::OrderOverflow)?;
    }
    Ok((0..count_i64).map(|offset| starting_at + offset).collect())
}

/// A range of temporary values disjoint from every current value and
/// from the final dense range, for the first phase of a rewrite.
/// Prefers below both ranges; falls back above both when the values
/// sit near `i64::MIN`.
fn temporary_values(
    current: &[i64],
    final_values: &[i64],
    count: usize,
) -> SortableResult<Vec<i64>> {
    let count_i64 = i64::try_from(count).map_err(|_| SortableError::OrderOverflow)?;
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
        .ok_or(SortableError::OrderOverflow)?;
    Ok((0..count_i64).map(|offset| start + offset).collect())
}

/// Write `assignments` (key, new order value) for rows in the scope,
/// in two phases through temporary values so a unique index over
/// the scope and order columns never sees a transient collision.
/// Rows already holding their final value are not touched. A row
/// that no longer matches the scope fails the whole rewrite.
async fn rewrite<M: Model>(
    options: &SortableOptions<M>,
    conditions: &[Condition],
    current: &HashMap<M::Key, i64>,
    occupied_bounds: Option<(i64, i64)>,
    assignments: &[(M::Key, i64)],
) -> SortableResult<()> {
    let changed: Vec<&(M::Key, i64)> = assignments
        .iter()
        .filter(|(key, value)| current.get(key) != Some(value))
        .collect();
    if changed.is_empty() {
        return Ok(());
    }
    // The bounds cover rows outside `current` (a partial reorder's
    // untouched rows): temporary values land below the scope minimum
    // or above its maximum, so they cannot collide with any row.
    let mut current_values: Vec<i64> = current.values().copied().collect();
    if let Some((lowest, highest)) = occupied_bounds {
        current_values.push(lowest);
        current_values.push(highest);
    }
    let final_values: Vec<i64> = assignments.iter().map(|(_, value)| *value).collect();
    let temporary = temporary_values(&current_values, &final_values, changed.len())?;

    for values in [
        temporary.clone(),
        changed.iter().map(|(_, value)| *value).collect::<Vec<_>>(),
    ] {
        for ((key, _), value) in changed.iter().zip(values.iter()) {
            let mut query =
                laravel::model::__query::<M>().filter(col(M::META.key.name()).eq(key.clone()));
            for condition in conditions {
                query = query.filter(condition.clone());
            }
            let updated = query
                .update_values(Values::new().set(options.order_column_name(), *value))
                .await?;
            if updated != 1 {
                // The row left the scope (or was deleted) between
                // the read and the write. Roll everything back
                // rather than leave a half-rewritten sequence.
                return Err(SortableError::NotInScope {
                    key: key.to_string(),
                });
            }
        }
    }
    Ok(())
}

fn current_map<M: Model>(options: &SortableOptions<M>, rows: &[M]) -> HashMap<M::Key, i64> {
    rows.iter()
        .map(|row| (key_of(row), order_of(options, row)))
        .collect()
}

/// Move one row within its scope. Returns whether its position
/// changed, and its new order value (and the other row's, for a
/// swap).
pub(crate) async fn move_row<M: Model>(
    options: SortableOptions<M>,
    conditions: Vec<Condition>,
    key: M::Key,
    movement: Move<M::Key>,
) -> SortableResult<(bool, i64, Option<i64>)> {
    options.validate()?;
    transact::<M, _, _, _>(move || {
        let options = options.clone();
        let conditions = conditions.clone();
        let key = key.clone();
        let movement = movement.clone();
        async move {
            let rows = fetch_scope(&options, &conditions, true).await?;
            let keys: Vec<M::Key> = rows.iter().map(key_of).collect();
            let index = keys
                .iter()
                .position(|candidate| *candidate == key)
                .ok_or_else(|| SortableError::NotInScope {
                    key: key.to_string(),
                })?;
            let count = keys.len();
            let target = match &movement {
                Move::Up => index.saturating_sub(1),
                Move::Down => (index + 1).min(count - 1),
                Move::Start => 0,
                Move::End => count - 1,
                Move::Position(position) => {
                    let count_i64 =
                        i64::try_from(count).map_err(|_| SortableError::OrderOverflow)?;
                    if *position < 1 || *position > count_i64 {
                        return Err(SortableError::InvalidPosition {
                            position: *position,
                            count,
                        });
                    }
                    usize::try_from(position - 1).map_err(|_| SortableError::OrderOverflow)?
                }
                Move::Swap(other) => keys
                    .iter()
                    .position(|candidate| candidate == other)
                    .ok_or_else(|| SortableError::NotInScope {
                        key: other.to_string(),
                    })?,
            };

            let mut ordered = keys.clone();
            if let Move::Swap(_) = movement {
                ordered.swap(index, target);
            } else if target != index {
                let moved = ordered.remove(index);
                ordered.insert(target, moved);
            }
            let values = dense_values(options.starting_value(), count)?;
            let assignments: Vec<(M::Key, i64)> = ordered
                .iter()
                .cloned()
                .zip(values.iter().copied())
                .collect();
            rewrite(
                &options,
                &conditions,
                &current_map(&options, &rows),
                None,
                &assignments,
            )
            .await?;

            let value_at = |wanted: &M::Key| {
                assignments
                    .iter()
                    .find(|(candidate, _)| candidate == wanted)
                    .map(|(_, value)| *value)
                    .unwrap_or(options.starting_value())
            };
            let other_value = match &movement {
                Move::Swap(other) => Some(value_at(other)),
                _ => None,
            };
            Ok((target != index, value_at(&key), other_value))
        }
    })
    .await
}

/// Reorder a whole scope from an explicit id list, which must be a
/// permutation of the scope. Returns how many rows the scope holds.
pub(crate) async fn reorder_scope<M: Model>(
    options: SortableOptions<M>,
    conditions: Vec<Condition>,
    ids: Vec<M::Key>,
) -> SortableResult<usize> {
    options.validate()?;
    if ids.is_empty() {
        return Err(SortableError::EmptyOrder);
    }
    check_reorder_size(ids.len())?;
    check_duplicates(&ids)?;
    transact::<M, _, _, _>(move || {
        let options = options.clone();
        let conditions = conditions.clone();
        let ids = ids.clone();
        async move {
            let rows = fetch_scope(&options, &conditions, true).await?;
            let in_scope: HashSet<M::Key> = rows.iter().map(key_of).collect();
            let unknown: Vec<String> = ids
                .iter()
                .filter(|id| !in_scope.contains(*id))
                .map(ToString::to_string)
                .collect();
            if !unknown.is_empty() {
                return Err(SortableError::UnknownIds { keys: unknown });
            }
            if ids.len() != rows.len() {
                return Err(SortableError::IncompleteOrder {
                    expected: rows.len(),
                    given: ids.len(),
                });
            }
            let values = dense_values(options.starting_value(), ids.len())?;
            let assignments: Vec<(M::Key, i64)> =
                ids.iter().cloned().zip(values.iter().copied()).collect();
            rewrite(
                &options,
                &conditions,
                &current_map(&options, &rows),
                None,
                &assignments,
            )
            .await?;
            Ok(ids.len())
        }
    })
    .await
}

fn check_duplicates<K: std::hash::Hash + Eq + std::fmt::Display>(ids: &[K]) -> SortableResult<()> {
    let mut seen: HashSet<&K> = HashSet::with_capacity(ids.len());
    for id in ids {
        if !seen.insert(id) {
            return Err(SortableError::DuplicateIds {
                key: id.to_string(),
            });
        }
    }
    Ok(())
}

/// Assign order values to the named rows only, starting at
/// `starting_at`. Other rows are untouched, so this refuses when an
/// untouched row already holds one of the values being assigned.
/// Only fixed scope rules apply; a row-read scope needs
/// [`reorder_scope`] with a row to read from.
pub(crate) async fn set_new_order<M: Model>(
    options: SortableOptions<M>,
    ids: Vec<M::Key>,
    starting_at: i64,
) -> SortableResult<usize> {
    options.validate()?;
    if ids.is_empty() {
        return Err(SortableError::EmptyOrder);
    }
    check_reorder_size(ids.len())?;
    check_duplicates(&ids)?;
    if options.scope().reads_from_row() {
        return Err(SortableError::InvalidOptions(
            "set_new_order cannot read scope values from a row; \
             use reorder_scope on a model in the scope instead"
                .to_string(),
        ));
    }
    let conditions = options.scope().fixed_conditions();
    transact::<M, _, _, _>(move || {
        let options = options.clone();
        let conditions = conditions.clone();
        let ids = ids.clone();
        async move {
            // The named rows, locked, inside the fixed scope.
            let mut query =
                laravel::model::__query::<M>().filter(col(M::META.key.name()).is_in(ids.clone()));
            for condition in &conditions {
                query = query.filter(condition.clone());
            }
            let rows: Vec<M> = query.lock_for_update().get().await?;
            let found: HashSet<M::Key> = rows.iter().map(key_of).collect();
            let unknown: Vec<String> = ids
                .iter()
                .filter(|id| !found.contains(*id))
                .map(ToString::to_string)
                .collect();
            if !unknown.is_empty() {
                return Err(SortableError::UnknownIds { keys: unknown });
            }

            let values = dense_values(starting_at, ids.len())?;
            // An untouched row already holding an assigned value
            // would end up duplicated. Refuse instead.
            let mut clash_query = laravel::model::__query::<M>().filter(
                col(options.order_column_name()).is_in(values.clone())
                    & col(M::META.key.name()).is_not_in(ids.clone()),
            );
            for condition in &conditions {
                clash_query = clash_query.filter(condition.clone());
            }
            if let Some(clash) = clash_query.first().await? {
                return Err(SortableError::OrderConflict {
                    value: order_of(&options, &clash),
                });
            }

            // The scope's current extremes, so the rewrite's
            // temporary values cannot collide with untouched rows.
            let mut bounds_query = laravel::model::__query::<M>();
            for condition in &conditions {
                bounds_query = bounds_query.filter(condition.clone());
            }
            let lowest: Option<i64> = bounds_query
                .clone()
                .min(options.order_column_name())
                .await?;
            let highest: Option<i64> = bounds_query.max(options.order_column_name()).await?;
            let bounds = match (lowest, highest) {
                (Some(lowest), Some(highest)) => Some((lowest, highest)),
                _ => None,
            };

            let assignments: Vec<(M::Key, i64)> =
                ids.iter().cloned().zip(values.iter().copied()).collect();
            rewrite(
                &options,
                &conditions,
                &current_map(&options, &rows),
                bounds,
                &assignments,
            )
            .await?;
            Ok(ids.len())
        }
    })
    .await
}

/// [`set_new_order`] keyed by a custom column instead of the model
/// key.
pub(crate) async fn set_new_order_by<M, T>(
    options: SortableOptions<M>,
    column: Column<M, T>,
    values: Vec<T>,
    starting_at: i64,
) -> SortableResult<usize>
where
    M: Model,
    T: Clone + Eq + std::hash::Hash + std::fmt::Display + IntoExpr + Send + Sync + 'static,
{
    options.validate()?;
    if values.is_empty() {
        return Err(SortableError::EmptyOrder);
    }
    check_reorder_size(values.len())?;
    check_duplicates(&values)?;
    if column.name() == options.order_column_name() {
        return Err(SortableError::InvalidOptions(
            "set_new_order_by cannot key the reorder by the order column itself".to_string(),
        ));
    }
    if options.scope().reads_from_row() {
        return Err(SortableError::InvalidOptions(
            "set_new_order cannot read scope values from a row; \
             use reorder_scope on a model in the scope instead"
                .to_string(),
        ));
    }
    // Resolve values to keys first, inside the fixed scope so a
    // value duplicated outside the scope does not block the reorder;
    // the assignment itself then runs through set_new_order with its
    // own validation and transaction, which re-checks every id.
    let mut query = laravel::model::__query::<M>().filter(col(column.name()).is_in(values.clone()));
    for condition in options.scope().fixed_conditions() {
        query = query.filter(condition);
    }
    let rows: Vec<M> = query.get().await?;
    let mut by_value: HashMap<T, M::Key> = HashMap::with_capacity(rows.len());
    for row in &rows {
        let value = column.get(row).clone();
        if by_value.insert(value.clone(), key_of(row)).is_some() {
            return Err(SortableError::DuplicateIds {
                key: value.to_string(),
            });
        }
    }
    let mut ids = Vec::with_capacity(values.len());
    let mut unknown = Vec::new();
    for value in &values {
        match by_value.get(value) {
            Some(key) => ids.push(key.clone()),
            None => unknown.push(value.to_string()),
        }
    }
    if !unknown.is_empty() {
        return Err(SortableError::UnknownIds { keys: unknown });
    }
    set_new_order(options, ids, starting_at).await
}

/// Rewrite the scope densely in its current sequence, repairing
/// gaps and duplicates. Returns how many rows the scope holds.
pub(crate) async fn renumber<M: Model>(
    options: SortableOptions<M>,
    conditions: Vec<Condition>,
) -> SortableResult<usize> {
    options.validate()?;
    transact::<M, _, _, _>(move || {
        let options = options.clone();
        let conditions = conditions.clone();
        async move {
            let rows = fetch_scope(&options, &conditions, true).await?;
            let values = dense_values(options.starting_value(), rows.len())?;
            let assignments: Vec<(M::Key, i64)> = rows
                .iter()
                .map(key_of)
                .zip(values.iter().copied())
                .collect();
            rewrite(
                &options,
                &conditions,
                &current_map(&options, &rows),
                None,
                &assignments,
            )
            .await?;
            Ok(rows.len())
        }
    })
    .await
}

/// The order value a new row at the end of the scope gets: the
/// current maximum plus one, or the starting value for an empty
/// scope. Upstream's `determineOrderColumnValue`.
pub(crate) async fn next_order_value<M: Model>(
    options: &SortableOptions<M>,
    conditions: &[Condition],
) -> SortableResult<i64> {
    options.validate()?;
    let mut query = laravel::model::__query::<M>();
    for condition in conditions {
        query = query.filter(condition.clone());
    }
    let maximum: Option<i64> = query.max(options.order_column_name()).await?;
    match maximum {
        None => Ok(options.starting_value()),
        Some(maximum) => maximum.checked_add(1).ok_or(SortableError::OrderOverflow),
    }
}

/// The 1-based position of `key` in its scope, or `None` when the
/// row is not in the scope.
pub(crate) async fn position<M: Model>(
    options: &SortableOptions<M>,
    conditions: &[Condition],
    key: &M::Key,
) -> SortableResult<Option<usize>> {
    options.validate()?;
    let rows = fetch_scope(options, conditions, false).await?;
    Ok(rows
        .iter()
        .position(|row| key_of(row) == *key)
        .map(|index| index + 1))
}

/// The row before or after `key` in its scope.
pub(crate) async fn neighbour<M: Model>(
    options: &SortableOptions<M>,
    conditions: &[Condition],
    key: &M::Key,
    offset: isize,
) -> SortableResult<Option<M>> {
    options.validate()?;
    let rows = fetch_scope(options, conditions, false).await?;
    let Some(index) = rows.iter().position(|row| key_of(row) == *key) else {
        return Ok(None);
    };
    let target = index.checked_add_signed(offset);
    Ok(target.and_then(|target| rows.into_iter().nth(target)))
}

#[cfg(test)]
mod tests {
    use super::{dense_values, temporary_values};
    use crate::SortableError;

    #[test]
    fn dense_values_check_overflow() {
        assert_eq!(dense_values(1, 3).unwrap(), vec![1, 2, 3]);
        assert_eq!(dense_values(0, 2).unwrap(), vec![0, 1]);
        assert!(matches!(
            dense_values(i64::MAX, 2),
            Err(SortableError::OrderOverflow)
        ));
        assert_eq!(dense_values(i64::MAX, 1).unwrap(), vec![i64::MAX]);
        assert!(dense_values(5, 0).unwrap().is_empty());
    }

    #[test]
    fn temporary_values_avoid_current_and_final() {
        let current = vec![1, 2, 3];
        let final_values = vec![1, 2, 3];
        let temporary = temporary_values(&current, &final_values, 2).unwrap();
        assert!(temporary.iter().all(|value| !current.contains(value)));
        // Near i64::MIN the temporary range goes above instead.
        let current = vec![i64::MIN, i64::MIN + 1];
        let temporary = temporary_values(&current, &current, 2).unwrap();
        assert!(temporary.iter().all(|value| !current.contains(value)));
        assert!(temporary[0] > i64::MIN + 1);
    }
}
