# Laravel Rust 0.2.0 — move scope for the rupirate workspace

Prepared 2026-12-07 (evening). Static scope only: read the upstream
0.2.0 notes and grepped the workspace. Nothing was compiled against
0.2.0, and no code was changed. A real build may surface more.

## What changed upstream (0.2.0, released 2026-12-04)

Source: the framework's bundled `docs/upgrade.md`, as quoted in
Flavio Copes' guide (flaviocopes.com/laravel-rust, updated Dec 4).

1. `laravel::db::migrations!` moved out of function bodies to a
   module-level declaration. New form:
   `laravel::db::migrations!(fn migrations = "database/migrations");`
   then `.with_migrations(migrations())`. This is the one breaking
   compile change. Reason given: so rust-analyzer can index migration
   files for autocomplete and inline diagnostics.
2. Sticky database connections now default to `true` — reads after a
   write stay on the primary writer.
3. `Decimal` zero values keep their scale (`"0.00"` instead of `"0"`).
4. JSON request key byte budgets are now capped relative to `LimitBody`.
5. `laravel::queue::tables!()` adds a composite index on
   `jobs (queue, id)`.
6. Requires Rust 1.99 or later. This VM has rustc 1.100.1 — fine.

## What the workspace actually touches

Verified by grep over live crate source on 2026-12-07 (excludes
`target/`):

| Upstream change | Workspace impact |
|---|---|
| `migrations!` move | 7 crates call it inside a function body, one spot each in `provider.rs`: activitylog, medialibrary, passport, permission, sanctum, settings, tenancy. Plus the testbed (`rupirate-testbed/src/app.rs`). |
| Sticky connections default true | No crate sets sticky config. Behaviour change only. Tenancy deserves a re-test: it captures the central connection at boot and asserts central/tenant routing, and sticky reads could mask a routing mistake. |
| Decimal zero scale | No crate uses `Decimal` in live source. No impact. |
| JSON key budgets | No crate sets request body limits. No impact. |
| `queue::tables!()` index | No crate calls it. No impact. |

## The version-bump cost (the bigger half)

- 24 of the 38 workspace crates depend on `laravel-rust`, and all 24
  pin `version = "0.1"`. Cargo treats 0.1 and 0.2 as incompatible,
  so every one of those 24 needs its pin bumped to `"0.2"` and a new
  release version — a patch release cannot carry a 0.2 dependency.
- The 6 already-published crates all pin 0.1: passport 0.1.6,
  sanctum 0.2.2, cashier 0.2.2, permission 0.2.3, tenancy 0.3.0
  (socialite 0.2.2 too, though it was removed locally).
- The other 17 dependent crates need only the pin bump, a rebuild,
  and their test suite re-run — no source change.
- The 14 crates that do not depend on `laravel-rust` at all are
  untouched.

## The medialibrary question

Medialibrary 0.2.0 is finished and awaiting ship approval, and it is
one of the 7 crates that calls `migrations!`. Two ways to ship it:

- Ship 0.2.0 on laravel-rust 0.1 now, then release a 0.2.1 (or 0.3.0)
  for the framework move right after. Two releases, no waiting.
- Fold the framework move into medialibrary first and ship once, on
  laravel-rust 0.2. One release, but the ship waits on the move.

Either way, the move itself is a workspace-wide pass across all 24
pins, not a single package loop — it cuts across the one-at-a-time
order.

## Move now, or wait?

- For moving now: the macro fix is 7 one-spot edits plus the testbed;
  everything else is pins and re-tests. The longer the workspace sits
  on 0.1.4, the more new work lands on the old pin and has to be
  re-done.
- For waiting: 0.2.0 is the third framework release in four days, and
  the beta is expected to break again before stable in ~6–8 weeks.
  A move now may be followed by another one soon after.
- Middle path: move only the 7 published-or-ready crates' pins when
  they next ship, and leave the other 17 on 0.1 until they are
  hardened. That spreads the cost but leaves the workspace split
  across framework versions.

## What this scope does not prove

- No `cargo update` or compile was run against laravel-rust 0.2.0, so
  other API breaks not listed in the upgrade notes would only show up
  in a build.
- The sticky-default behaviour change was not tested against tenancy's
  routing tests; it is flagged, not verified.
- Doc links: upstream guide
  https://flaviocopes.com/laravel-rust/ (section "What changed in
  v0.2.0").
