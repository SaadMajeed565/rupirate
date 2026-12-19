# rupirate-nestedset

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Scopes](#scopes)
  - [Fixed scope values](#fixed-scope-values)
- [Creating Nodes](#creating-nodes)
  - [Placing a child](#placing-a-child)
  - [Not placing on create](#not-placing-on-create)
- [Moving Nodes](#moving-nodes)
  - [Append and prepend](#append-and-prepend)
  - [Insert before and after](#insert-before-and-after)
  - [Making a root](#making-a-root)
  - [Up and down](#up-and-down)
- [Reading the Tree](#reading-the-tree)
  - [Ancestors and descendants](#ancestors-and-descendants)
  - [Children, siblings, and parent](#children-siblings-and-parent)
  - [Roots and tree order](#roots-and-tree-order)
  - [Values on the loaded model](#values-on-the-loaded-model)
- [Deleting Nodes](#deleting-nodes)
- [Integrity](#integrity)
  - [Verifying a tree](#verifying-a-tree)
  - [Repairing a tree](#repairing-a-tree)
- [Depth Limit](#depth-limit)
- [Errors](#errors)
- [Concurrency](#concurrency)
- [The Tree Service](#the-tree-service)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [NestedSet](#nestedset)
  - [Options and Scopes](#options-and-scopes)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-nestedset` stores a tree in four columns: a nullable parent key, a left and a right value that bound each subtree, and a depth. A node's descendants are the rows whose left and right values sit inside its own, so ancestors and descendants are single indexed range queries instead of recursive walks.

You declare the columns once in `NestedSetOptions` (`src/options.rs`), optionally scope the tree so each tenant or menu keeps its own, and wire three hooks. New rows land as roots, moves place whole subtrees, and every structural write renumbers the tree densely inside one transaction, so the numbering never accumulates gaps or duplicates. The running example is a shop's categories, one tree per tenant: Electronics with Phones and Laptops under it, plus Books as a second root. Every section reuses those categories.

Examples use the facade paths (`rupirate::nestedset::`). If you installed the crate directly, swap the prefix for `rupirate_nestedset::` and every example works unchanged.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["nestedset"] }
```

```bash
# Or with cargo:
cargo add rupirate --features nestedset
```

Examples use the facade paths (`rupirate::nestedset::`). If you installed the crate directly, use `rupirate_nestedset::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-nestedset = "0.1.1"
```

Register the provider:

```rust
use laravel::Application;
use rupirate::nestedset::NestedSetServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(NestedSetServiceProvider);
});
```


The provider registers the `Tree` service from the configuration, for code that builds options at runtime. No package migration is needed, and there is no config file to publish. Add the four columns in a migration. The parent column is nullable and holds the model's key type; the other three are big integers. Index the scope columns with `lft` and with `rgt`, and index `parent_id` for children queries:

```rust
table.big_integer("parent_id").nullable();
table.big_integer("lft").default(0);
table.big_integer("rgt").default(0);
table.big_integer("depth").default(0);
table.index(["tenant_id", "lft"]);
table.index(["tenant_id", "rgt"]);
table.index(["parent_id"]);
```

Make the `lft` and `rgt` indexes unique if you can. Structural rewrites move rows through temporary values first, so they never collide with a unique index, and the index turns two creates racing for the same root position into an error for the loser instead of a duplicated value.

## Getting Started

Declare the options on the model and wire the three hooks. `tree_creating` places new rows as roots, `tree_updating` refuses direct changes to the tree columns, and `tree_deleting` refuses a plain delete that would orphan children:

```rust
use laravel::model::{model, Changes, Draft, Hooks};
use rupirate::nestedset::{NestedSet, NestedSetOptions, TreeScope};

#[model(hooks)]
pub struct Category {
    pub id: i64,
    pub tenant_id: i64,
    pub name: String,
    pub parent_id: Option<i64>,
    pub lft: i64,
    pub rgt: i64,
    pub depth: i64,
}

impl NestedSet for Category {
    fn nested_set_options() -> NestedSetOptions<Self> {
        NestedSetOptions::create(
            Category::parent_id,
            Category::lft,
            Category::rgt,
            Category::depth,
        )
        .within(TreeScope::by(Category::tenant_id))
    }
}

impl Hooks for Category {
    async fn creating(category: &mut Draft<Self>) -> laravel::Result<()> {
        Category::tree_creating(category).await
    }
    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        Category::tree_updating(changes)
    }
    async fn deleting(&self) -> laravel::Result<()> {
        self.tree_deleting().await
    }
}
```

Create a root and a child:

```rust
let electronics = create!(Category { tenant_id: 1, name: "Electronics" }).await?;
let mut phones = create!(Category { tenant_id: 1, name: "Phones" }).await?;
phones.append_to(&electronics).await?;
```

`phones` is now the last child of `electronics`, at depth `1`, and its own `parent_id`, `lft`, `rgt`, and `depth` fields hold the new values. Reload `electronics` if you need its updated right value.

## Scopes

By default the whole table is one tree. Scope it when each tenant, menu, or shop keeps its own tree, with its own numbering from `1`. `TreeScope::by` (`src/scope.rs`) reads the value from the row being created or moved, so a move can never cross into another tenant's tree; the target simply is not in the tree and the move is refused:

```rust
NestedSetOptions::create(
    Category::parent_id,
    Category::lft,
    Category::rgt,
    Category::depth,
)
.within(TreeScope::by(Category::tenant_id))
```

A create must set the scope column; a draft without it fails instead of silently joining the whole table's tree. Scope values are always bound as query parameters, never spliced into SQL. Add more row-value columns with `and_by`.

### Fixed scope values

`TreeScope::where_eq` pins a column to a fixed value, so only matching rows form the tree and rows outside it are never renumbered. Combine it with `and_by` and `and_where_eq`:

```rust
use rupirate::nestedset::{NestedSetOptions, TreeScope};

let options = NestedSetOptions::create(
    Category::parent_id,
    Category::lft,
    Category::rgt,
    Category::depth,
)
.within(
    TreeScope::by(Category::tenant_id)
        .and_where_eq(Category::tenant_id, 1),
);
```

That form pins the tree to tenant 1 alone. In the running example the `by` form is the right one, because every tenant keeps its own tree.

## Creating Nodes

A create places the node as the last root of its tree:

```rust
let books = create!(Category { tenant_id: 1, name: "Books" }).await?;
// books.parent_id is None, books.depth is 0
```

### Placing a child

Create the node, then place it. A create that sets `parent_id`, `lft`, `rgt`, or `depth` itself is refused:

```rust
let mut phones = create!(Category { tenant_id: 1, name: "Phones" }).await?;
phones.append_to(&electronics).await?;
```

**Note:** Setting `parent_id` on create does not place the node. Laravel Rust runs the creating hook before the insert, outside a transaction, so shifting a subtree to make room there could not be made atomic with the insert. `append_to` after the create is one call and fully transactional.

### Not placing on create

For an import that loads a whole tree and repairs it once, opt out of placement. Rows keep whatever the create set, or the column defaults, until a move or `fix_tree` numbers them:

```rust
use rupirate::nestedset::NestedSetOptions;

let options = NestedSetOptions::create(
    Category::parent_id,
    Category::lft,
    Category::rgt,
    Category::depth,
)
.do_not_place_when_creating();
```

## Moving Nodes

Every move carries the node's whole subtree, runs in one transaction against the tree as it is when read, renumbers densely, updates the moved model's own tree fields, and returns whether its place changed. Moving a node where it already is returns `false` and still repairs any numbering gaps. A refused move writes nothing.

### Append and prepend

```rust
phones.append_to(&electronics).await?;  // last child
phones.prepend_to(&electronics).await?; // first child
```

Moving a node under itself or under one of its own descendants is refused with `MoveIntoOwnSubtree`. So is a target in another scoped tree, with `NotInTree`.

### Insert before and after

`insert_before` and `insert_after` move the node next to a sibling, under that sibling's parent:

```rust
phones.insert_before(&laptops).await?;
phones.insert_after(&laptops).await?;
```

Inserting a node next to itself is refused, and so is inserting it next to one of its own descendants, which would put it inside its own subtree.

### Making a root

```rust
phones.make_root().await?;       // last root
phones.make_root_first().await?; // first root
```

### Up and down

`move_up` and `move_down` swap the node with the sibling before or after it, returning `false` at the ends:

```rust
phones.move_up().await?;
phones.move_down().await?;
```

## Reading the Tree

### Ancestors and descendants

Both are range queries over the left and right values, read fresh from the database, so a stale loaded model still answers for the tree as it is:

```rust
let ancestors = phones.ancestors().await?;     // root first
let descendants = electronics.descendants().await?; // tree order
```

### Children, siblings, and parent

```rust
let children = electronics.children().await?;
let siblings = phones.siblings().await?; // not including phones
let parent = phones.parent_node().await?; // None for a root
```

### Roots and tree order

`tree_roots` and `tree_ordered` return queries you can keep building on. Fixed scope conditions are applied; for a `by` scope, filter to one tree yourself:

```rust
let roots = Category::tree_roots()
    .filter(Category::tenant_id.eq(1))
    .get()
    .await?;
let all = Category::tree_ordered()
    .filter(Category::tenant_id.eq(1))
    .get()
    .await?; // depth-first order
```

### Values on the loaded model

These read the loaded fields without a query. They describe the row as loaded, which another request may have moved since:

```rust
phones.parent_key();       // Option<i64>
phones.tree_depth();       // roots are 0
phones.is_root();
phones.is_leaf();
electronics.descendant_count();
electronics.is_ancestor_of(&phones);
phones.is_descendant_of(&electronics);
```

`is_ancestor_of` and `is_descendant_of` compare stored values, so both models must come from the same scoped tree.

## Deleting Nodes

Two explicit deletes, both renumbering the tree densely in the same transaction:

```rust
let deleted = electronics.delete_subtree().await?; // node and descendants
electronics.delete_promoting_children().await?;    // children take its place
```

`delete_promoting_children` splices the children into the node's place under its parent, in order. A plain model delete of a node with children is refused by `tree_deleting`, so descendants are never silently orphaned or silently deleted. Deleting a leaf with a plain delete works and leaves a gap in the numbering, which `fix_tree` repairs.

## Integrity

The parent column is the source of truth for structure, and sibling order comes from the stored left values. That makes verification and repair deterministic.

### Verifying a tree

`verify_tree` compares every stored left, right, and depth value against the dense values the parent column assigns, and reports each problem on its node:

```rust
let report = electronics.verify_tree().await?;
if !report.is_healthy() {
    for issue in &report.issues {
        eprintln!("{issue}");
    }
}
```

A gap from a plain leaf delete, a duplicated value, a swapped pair, a stale depth, and a value written by hand all show up, because the expected values are recomputed from the parents alone. A corrupt tree is a report, not an error.

### Repairing a tree

`fix_tree` renumbers the tree densely from the parent column, preserving sibling order, and reports what was wrong and how many rows it rewrote:

```rust
let report = electronics.fix_tree().await?;
println!("rewrote {} of {} rows", report.rewritten, report.nodes);
```

**Warning:** `fix_tree` cannot repair a broken parent column: a parent that is not in the tree, a node that is its own parent, or a parent cycle. It refuses with `CorruptTree` and writes nothing, because no renumbering can invent the missing parent. Fix the parent column by hand, then run `fix_tree` again. Structural writes refuse the same way until then.

This is also the import path: insert rows through a query with `parent_id` set and the numbering columns at their defaults, then run `fix_tree` once on any row of the tree.

## Depth Limit

Options cap how deep the tree may nest, roots at depth `0`. The default is 100. A move that would take the moved subtree past the limit is refused with `DepthExceeded` and writes nothing; parts of the tree the move does not touch are not judged. Set a shallower limit for menus:

```rust
use rupirate::nestedset::{NestedSetOptions, TreeScope};

let options = NestedSetOptions::create(
    Category::parent_id,
    Category::lft,
    Category::rgt,
    Category::depth,
)
.within(TreeScope::by(Category::tenant_id))
.max_depth(2);
```

Nodes already deeper than the limit, from a lowered limit or a hand edit, are reported by `verify_tree` and left where they are.

## Errors

Every operation returns `NestedSetError` (`src/error.rs`). Refusals carry a `422` status when they reach a handler with `?`; a broken options declaration and a database failure keep their `500`. Nothing is written when a refusal is returned.

| Error | Status | Meaning |
| --- | --- | --- |
| `MoveIntoOwnSubtree` | 422 | The target is the node itself or inside its subtree. |
| `InvalidMove` | 422 | The move makes no sense, such as inserting a node next to itself. |
| `NotInTree` | 422 | The node or target is not in the scoped tree: deleted, or in another scope. |
| `CorruptTree` | 422 | The parent column is broken: a missing parent, a self-parent, or a cycle. |
| `DepthExceeded` | 422 | The move would nest past the maximum depth. |
| `TreeTooLarge` | 422 | The scoped tree holds more than 10,000 nodes. |
| `HasDescendants` | 422 | A plain delete was refused because the node still has children. |
| `TreeOverflow` | 422 | Stored values are too corrupt to extend; run `fix_tree`. |
| `InvalidOptions` | 500 | The options are inconsistent, or a create or update set tree columns directly. |
| `Database` | 500 | The database query failed. |

## Concurrency

A structural write reads the whole scoped tree inside a transaction, locking its rows where the database supports row locks, validates against that fresh structure, and rewrites only the rows whose values change, through temporary values so a unique index never sees a collision. Two moves racing on the same tree serialize, or retry on a deadlock, and each validates against the tree the other left behind. Racing the same node to two parents leaves it under one of them, with a healthy tree either way.

Creates are the one unserialized path: two roots created at the same moment can compute the same position. A unique index over scope and `lft` makes the loser fail; without one, the duplicate is repaired by the next move or `fix_tree`.

## The Tree Service

The provider registers a `Tree` service (`src/tree.rs`) built from the configuration, for code that builds options at runtime instead of declaring them on a model. Inject it and build options with its defaults:

```rust
let options = tree.options(
    Category::parent_id,
    Category::lft,
    Category::rgt,
    Category::depth,
)
.within(TreeScope::by(Category::tenant_id));
```

Models do not use this service; their own options carry their own settings.

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `NESTEDSET_MAX_DEPTH` | `100` | The deepest level options built by the injected `Tree` service allow. Roots are depth `0`. |

A model's own `NestedSetOptions` carry their own settings and do not read this configuration.

## API Reference

### NestedSet

Your model implements `NestedSet` with one method, `nested_set_options()`. The trait provides the rest. Moves return whether the node's place changed:

| Method | What it does |
|---|---|
| `tree_creating(draft)` | Call from `Hooks::creating`; places the new row as a root |
| `tree_updating(changes)` | Call from `Hooks::updating`; refuses direct tree-column changes |
| `tree_deleting()` | Call from `Hooks::deleting`; refuses a plain delete with children |
| `append_to(parent)` / `prepend_to(parent)` | Move under a parent, last or first child |
| `insert_before(sibling)` / `insert_after(sibling)` | Move next to a sibling |
| `make_root()` / `make_root_first()` | Move to the roots, last or first |
| `move_up()` / `move_down()` | Swap with the sibling before or after |
| `ancestors()` / `descendants()` | Range queries, root first and tree order |
| `children()` / `siblings()` / `parent_node()` | Direct relations, read fresh |
| `tree_roots()` / `tree_ordered()` | Queries you can keep building on |
| `parent_key()` / `tree_depth()` | Loaded values, no query |
| `is_root()` / `is_leaf()` / `descendant_count()` | Loaded-value checks |
| `is_ancestor_of(other)` / `is_descendant_of(other)` | Compare stored values in one tree |
| `left_value()` / `right_value()` | The loaded numbering values |
| `delete_subtree()` | Delete the node and its descendants, renumber densely |
| `delete_promoting_children()` | Delete the node, children take its place |
| `verify_tree()` | Report every wrong numbering value |
| `fix_tree()` | Renumber densely from the parent column |

### Options and Scopes

| Method | What it does |
|---|---|
| `NestedSetOptions::create(parent, left, right, depth)` | Declare the four columns |
| `within(scope)` | Scope the tree |
| `do_not_place_when_creating()` | Leave placement to a later move or `fix_tree`, for imports |
| `max_depth(depth)` | Cap nesting; roots are depth 0, default 100 |
| `validate()` | Check the options before any query runs |
| `TreeScope::whole_table()` | The whole table is one tree |
| `TreeScope::by(column)` | One tree per value of a row column |
| `TreeScope::where_eq(column, value)` | Only matching rows form the tree |
| `and_by(column)` / `and_where_eq(column, value)` | Add scope conditions |
| `Tree::new(max_depth)` / `Tree::from_config(config)` | The runtime options service |
| `tree.options(parent, left, right, depth)` | Build options with the service defaults |

`TreeIntegrity::check(&options, &conditions)` and `TreeIntegrity::fix(options, conditions)` are the engine behind `verify_tree` and `fix_tree`. A `TreeReport` carries `nodes`, `rewritten`, and `issues`, and `is_healthy()` answers whether the tree is sound. `MAX_TREE_NODES` is the 10,000-node cap on one structural write.

## Limitations

- A create cannot set `parent_id`; create the node as a root, then call `append_to`. The creating hook runs before the insert, outside a transaction, so placing a child there could not be made atomic with the insert.
- Writes through a query (`update`, `insert`, `upsert`) run no hooks in Laravel Rust, so they place no rows. Import that way if you must, then run `fix_tree` once.
- A structural write reads and rewrites its whole scoped tree, capped at 10,000 nodes. Scope large tables into many trees. Ancestor and descendant range queries are not capped.
- Deleting a leaf with a plain model delete leaves a gap in the numbering. `delete_subtree` renumbers, and `fix_tree` repairs a gap.
- There is no soft-delete support and no built-in tree rendering or nested-array conversion; `tree_ordered` plus `depth` is enough to render one.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-nestedset/LICENSE).
