# rupirate-nestedset - Completion Report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed, no commits, per instructions)
**Necessity:** grep for `nested.set` over the installed laravel-rust 0.3.0
crates finds no tree implementation (hits are nested commands, route
bindings, and validation). Framework relations are plain parent/child only:
no left/right numbering, no ancestor or descendant range queries, no move
operations, no integrity repair. Upstream: kalnoy/nestedset
(laravel-nestedset). No Rust port was found in the new-packages review.

**Starting state note:** no `rupirate-nestedset` directory existed; the
previous builder never reached it. This crate was built fresh in this pass,
following the sibling `rupirate-sortable` shape (options, scope, typed
errors, dense transactional rewrites, two-file docs).

## Framework integration (verified against installed 0.3.0 source)

Nothing fights the framework; the package is built from its primitives:

- Root placement on create rides the model's own `Hooks::creating`, which
  the framework runs before the insert; direct-assignment and orphan-delete
  guards ride `Hooks::updating` and `Hooks::deleting`. The provider only
  registers the `Tree` defaults service; models need no registration.
- The framework runs creating hooks outside a transaction and has no
  created hook, so a child cannot be placed atomically at create time. A
  create that sets `parent_id` is therefore refused with guidance, and
  `append_to` after the create does the placement transactionally. This is
  a deliberate safety adaptation from upstream, documented in both doc
  files.
- Every structural write runs in
  `Connection::transaction_with_attempts(3, ...)` on the model's
  connection: read the whole scoped tree in left order with
  `lock_for_update()` where supported, rebuild the tree from the parent
  column in memory, validate and apply the operation, then rewrite left,
  right, and depth densely through temporary values so unique indexes over
  (scope, lft) and (scope, rgt) never see a transient collision. Typed
  errors survive the transaction callback through a slot cleared per
  attempt, as in sortable.
- Ancestors, descendants, children, and siblings are range queries through
  the framework query builder with bound parameters, read fresh by key
  inside the scope. Scope column names come from typed `Column<M, T>`
  values validated against `M::META.columns` before any query.

## Concept classes / API shape

One concept per type, no god-class:

- `NestedSet` (trait) - the model-facing API: `tree_creating`,
  `tree_updating`, `tree_deleting`, `append_to`, `prepend_to`,
  `insert_before`, `insert_after`, `make_root`, `make_root_first`,
  `move_up`, `move_down`, `delete_subtree`, `delete_promoting_children`,
  `ancestors`, `descendants`, `children`, `siblings`, `parent_node`,
  `tree_roots`, `tree_ordered`, `verify_tree`, `fix_tree`, and loaded-value
  accessors (`parent_key`, `tree_depth`, `is_root`, `is_leaf`,
  `descendant_count`, `is_ancestor_of`, `is_descendant_of`).
- `NestedSetOptions<M>` - per-model rules: typed parent
  (`Column<M, Option<M::Key>>`), left, right, and depth (`i64`) columns,
  `TreeScope`, `do_not_place_when_creating`, `max_depth` (default 100).
- `TreeScope<M>` - one tree per tenant, menu, or shop: `by(column)` (value
  read from the row), `where_eq(column, value)` (fixed), `and_by` /
  `and_where_eq`. `ScopeValue` / `ScopeColumnValue` cover text, integer,
  boolean, and nullable scope columns.
- `Tree` - injectable defaults service built from `NestedSetConfig`
  (`NESTEDSET_MAX_DEPTH`) for code that builds options at runtime.
- `TreeIntegrity` - `check` and `fix` over explicit options and scope
  conditions, returning a `TreeReport` of typed `TreeIssue`s
  (`WrongLeft`, `WrongRight`, `WrongDepth`, `DepthExceeded`,
  `BrokenStructure`). The trait's `verify_tree` / `fix_tree` delegate.
- `NestedSetServiceProvider` - thin wiring only.
- `NestedSetError` - typed refusals with 422 status
  (`MoveIntoOwnSubtree`, `InvalidMove`, `NotInTree`, `CorruptTree`,
  `DepthExceeded`, `TreeTooLarge`, `HasDescendants`, `TreeOverflow`), 500
  for `InvalidOptions` and `Database`.

Algorithm: the parent column is the source of truth for structure and the
stored left values order siblings. Each structural write rebuilds the tree
from parents, applies the operation in memory, renumbers densely from 1 to
2n with an iterative depth-first walk (no call-stack depth risk), and
rewrites only changed rows in two phases. Gaps and duplicates are repaired
by the next structural write instead of accumulating, which deliberately
differs from upstream's shift-by-arithmetic updates. A broken parent
column (missing parent, self-parent, cycle) blocks structural writes and
`fix_tree` with `CorruptTree` and writes nothing, because renumbering
cannot invent a parent.

## Features vs upstream (kalnoy/nestedset)

