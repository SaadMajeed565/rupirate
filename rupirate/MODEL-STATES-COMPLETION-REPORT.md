# rupirate-model-states - Completion Report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed, no commits, per instructions)
**Necessity:** grep for `model.state|state.machine` over the installed
laravel-rust 0.3.0 crates finds no state machine (the hits are unrelated
uses of "nested" and enum-cast machinery). The framework provides model
`Hooks`, enum casts, the fluent query builder, transactions with deadlock
retry, and `after_commit`; it has no transition rules, guards, or state
behavior. Upstream: spatie/laravel-model-states. No Rust port was found in
the new-packages review.

**Starting state note:** a substantial partial crate from the previous
builder was already in the tree and in workspace members, with docs, tests,
and no completion report. It did not compile: `cas_update::<M>` was missing
its second generic argument at both call sites, and three package tests
created an `Invoice` without its boolean flag fields, which the framework
requires. This pass fixed those, audited the whole crate line by line,
added hostile tests, and verified it. The design below is that crate's,
kept where it was sound.

## Framework integration (verified against installed 0.3.0 source)

Nothing fights the framework; the package is built from its primitives:

- Create and direct-assignment checks ride the model's own
  `Hooks::creating` / `Hooks::updating`, which the framework runs on every
  single-model write. The provider only registers the `States` defaults
  service; models need no registration.
- A transition is a compare-and-swap update (key plus expected state)
  inside `Connection::transaction_with_attempts(3, ...)` on the model's
  connection, so an invalid or losing transition writes nothing. Typed
  errors are carried out of the transaction callback through a slot cleared
  at the start of every attempt.
- Committed hooks register through the transaction's `after_commit`, so
  they run once after a successful commit and are discarded on rollback.
- State names are bound parameters everywhere; a stored or submitted value
  is checked against the enum allowlist before it is used or echoed, and
  error messages truncate untrusted values to 128 characters.

## Concept classes / API shape

One concept per type, no god-class:

- `State` (trait) - a typed enum variant set with stored `name()` values
  and the `all()` allowlist; `from_name` parses against the allowlist.
- `Transitions<S>` - the allowed-transition map: `allow`, `allow_to`,
  `allow_from`, `allow_any_to`, `can`, `allowed_from/to`, `is_final`.
  Everything undeclared is refused, self-transitions included.
- `StateField<M, S>` - one machine on one column: initial state, strict
  initial rules, guards, before/after/committed hooks, `transition_to`,
  `force_transition_to`, `repair_state`, `parse_state`, `where_state`
  scopes, `creating`/`updating` hook checks, definition `validate`.
- `HasStates` (trait) - the model-facing API delegating to its field; a
  second machine stays a plain `StateField` value.
- `States` - injectable defaults service built from `ModelStatesConfig`
  (`MODEL_STATES_STRICT_INITIAL`) for code that builds fields at runtime.
- `ModelStatesServiceProvider` - thin wiring only.
- `ModelStatesError` - typed refusals: `UnknownState`,
  `InvalidTransition`, `InitialStateNotAllowed`, `GuardRejected`,
  `HookFailed` (422), `ConcurrentTransition` (409), `NotFound` (404),
  `CommittedHookFailed`, `InvalidDefinition`, `Database` (500).

## Features vs upstream (spatie/laravel-model-states)

Parity: typed states per field, allowed transitions with refusal of
undeclared moves, initial state on create, transition hooks, forced
transitions, state query scopes, a second machine on one model.
Stronger: strict initial states refuse mass-assignment past the machine
(opt-out per field for imports), direct assignments checked in
`Hooks::updating`, compare-and-swap transitions so racing moves have
exactly one winner, guards, before/after hooks inside the transaction
that roll back with it (audit rows commit exactly when the transition
does), committed hooks for external side effects with a distinct error
when they fail after commit, a post-write check that catches a hook
rewriting the row behind the transition's back, `repair_state` for unknown
stored values, definition validation (duplicate or malformed names,
initial or transition states missing from the allowlist, state column is
the key), allowlisted request parsing with truncated error echo.
Adapted/blocked: no per-state behaviour classes as in PHP; behaviour lives
in guards, hooks, and matches on the enum (documented). No stored
transition history; an after-hook audit row is the documented pattern.
Query-level writes (`update`/`insert`/`upsert`) run no hooks in Laravel
Rust, so they bypass the machine; documented. State names are restricted
to letters, digits, `_`, `-`, `.`, at most 128 characters.

