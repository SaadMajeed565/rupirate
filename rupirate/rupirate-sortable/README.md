# rupirate-sortable

[![crates.io](https://img.shields.io/crates/v/rupirate-sortable.svg)](https://crates.io/crates/rupirate-sortable)
[![downloads](https://img.shields.io/crates/d/rupirate-sortable.svg)](https://crates.io/crates/rupirate-sortable)
[![license](https://img.shields.io/crates/l/rupirate-sortable.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sortable/LICENSE)
[![docs.rs](https://docs.rs/rupirate-sortable/badge.svg)](https://docs.rs/rupirate-sortable)

Ordered models for Laravel Rust. A model declares its order column and, when each parent or category keeps its own sequence, its scope. New rows land at the end of their scope, and moves rewrite the scope densely inside a transaction, so the sequence never accumulates gaps or duplicates.

## Features

- New rows placed at the end of their scope on create, or left alone with `do_not_sort_when_creating`.
- Move up, down, to start, to end, to a 1-based position, and swap two rows, each returning whether anything moved.
- Scoped ordering per parent, category, or tenant with `OrderScope`; a move can never cross scopes.
- `reorder_scope` for drag-and-drop endpoints: the id list must be a permutation of the scope, or nothing is written.
- `set_new_order` and `set_new_order_by` (by slug, uuid, or any unique column), with conflict detection.
- `ordered` and `ordered_desc` queries, fresh positions, neighbours, and `renumber_scope` to repair gaps.
- Transactional dense rewrites through temporary values, so a unique index over scope and order columns is safe.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["sortable"] }
```

```bash
# Or with cargo:
cargo add rupirate --features sortable
```

Examples use the facade paths (`rupirate::sortable::`). If you installed the crate directly, use `rupirate_sortable::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-sortable = "0.2.0"
```


Register the provider:

```rust
use laravel::Application;
use rupirate::sortable::SortableServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(SortableServiceProvider);
});
```

Add an `order_column` to the model's table, with a unique index over the scope columns and the order column. The index turns a racing create into an error instead of a duplicated position, and rewrites are built to never collide with it.

## Quick Start

Declare the order column and the scope on the model, and place new rows from its `creating` hook:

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

Create tasks as usual; each one lands at the end of its project, starting at `1`. Then move them:

```rust
async fn reorder(mut task: Task, project_id: i64) -> laravel::Result<Vec<Task>> {
    task.move_order_up().await?;
    task.move_to_position(1).await?;

    // A drag-and-drop endpoint submits the whole scope:
    task.reorder_scope(vec![3, 1, 2]).await?;

    // Read a project in order:
    let tasks = Task::ordered()
        .filter(Task::project_id.eq(project_id))
        .get()
        .await?;
    Ok(tasks)
}
```

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `SORTABLE_STARTING_AT` | `1` | First order value for options built by the injected `Ordering` service. |
| `SORTABLE_SORT_WHEN_CREATING` | `true` | Whether options built by the injected `Ordering` service sort on create. |

A model's own `SortableOptions` carry their own settings and do not read this configuration.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sortable/DOCUMENTATION.md) for the full guide: scopes, every move, the reorder APIs, positions, and what happens under concurrency.

## Limitations

- The order column is an `i64` column. Nullable order columns and fractional (float) ordering are not supported; dense integer rewrites make them unnecessary.
- Writes through a query (`update`, `insert`, `upsert`) run no hooks, so they place no rows. Place those rows with a reorder.
- Two creates racing for the same next value need the unique index to make the loser fail; without it, the duplicate is repaired by the next move or renumber.
- A move reads and rewrites its whole scope. That is the right trade for lists a person drags around, not for ordering a million rows. One reorder call names at most 10,000 ids (`MAX_REORDER_IDS`).

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sortable/LICENSE).