Parity: nested-set storage with parent, left, right, and depth columns;
append, prepend, insert before and after, make root, sibling up and down;
ancestors, descendants, children, siblings, and parent queries; roots and
depth-first order; scoped trees; integrity check (`countErrors` equivalent,
with the errors spelled out) and `fixTree` repair; subtree delete.
Stronger: move-into-own-subtree and cross-scope moves refused atomically
inside the transaction against fresh structure, dense renumbering that
self-repairs gaps and duplicates, unique-index-safe rewrites, a maximum
depth, a 10,000-node cap per scoped tree for structural writes (counted
before loading), direct-assignment refusal in `updating`, plain-delete
orphan guard in `deleting`, promote-children delete as an explicit
operation instead of silent cascade, typed errors, overflow refusal with
repair from the parent column.
Adapted/blocked: a create cannot set `parent_id` (framework hook timing,
above); create as root then `append_to`. No soft-delete support, no
nested-array conversion or tree rendering, no `whereIsLeaf` scope (the
builder has no column-arithmetic condition; `is_leaf` covers loaded
models). Query-level writes run no hooks, so imports place no rows until
`fix_tree`; documented. Two creates racing for the same root position need
the unique index to make the loser fail (documented); without it the
duplicate is repaired by the next move or `fix_tree`.

## Hostile coverage

- Move into own subtree refused in every form (append and prepend under a
  descendant, insert before and after a descendant, append to self), and
  insert-next-to-self refused; the tree is byte-identical afterwards and
  verifies healthy.
- Cross-scope moves refused with `NotInTree`; both trees untouched. A
  hostile scope value (`main' OR '1'='1`) is a bound parameter and forms
  its own literal tree.
- Concurrent moves on SQLite: two appends to different parents both land,
  racing the same node to two parents leaves it under exactly one, and the
  tree verifies healthy either way.
- Corrupt parents (cycle, orphan) block moves and `fix_tree` with
  `CorruptTree`, writing nothing; after a hand repair of the parent,
  `fix_tree` succeeds. Values corrupted to `i64::MAX` refuse new roots
  with overflow instead of wrapping, then `fix_tree` renumbers from the
  parents and creates work again. Swapped numbering and a stale depth are
  reported by `verify_tree` and repaired preserving the visible order.
- Depth bound: appending past `max_depth` refused with the exact depth and
  limit, node left as a root, tree healthy. Tree size cap counted before
  loading the scope.
- Create-time injection: setting `parent_id`, `lft`, or `rgt` on create
  refused; direct assignment of tree columns on update refused while
  ordinary fields still update; plain delete of a parent refused, leaf
  delete leaves a gap that verify flags and fix repairs; stale and deleted
  nodes refused with `NotInTree`; broken options (duplicate column, key as
  tree column, scope over a tree column, negative max depth) fail
  validation before any query.

## Tests

23 tests, all passing: 4 unit, 10 package, 9 redteam, against SQLite
in-memory through the framework test application, with unique indexes over
(scope, lft) and (scope, rgt) in the test schema. Clippy `--all-targets`
reports zero warnings, and `cargo fmt --check` is clean, and `cargo publish --dry-run --allow-dirty` passes.
Verification ran
in the shared workspace (`cargo test -p rupirate-nestedset -j 2 --offline`,
together with model-states): isolated copies hit the disk quota from
concurrent builders, and the workspace target already held the framework
dependencies. The crate was added to workspace members with a one-line
edit; Cargo.lock was left alone.

## Docs

README (131 lines) + DOCUMENTATION.md per the two-file spec, facade-first
install (`features = ["nestedset"]`), facade-path examples, absolute GitHub
blob URLs under `rupirate/rupirate-nestedset/`, CHANGELOG 0.1.0, MIT
LICENSE matching siblings, publish include list complete. No em-dashes in
README/DOCUMENTATION. Design defaults are mine: dense renumbering instead
of shift arithmetic, parent column as source of truth, create-as-root then
append, explicit delete semantics, maximum depth 100, 10,000-node cap.

## Facade wiring needed (coordinator)

- `rupirate/Cargo.toml`: `rupirate-nestedset = { version = "0.1", path = "../rupirate-nestedset", optional = true }`
- feature: `nestedset = ["dep:rupirate-nestedset"]`
- `rupirate/src/lib.rs`: `#[cfg(feature = "nestedset")] pub use rupirate_nestedset as nestedset;`

## Caveats

Never run in a real application. Audit and hardening were my own, not
independent. Database proofs are SQLite only: row locking and deadlock
retry follow the framework's transaction behaviour on PostgreSQL/MySQL but
were not exercised live. A structural write reads and rewrites its whole
scoped tree; that is the documented trade for category and menu trees, not
million-node trees, and the 10,000-node cap enforces it. Ancestor and
descendant range queries are uncapped. Generic key types are supported for
the parent column, but only integer keys were exercised in tests. Needs
from user: none to build; ship approval and facade integration are the
coordinator's/user's call.
