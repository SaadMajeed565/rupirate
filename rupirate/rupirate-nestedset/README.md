# rupirate-nestedset

[![crates.io](https://img.shields.io/crates/v/rupirate-nestedset.svg)](https://crates.io/crates/rupirate-nestedset)
[![downloads](https://img.shields.io/crates/d/rupirate-nestedset.svg)](https://crates.io/crates/rupirate-nestedset)
[![license](https://img.shields.io/crates/l/rupirate-nestedset.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-nestedset/LICENSE)
[![docs.rs](https://docs.rs/rupirate-nestedset/badge.svg)](https://docs.rs/rupirate-nestedset)

Nested-set trees on model columns, for Laravel Rust. A model declares its parent, left, right, and depth columns and, when each tenant or menu keeps its own tree, its scope. New rows land as roots, moves place whole subtrees inside a transaction that rewrites the numbering densely, and ancestors and descendants are single range queries instead of recursive walks.

## Features

- New rows placed as roots at the end of their tree on create, or left alone with `do_not_place_when_creating` for imports.
- `append_to`, `prepend_to`, `insert_before`, `insert_after`, `make_root`, `make_root_first`, and sibling `move_up` and `move_down`, each returning whether anything moved.
- A move into the node's own subtree, or into another scoped tree, is refused and writes nothing.
- Scoped trees per tenant, menu, or shop with `TreeScope`; each scope numbers densely from `1`.
- `ancestors`, `descendants`, `children`, `siblings`, and `parent_node` as range queries, read fresh.
- `delete_subtree` and `delete_promoting_children`, both renumbering the tree densely.
- `verify_tree` reports every wrong value; `fix_tree` renumbers from the parent column and refuses broken parents.
- A maximum depth (default 100) that refuses runaway nesting, and transactional rewrites through temporary values, so unique indexes over scope and left or right are safe.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["nestedset"] }
```

```bash
# Or with cargo:
cargo add rupirate --features nestedset
```

Examples use the facade paths (`rupirate::nestedset::`). If you installed the crate directly, use `rupirate_nestedset::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-nestedset = "0.2.0"
```

Register the provider:

```rust
use laravel::Application;
use rupirate::nestedset::NestedSetServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(NestedSetServiceProvider);
});
```


The provider registers the `Tree` service for options built at runtime. Models need no registration beyond their own `Hooks`, and no package migration is needed. Add `parent_id` (nullable), `lft`, `rgt`, and `depth` columns to the model's table, with unique indexes over the scope columns and `lft`, and over the scope columns and `rgt`. The indexes turn a racing create into an error instead of a duplicated value, and rewrites are built to never collide with them.

## Quick Start

A shop's categories, one tree per tenant:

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

Create categories as usual; each one starts as a root in its tenant's tree. Then place them:

```rust
use laravel::model::create;
use rupirate::nestedset::{NestedSet, NestedSetError, NestedSetResult};

async fn build_catalogue() -> NestedSetResult<Vec<Category>> {
    let electronics = create!(Category { tenant_id: 1, name: "Electronics" })
        .await
        .map_err(NestedSetError::Database)?;
    let mut phones = create!(Category { tenant_id: 1, name: "Phones" })
        .await
        .map_err(NestedSetError::Database)?;
    phones.append_to(&electronics).await?;
    assert_eq!(phones.tree_depth(), 1);

    // Everything under Electronics, in tree order:
    electronics.descendants().await
}
```

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `NESTEDSET_MAX_DEPTH` | `100` | The deepest level options built by the injected `Tree` service allow. Roots are depth `0`. |

A model's own `NestedSetOptions` carry their own settings and do not read this configuration.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-nestedset/DOCUMENTATION.md) for the full guide: scopes, moves, deletes, integrity check and repair, and the depth limit.

## Limitations

- A create cannot set `parent_id`; create the node as a root, then call `append_to`. The creating hook runs before the insert, outside a transaction, so placing a child there could not be made atomic with the insert.
- Writes through a query (`update`, `insert`, `upsert`) run no hooks in Laravel Rust, so they place no rows. Import that way if you must, then run `fix_tree` once.
- A structural write reads and rewrites its whole scoped tree, capped at 10,000 nodes. Scope large tables into many trees; range queries are not capped.
- Deleting a leaf with a plain model delete leaves a gap in the numbering. `delete_subtree` renumbers, and `fix_tree` repairs a gap.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-nestedset/LICENSE).
