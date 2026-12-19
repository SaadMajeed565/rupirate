# rupirate-sortable

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Scopes](#scopes)
  - [Fixed scope values](#fixed-scope-values)
- [Creating Rows](#creating-rows)
  - [Keeping an explicit value](#keeping-an-explicit-value)
  - [Not sorting on create](#not-sorting-on-create)
  - [Starting value](#starting-value)
- [Moving Rows](#moving-rows)
  - [Up and down](#up-and-down)
  - [To start and to end](#to-start-and-to-end)
  - [To a position](#to-a-position)
  - [Swap](#swap)
- [Reordering a Scope](#reordering-a-scope)
- [Setting a New Order](#setting-a-new-order)
  - [By a custom column](#by-a-custom-column)
- [Reading in Order](#reading-in-order)
- [Positions and Neighbours](#positions-and-neighbours)
- [Renumbering](#renumbering)
- [Errors](#errors)
- [Concurrency](#concurrency)
- [The Ordering Service](#the-ordering-service)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Sortable](#sortable)
  - [Options and Scope](#options-and-scope)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Sortable keeps an explicit order for a model's rows: tasks in a project, menu items, gallery images. You declare an order column and, when each parent keeps its own sequence, a scope. New rows land at the end of their scope, and every move rewrites the scope densely inside a transaction.

The core pieces are the `Sortable` trait your model implements, `SortableOptions` (the order column, scope, and starting value), `OrderScope` (the part of the table one sequence lives in), and the `Ordering` service for options built at runtime.

The running example is a `Task` ordered within its project. Every section uses it.

Examples use the facade paths (`rupirate::sortable::`). If you installed the crate directly, swap the prefix for `rupirate_sortable::` and every example works unchanged.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["sortable"] }
```

```bash
# Or with cargo:
cargo add rupirate --features sortable
```

Examples use the facade paths (`rupirate::sortable::`). If you installed the crate directly, use `rupirate_sortable::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-sortable = "0.1.1"
```


Register the provider in your application:

```rust
use laravel::Application;
use rupirate::sortable::SortableServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(SortableServiceProvider);
});
```

Add the order column in a migration, with a unique index over the scope columns and the order column:

```rust
table.big_integer("order_column").default(0);
table.unique(["project_id", "order_column"]);
```

The unique index is safe with this package: rewrites move rows through temporary values first, so no intermediate state collides. With the index, two creates racing for the same next value make the loser fail instead of duplicating a position.

## Getting Started

`src/sortable.rs` holds the `Sortable` trait, and `src/options.rs` holds `SortableOptions`, the per-model rules. Implement the trait, then call `sort_creating` from the model's `Hooks`:

```rust
use laravel::model::{model, Draft, Hooks};
use rupirate::sortable::{OrderScope, Sortable, SortableOptions};

#[model(hooks)]
pub struct Task {
    pub id: i64,
    pub project_id: i64,
    pub title: String,
    pub order_column: i64,
}

impl Sortable for Task {
    fn sortable_options() -> SortableOptions<Self> {
        SortableOptions::create(Task::order_column)
            .within(OrderScope::by(Task::project_id))
    }
}

impl Hooks for Task {
    async fn creating(task: &mut Draft<Self>) -> laravel::Result<()> {
        Task::sort_creating(task).await
    }
}
```

Create tasks as usual. Each task lands at the end of its project, starting at `1`:

```rust
use laravel::model::create;

let alpha = create!(Task { project_id: 1, title: "Alpha".into() }).await?;
let beta = create!(Task { project_id: 1, title: "Beta".into() }).await?;
assert_eq!((alpha.order_column, beta.order_column), (1, 2));
```

Move a task, and read the project back in order:

```rust
beta.move_to_start().await?;

let tasks = Task::ordered()
    .filter(Task::project_id.eq(1))
    .get()
    .await?;
```

## Scopes

`src/scope.rs` holds `OrderScope`, the part of the table one sequence lives in. Without a scope, the whole table is one sequence. With `OrderScope::by`, each value of the column keeps its own sequence:

```rust
SortableOptions::create(Task::order_column)
    .within(OrderScope::by(Task::project_id))
```

A move reads its scope from the row being moved, so a task can never move into another project, and reordering one project never renumbers another.

### Fixed scope values

`OrderScope::where_eq` pins a column to a fixed value instead of reading it from the row. Only rows matching the fixed value take part in the sequence:

```rust
SortableOptions::create(Post::order_column)
    .within(OrderScope::where_eq(Post::published, true))
```

Combine rules with `and_by` and `and_where_eq`:

```rust
OrderScope::by(Task::project_id).and_by(Task::column_id)
```

Scope values are bound as query parameters, never spliced into SQL, so a tenant name or category from user input cannot inject anything. Column names come from typed model columns and are checked against the model's columns before any query runs.

**Note:** On create, a `by` scope column must be set on the create. A missing scope column fails the create rather than silently ordering the row against the whole table.

## Creating Rows

New rows are placed at the end of their scope: the current maximum order value plus one, or the starting value when the scope is empty.

### Keeping an explicit value

A create that sets the order column itself keeps its value. The next automatic row goes after the maximum, explicit values included:

```rust
let placed = create!(Task {
    project_id: 1,
    title: "Placed".into(),
    order_column: 50,
}).await?;
```

### Not sorting on create

`do_not_sort_when_creating` leaves new rows with whatever the create set, or the column default, until a move or reorder places them:

```rust
SortableOptions::create(Task::order_column).do_not_sort_when_creating()
```

### Starting value

The first row of a scope gets `1` by default. `starting_at` changes it, for zero-based positions:

```rust
SortableOptions::create(Step::order_column).starting_at(0)
```

Every dense rewrite starts from the same value, so positions stay in the range you chose.

## Moving Rows

Every move runs in a transaction, validates against the scope as it is when read, rewrites the scope densely, and updates the model's own order field. Each returns whether the row's position changed.

### Up and down

```rust
task.move_order_up().await?;   // false when already first
task.move_order_down().await?; // false when already last
```

### To start and to end

```rust
task.move_to_start().await?;
task.move_to_end().await?;
```

### To a position

`move_to_position` takes a 1-based position and shifts the rows between:

```rust
task.move_to_position(2).await?;
```

A position outside `1..=count` is an `InvalidPosition` error, never clamped. A client working from a stale list learns that instead of silently dropping the row at an end.

### Swap

`swap_order` exchanges two rows in the same scope and updates both models:

```rust
alpha.swap_order(&mut gamma).await?;
```

Swapping with a row from another scope is a `NotInScope` error, and nothing is written.

## Reordering a Scope

`reorder_scope` is the drag-and-drop endpoint: the client submits the scope's ids in their new sequence.

```rust
task.reorder_scope(vec![3, 1, 2]).await?;
```

The list must be a permutation of the scope: every row exactly once. Duplicate ids, unknown ids, ids from another scope, and partial lists are each refused whole, with nothing written, because a partial list would strand the missing rows with values that collide with the rewritten ones.

Call it on any model in the scope; the scope is read from that model. It returns how many rows the scope holds. One reorder call names at most 10,000 ids, so one request cannot start an unbounded transaction.

## Setting a New Order

`set_new_order` assigns order values to the named rows in the given sequence, starting at the model's starting value:

```rust
Item::set_new_order(vec![3, 1, 2]).await?;
```

Rows not named are untouched. When an untouched row already holds a value being assigned, the reorder is refused with `OrderConflict` instead of duplicating the value. Name every row, start past the current maximum with `set_new_order_starting_at`, or use `reorder_scope`.

```rust
Item::set_new_order_starting_at(vec![one.id], 100).await?;
```

A model whose scope reads values from a row cannot use `set_new_order`, because there is no row to read from. It returns an `InvalidOptions` error pointing at `reorder_scope`.

### By a custom column

`set_new_order_by` keys the reorder by a unique column instead of the model key:

```rust
Item::set_new_order_by(Item::slug, vec!["two".into(), "one".into()]).await?;
```

Duplicate values in the column, unknown values, and keying by the order column itself are all refused.

## Reading in Order

`ordered` returns the model's query ordered by the order column, with the key as tiebreak so duplicate values still read stably. Keep building on it like any query:

```rust
let tasks = Task::ordered()
    .filter(Task::project_id.eq(project_id))
    .get()
    .await?;
```

`ordered_desc` reverses it.

## Positions and Neighbours

Positions are read fresh from the database, because another request may have moved the row since it was loaded:

```rust
task.order_position().await?;       // Some(2), 1-based
task.is_first_in_order().await?;
task.is_last_in_order().await?;
task.next_in_order().await?;        // Option<Task>
task.previous_in_order().await?;
task.order_value();                 // the loaded value, no query
```

`order_position` returns `None` when the row is no longer in its scope.

## Renumbering

Deletes and manual edits leave gaps. The next move repairs them, because every rewrite is dense. `renumber_scope` repairs them on demand, keeping the current sequence:

```rust
task.renumber_scope().await?;
```

It returns how many rows the scope holds.

## Errors

`src/error.rs` holds `SortableError`, the typed error every operation returns. Refusals carry a `422` status when the error reaches a handler with `?`, because the caller can fix the request. Nothing is written when a refusal is returned.

| Variant | When |
| --- | --- |
| `InvalidPosition` | The position is outside `1..=count`. |
| `NotInScope` | The row, or the other row of a swap, is not in the scope. |
| `DuplicateIds` | A reorder names an id or value twice. |
| `UnknownIds` | A reorder names ids that do not exist or are outside the scope. |
| `IncompleteOrder` | A scoped reorder leaves rows out. |
| `OrderConflict` | A partial reorder would duplicate a value an untouched row holds. |
| `EmptyOrder` | A reorder names no ids. |
| `TooManyIds` | A reorder names more than 10,000 ids (`MAX_REORDER_IDS`). |
| `OrderOverflow` | The order values would overflow `i64`. |
| `InvalidOptions` | The model's options are inconsistent, such as ordering by the key. |
| `Database` | The database query failed. |

## Concurrency

A move or reorder reads its scope inside a transaction, locking the scope's rows where the database supports row locks, validates against that fresh state, and rewrites densely. Two reorders racing on the same scope serialize on the locks, or retry on a deadlock, and each validates against the state the other left behind. The final sequence is always a dense permutation: one client's order, never a blend of both.

SQLite has no row locks and serializes writers itself. The same validation and dense rewrite apply.

Creates are the one check-then-write: two creates can read the same maximum. The unique index over the scope and order columns makes the loser fail instead of duplicating a position. Without the index, the duplicate is repaired by the next move or renumber.

## The Ordering Service

`src/ordering.rs` holds `Ordering`, the defaults as an injectable service for code that builds options at runtime instead of declaring them on a model:

```rust
let ordering = app.resolve::<Ordering>().await;
let options = ordering.options(Item::order_column);
```

The provider registers it from the package configuration. Models do not use it: their options carry their own settings, so two models can order differently.

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `SORTABLE_STARTING_AT` | `1` | First order value for options built by the injected `Ordering` service. |
| `SORTABLE_SORT_WHEN_CREATING` | `true` | Whether options built by the injected `Ordering` service sort on create. |

A model's own `SortableOptions` carry their own settings and do not read this configuration. Applications override the section in `src/config/` like any other section.

## API Reference

### Sortable

The trait your model implements (`src/sortable.rs`). One method is required; the rest have defaults.

| Method | What it does |
|---|---|
| `sortable_options()` | Required. The model's order column, scope, and starting value. |
| `sort_creating(draft)` | Places a new row at the end of its scope. Call it from the `creating` hook. |
| `ordered()` / `ordered_desc()` | The model query ordered by the order column, key as tiebreak. |
| `order_value()` | The loaded order value, no query. |
| `move_order_up()` / `move_order_down()` | Swap with the neighbour. Returns whether the row moved. |
| `move_to_start()` / `move_to_end()` | Move to either end of the scope. |
| `move_to_position(n)` | Move to a 1-based position. Out of range is an error. |
| `swap_order(other)` | Exchange positions with another row in the same scope. |
| `reorder_scope(ids)` | Rewrite the scope to the given id sequence. The list must be a permutation. |
| `renumber_scope()` | Repair gaps, keeping the current sequence. |
| `order_position()` | Fresh 1-based position, or `None` when the row left its scope. |
| `is_first_in_order()` / `is_last_in_order()` | Fresh end checks. |
| `next_in_order()` / `previous_in_order()` | The neighbouring model, when one exists. |
| `set_new_order(ids)` / `set_new_order_starting_at(ids, start)` | Assign order values to the named rows in sequence. |
| `set_new_order_by(column, values)` | The same, keyed by a unique column instead of the model key. |

### Options and Scope

| Type | What it does |
|---|---|
| `SortableOptions::create(column)` | Options for an order column. Chain `within(scope)`, `starting_at(n)`, and `do_not_sort_when_creating()`. |
| `OrderScope::whole_table()` | The whole table is one sequence. |
| `OrderScope::by(column)` | One sequence per value of the column, read from the row. |
| `OrderScope::where_eq(column, value)` | Only rows matching a fixed value take part. |
| `and_by(column)` / `and_where_eq(column, value)` | Combine scope rules. |
| `Ordering` | The injectable defaults service. `options(column)` builds options from configuration. |
| `MAX_REORDER_IDS` | The most ids one reorder call names: 10,000. |
| `SortableError` / `SortableResult<T>` | The typed error and result every operation returns. |

## Limitations

- The order column is an `i64` column. Nullable order columns and fractional (float) ordering are not supported; dense integer rewrites make them unnecessary.
- Writes through a query (`update`, `insert`, `upsert`) run no hooks in Laravel Rust, so they place no rows. Place those rows with a reorder, or set the order column yourself.
- Two creates racing for the same next value need the unique index to make the loser fail; without it, the duplicate is repaired by the next move or renumber.
- A move reads and rewrites its whole scope. That is the right trade for lists a person drags around, not for ordering a million rows.
- Database proofs are SQLite only. Row locking and deadlock retry follow the framework's transaction behaviour on PostgreSQL and MySQL, but are not exercised live here.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sortable/LICENSE).
