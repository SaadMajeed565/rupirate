# rupirate-sortable - Completion Report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed, no commits, per instructions)
**Necessity:** grep for ordering-column behaviour (`order_column`, `sortable`,
`nested.set`) over the installed laravel-rust 0.3.0 crates finds no ordering
implementation (the one `order_column` hit is an internal macro name,
`untyped_order_columns!`, in laravel-rust-database). The framework provides
model `Hooks`, the fluent query builder, transactions with deadlock retry, and
row locking; it has no order-column maintenance, move operations, or scoped
sequences. Upstream: spatie/eloquent-sortable. No Rust port was found in the
new-packages review.

**Starting state note:** a partial crate from an earlier attempt was already in
the tree and in workspace members, but it did not compile (13 errors: scope
closures captured a typed column into fn pointers, the transaction callback
was not an async closure, `ScopeRule` clone bounds) and had no completion
report. This pass fixed the compile errors, audited the whole crate line by
line, hardened it, and verified it. The design below is that crate's, kept
where it was sound.

## Framework integration (verified against installed 0.3.0 source)

Nothing fights the framework; the package is built from its primitives:

- Placement on create rides the model's own `Hooks::creating`, which the
  framework runs on every single-model create. The provider only registers
  the `Ordering` defaults service; models need no registration.
- All reads/writes go through the framework model query builder with bound
  parameters. Scope column names come from typed `Column<M, T>` values and
  are validated against `M::META.columns` before any query.
- Moves run in `Connection::transaction_with_attempts(3, ...)` on the model's
  connection, with `lock_for_update()` on the scope read where the database
  supports row locks. Typed errors are carried out of the transaction
  callback through a slot that is cleared at the start of every attempt, so
  a retry that fails differently reports its own failure.

## Concept classes / API shape

One concept per type, no god-class:

- `Sortable` (trait) - the model-facing API: `sortable_options`,
  `sort_creating`, `ordered`/`ordered_desc`, `move_order_up/down`,
  `move_to_start/end`, `move_to_position`, `swap_order`, `reorder_scope`,
  `renumber_scope`, `order_position`, `is_first/last_in_order`,
  `next/previous_in_order`, `set_new_order`,
  `set_new_order_starting_at`, `set_new_order_by`.
- `SortableOptions<M>` - per-model rules: typed `i64` order column,
  `OrderScope`, `do_not_sort_when_creating`, `starting_at`.
- `OrderScope<M>` - one sequence per parent/category/tenant:
  `by(column)` (value read from the row), `where_eq(column, value)` (fixed),
  `and_by` / `and_where_eq` to combine. `ScopeValue` / `ScopeColumnValue`
  cover text, integer, boolean, and nullable scope columns.
- `Ordering` - injectable defaults service built from `SortableConfig`
  (`SORTABLE_STARTING_AT`, `SORTABLE_SORT_WHEN_CREATING`) for code that
  builds options at runtime.
- `SortableServiceProvider` - thin wiring only.
- `SortableError` - typed refusals with 422 status (`InvalidPosition`,
  `NotInScope`, `DuplicateIds`, `UnknownIds`, `IncompleteOrder`,
  `OrderConflict`, `EmptyOrder`, `TooManyIds`, `OrderOverflow`), 500 for
  `InvalidOptions` and `Database`.

Algorithm: inside one transaction, read the scope in order (key as tiebreak),
validate the request against that fresh state, then rewrite the scope densely
from `starting_at`, touching only changed rows, in two phases through
temporary values disjoint from current and final values. A unique index over
(scope, order) therefore never sees a transient collision, gaps and
duplicates are repaired by the next move instead of accumulating, and racing
reorders serialize or retry and each validate against the state the other
left. This deliberately differs from upstream's shift-by-one arithmetic,
which carries gaps and duplicates forever.

## Features vs upstream (spatie/eloquent-sortable)