## Hostile coverage

- Invalid transitions (including from a final state, and undeclared
  self-transitions) refused atomically: stored state and hook side effects
  unchanged.
- Racing transitions on SQLite have exactly one winner; the loser gets
  `ConcurrentTransition` with expected and actual states and writes
  nothing. A stale model loses the same way, and a stale `repair_state`
  loses to whoever repaired first.
- State injection: request values (`Paid`, ` paid`, `paid' OR '1'='1`,
  empty, unknown) refused by the allowlist; a 10,000-character value is
  truncated in the error, not echoed whole.
- Side-effect rollback: failing before and after hooks roll back the state
  change and the audit rows the hooks themselves wrote. A hook that
  rewrites the row to a different state behind the transition's back is
  caught by the post-write check and rolled back whole.
- Mass assignment on create (`state = "shipped"`, unknown values) refused
  under strict initial states; the import opt-out still enforces the
  allowlist. Direct assignment bypassing the map, or naming an unknown
  state, refused in `updating`.
- Unknown stored values refused everywhere except `repair_state`; a
  deleted row reports `NotFound`; broken definitions (duplicate names,
  missing initial or transition states, malformed names) fail validation
  before any query. Guard vetoes and forced transitions still respect
  guards and hooks; a committed-hook failure keeps the transition and
  updates the model, and remaining committed hooks do not run (now
  documented in code and DOCUMENTATION.md).

## Tests

21 tests, all passing: 2 unit, 11 package, 8 redteam, against SQLite
in-memory through the framework test application. Clippy `--all-targets`
reports zero warnings (five redundant `#[must_use]` attributes on
query-builder returns were removed), and `cargo fmt --check` is clean, and `cargo publish --dry-run --allow-dirty` passes (17 files, 45.1KiB compressed).
Verification ran in the shared workspace (`cargo test -p
rupirate-model-states -j 2 --offline`): isolated copies hit the disk quota
from concurrent builders, and the workspace target already held the
framework dependencies. Cargo.lock was left alone. The crate was already a
workspace member; no workspace edit was needed for it.

## Docs

README (150 lines) + DOCUMENTATION.md per the two-file spec, facade-first
install (`features = ["model-states"]`), facade-path examples, absolute
GitHub blob URLs under `rupirate/rupirate-model-states/`, CHANGELOG 0.1.0,
MIT LICENSE matching siblings, publish include list complete. No em-dashes
in README/DOCUMENTATION. Design defaults are the previous builder's, kept
after audit: strict initial states on, self-transitions undeclared by
default, guards synchronous and seeing the loaded model, committed-hook
failure as a distinct 500.

## Facade wiring needed (coordinator)

- `rupirate/Cargo.toml`: `rupirate-model-states = { version = "0.1", path = "../rupirate-model-states", optional = true }`
- feature: `model-states = ["dep:rupirate-model-states"]`
- `rupirate/src/lib.rs`: `#[cfg(feature = "model-states")] pub use rupirate_model_states as model_states;`

## Caveats

Never run in a real application. Audit and hardening were my own, not
independent, and most of the code came from the previous builder in this
program, which I audited rather than wrote. Database proofs are SQLite
only: deadlock retry and `after_commit` follow the framework's transaction
behaviour on PostgreSQL/MySQL but were not exercised live. Calling
`transition_to` inside a caller's outer transaction runs in a savepoint;
committed hooks wait for the outer commit, and the in-memory model is
updated before it, so an outer rollback requires a reload (documented).
Guards see the loaded model, not fresh row state; a before hook is the
fresh-read check. Needs from user: none to build; ship approval and facade
integration are the coordinator's/user's call.
