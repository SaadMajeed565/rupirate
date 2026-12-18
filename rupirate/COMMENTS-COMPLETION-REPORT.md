# rupirate-comments - Completion Report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed, no commits, per instructions)
**Necessity:** PASS #17 in `NEW-PACKAGES-LIST.md`. Re-verified against the
installed laravel-rust 0.3.0 source before building: grep for a comment model
over the framework crates finds only doc-comment examples (`Comment` as a
sample model in `laravel-rust-0.3.0/src/model/mod.rs` relation docs). The
framework provides polymorphic relations, the query builder with bound
parameters, migrations, and config sections; it has no comment model,
threading, moderation, or reactions. Upstream: spatie/laravel-comments
(paid) / beyondcode comments. No Rust port was found in the new-packages
review. Headless API, not upstream's Livewire component.

## Framework integration (verified against installed 0.3.0 source)

Nothing fights the framework; the package is built from its primitives:

- Tables ship as a package migration registered by the provider
  (`app.migrations().add(migrations())`), the activitylog shape.
- All reads and writes go through `laravel::db::query!` with bound values;
  no caller input becomes SQL text. Status moves carry the expected status
  in the WHERE clause, so racing moderators cannot overwrite each other.
- Configuration is a `Section` (`CommentsConfig`, `COMMENTS_*` env vars);
  the provider registers `Comments`, `Moderation`, and `Reactions` as
  singletons and nothing else. No routes: endpoints and who may moderate
  belong to the application.

## Concept classes / API shape

One concept per type, no god-class:

- `Comments` - post, reply, find/find_visible, for_subject, thread,
  count_for_subject, replies, edit, delete (soft). Builder-style setters
  mirror config; `with_gate` attaches the spam/rate hook.
- `Moderation` - queue, by_status, pending_count, approve, reject,
  mark_spam, send_to_review, transition, restore, purge.
- `Reactions` - toggle, remove, has, summary. `ReactionOutcome`,
  `ReactionSummary`.
- `Comment` - the stored row; `status()`, `is_visible()`, `author()`,
  `subject()`, `body_html()`. `CommentNode` is the thread tree.
- `CommentStatus` - pending/approved/rejected/spam with the transition
  table on the type.
- `Subject` / `Author` - the two identities, validated at construction.
  `Author::Registered` vs `Author::Guest`; `is_same` is true only for the
  same registered identity.
- `CommentPolicy` + `OwnerOnlyPolicy` - edit/delete authorization hook.
- `SpamGate` + `GateVerdict` (Allow/Hold/Spam/Reject) + `NewComment` -
  spam/rate hook; pairs with rupirate-honeypot as the trap.
- `escape_html` - rendering escape; bodies store raw.
- `CommentsError` - typed refusals with HTTP status (422 input, 403
  policy/guests, 404 missing, 409 state conflicts, 500 database).

Design defaults (mine, overridable): approval required by default, guests
off, 5000-char bodies, reply depth cap 5 (root is 0), reactions on,
re-approve on edit on. No guest email capture (unverified PII with no use
here). Subject/author ids are `i64`.

## Hostile pass

Covered with tests in `tests/redteam.rs` (plus `tests/package.rs`):

- Moderation state machine: full 4x4 transition table asserted; spam has
  one exit (back to pending), no spam-to-approved jump; deleted comments
  cannot be moderated until restored; unknown stored status is a database
  error, never guessed visible.
- Spam/abuse bounds: body character cap (chars, not bytes), empty and
  control-character bodies refused (escape sequences never store), gate
  verdicts honored, gate reject reasons bounded and control-stripped,
  reaction tokens validated and per-author distinct reactions capped at
  10, page sizes clamped, thread assembly capped at 1000 rows.
- Nested replies: depth cap enforced (including depth 0 = replies off and
  a checked-add against a hand-edited depth); replies under pending,
  rejected, spam, deleted, nonexistent, or cross-subject parents refused.
- Author identity spoofing: guest name never proves ownership (same-name
  impostor cannot edit/delete/react); docs and API require building
  `Author`/`Subject` from server-side auth/model data.
- XSS: body stores raw exactly as written and `body_html` renders it
  escaped with `<br>`; script payload asserted inert. Responsibility is
  stated in README, DOCUMENTATION, and the `Comment` doc comment.
- Edit/delete authorization: policy hook on both, owner-only default,
  edit re-queues for moderation by default so approved text cannot be
  swapped after review, rejected/spam/deleted comments cannot be edited
  back to life.
- Soft delete: invisible everywhere readers look, replies promoted in
  thread reads, restore returns prior status, purge hard-deletes the row
  and its reactions.

Findings fixed during the pass: gate reject reason unbounded, parent
depth `+1` overflow on hand-edited rows, type names stored untrimmed,
CRLF bodies rendering stray carriage returns, unknown status reported as
a misleading transition. One test bug of mine (body both over-long and
control-carrying) was fixed in the test, not the code.

## Verification

- `cargo test --offline -j 1 -p rupirate-comments`: **18 passed, 0 failed**
  (7 in `tests/package.rs`, 11 in `tests/redteam.rs`, 2 doctests ignored),
  exit 0. The first full run had 1 failure from a bug in my own test
  (a body both over the cap and control-carrying); the test was fixed and
  the rerun is green.
- `cargo clippy --offline --all-targets` for both crates: **zero warnings** (two localization warnings found in the first run were fixed and clippy rerun clean; localization tests rerun after the fix, still 16 passed).
- `cargo fmt --check` clean for both crates.
- `cargo publish --dry-run` needs crates.io network access, which is connector-only in this environment, so it was not run. Instead `cargo package --offline --allow-dirty --list` verified the publish include list is complete for both crates (sources, migration and build.rs for comments, README, DOCUMENTATION, CHANGELOG, LICENSE).

Run in the shared workspace (`~/workspace/rupirate`), one crate at a time
with `-j 1`, under heavy parallel-builder contention: long file-lock
waits, and one disk-quota linker failure in the shared target directory
that cleared after deleting this assignment's own regenerable build
artifacts. Database proofs are
SQLite in-memory via `refresh_database` and the package migration.

## Facade wiring spec (not applied; facade untouched)

In `rupirate/Cargo.toml`:

```toml
# [dependencies]
rupirate-comments = { version = "0.1", path = "../rupirate-comments", optional = true }
# [features]
comments = ["dep:rupirate-comments"]
```

In `rupirate/src/lib.rs`:

```rust
#[cfg(feature = "comments")]
pub use rupirate_comments as comments;
```

Publish `rupirate-comments` 0.1.0 before or with the facade release that
enables the feature, since the facade dependency resolves from crates.io
when publishing.

## Caveats

- Own audit, not independent. Never run in a real app.
- Database proofs are SQLite only; nothing here is SQLite-specific (bound
  parameters, standard SQL, unique index), but Postgres/MySQL were not
  exercised. Redis is not used.
- Design defaults above are mine, not the user's, and are overridable.
- Notifications (new comment, reply, moderation) are deliberately out:
  the application sends them from its handlers, where it knows its users.
  Upstream's Livewire component is likewise not ported; this is headless.
- Reaction toggle races: the unique index is the backstop, so the loser
  of a simultaneous double-toggle gets a database error rather than a
  double count. Documented in code.