Parity: order column with sort-on-create (opt-out supported), explicit value
on create kept, move up/down/to start/to end, swap, `ordered`/`ordered_desc`,
group scoping (upstream `buildSortQuery`), `setNewOrder` with start value,
`setNewOrderByCustomColumn`, starting value.
Stronger: `move_to_position` with refusal instead of clamping,
`reorder_scope` permutation check for drag-and-drop endpoints (upstream has
no equivalent guard), conflict refusal for partial `set_new_order` instead of
silent duplicates, dense-repairing rewrites, transactional moves with row
locks and deadlock retry, typed errors, a 10,000-id cap per reorder call
(`MAX_REORDER_IDS`), overflow refusal at `i64::MAX` instead of wrapping,
positions/neighbours read fresh, `renumber_scope`.
Adapted/blocked: order column is `i64` only (no nullable or fractional
ordering; dense integer rewrites make them unnecessary). Query-level writes
(`update`/`insert`/`upsert`) run no hooks in Laravel Rust, so they place no
rows; documented. Two creates racing for the same next value need the unique
index to make the loser fail (documented, tested); without it the duplicate
is repaired by the next move.

## Hostile coverage

- Positions 0, negative, past-the-end, `i64::MIN/MAX`: `InvalidPosition`,
  nothing written, never clamped.
- Forged reorder lists: duplicate, unknown, cross-scope, partial, and empty
  lists refused whole; the other scope is untouched. Oversized lists
  (10,001 ids) refused before any query.
- Cross-scope swap refused; stale models (row moved to another scope or
  deleted behind the model's back) cannot move and report no position.
- Racing reorders, racing moves, and racing creates on SQLite leave a dense
  permutation with no duplicated positions.
- Scope values carrying SQL (`acme' OR '1'='1`) are bound parameters and form
  their own literal scope.
- Order overflow at `i64::MAX` refused, not wrapped; duplicate legacy order
  values repaired by a move.
- `set_new_order` on a row-scoped model is a typed `InvalidOptions` pointing
  at `reorder_scope`; `set_new_order_by` resolves custom-column values inside
  the fixed scope, so a value duplicated outside the scope does not block it.

## Tests

31 tests, all passing: 2 unit, 17 package, 12 redteam, against SQLite
in-memory through the framework test application, with unique indexes over
(scope, order) in the test schema. Clippy `--all-targets` reports zero
warnings, `cargo fmt --check` is clean, and `cargo publish --dry-run`
passes (15 files, 45.3KiB compressed), on the final code. The main dependency carries
`database-sqlite` because the framework database crate does not compile
without a driver (the dry-run verify caught this); nothing in the crate is
SQLite-specific.

Verification ran in an isolated copy of the two crates with their own target
directory (`~/workspace/.tmpdir/iso-rupirate/`), because the shared workspace
did not resolve at the start of this pass (facade requires `rupirate-excel
^0.2`, the tree has 0.3.0, from a concurrent builder) and its target lock was
saturated. The crate is already a workspace member; a workspace-level
`cargo test -p rupirate-sortable` still needs one run by the coordinator once
resolution is repaired. Cargo.lock was left alone.

## Docs

README (122 lines) + DOCUMENTATION.md per the two-file spec, facade-first
install (`features = ["sortable"]`), facade-path examples, absolute GitHub
blob URLs under `rupirate/rupirate-sortable/`, CHANGELOG 0.1.0, MIT LICENSE
matching siblings, publish include list complete (DOCUMENTATION.md was
missing from it and is now included). No em-dashes in README/DOCUMENTATION.
Design defaults are mine: dense rewrites instead of shift-by-one, refusal
instead of clamping, permutation-checked reorder, 10,000-id cap, starting
value 1.

## Facade wiring needed (coordinator)

- `rupirate/Cargo.toml`: `rupirate-sortable = { version = "0.1", path = "../rupirate-sortable", optional = true }`
- feature: `sortable = ["dep:rupirate-sortable"]`
- `rupirate/src/lib.rs`: `#[cfg(feature = "sortable")] pub use rupirate_sortable as sortable;`

## Caveats

Never run in a real application. Audit and hardening were my own, not
independent, and part of the code came from an earlier attempt in this
program that I audited rather than wrote. Database proofs are SQLite only:
row locking and deadlock retry follow the framework's transaction behaviour
on PostgreSQL/MySQL but were not exercised live (the optional local Postgres
was not used; SQLite race tests plus the framework's own transaction
semantics are the evidence). A move reads and rewrites its whole scope; that
is the documented trade for drag-and-drop lists, not million-row ordering.
Needs from user: none to build; ship approval and facade integration are the
coordinator's/user's call.
