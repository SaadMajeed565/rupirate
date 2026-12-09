# Laravel Rust 0.2.0 — move report for the rupirate workspace

Moved 2026-12-07 (evening). The user approved "Move to 0.2 now — start
with the 7 macro crates". All 24 laravel-rust-dependent crates are now on
0.2.0; zero still pin 0.1. Nothing published to crates.io, nothing pushed
to GitHub. Local commits only.

## Source of truth

The framework's bundled `docs/upgrade.md`, read from the downloaded
`laravel-rust-0.2.0` crate source (not from second-hand notes). The one
breaking compile change is `laravel::db::migrations!` moving from an
expression-position macro to a module-level declaration:

```rust
laravel::db::migrations!(fn migrations = "database/migrations");
// call site: .with_migrations(migrations()) or .add(migrations())
```

## The 7 macro crates (pin bump + macro move, tested each)

| Crate | Version | Tests on 0.2.0 | Commit |
|---|---|---|---|
| medialibrary | 0.2.0 | 91 passed, 0 failed (26 lib + 31 feature + 13 package + 20 red-team + 1 doctest) | f9bc847 |
| passport | 0.1.6 | 169 passed, 0 failed, 2 ignored | caa35d8 |
| sanctum | 0.2.2 | 61 passed, 0 failed | 17dfef0 |
| permission | 0.2.3 | 86 passed, 0 failed | 033ff9f |
| tenancy | 0.3.0 | 67 passed, 0 failed, 10 ignored | 0085e23 |
| activitylog | 0.1.0 | 6 passed, 0 failed, 2 ignored | f1e9741 |
| settings | 0.1.0 | 22 passed, 0 failed | e764d99 |

Total for the 7: 502 passed, 0 failed. Clippy `--all-targets` over the
7: 0 warnings. The 7 changed `provider.rs` files are `rustfmt --check`
clean (one follow-up fmt commit, c638b2e, collapsed the short
`.add(migrations())` calls to one line).

Tenancy note: the scope doc flagged the sticky-connections default
(`true` in 0.2.0) as a possible mask for a central/tenant routing
mistake. Tenancy's full suite passes on 0.2.0 (67, one more than the
66 recorded at the 0.3.0 features build — the extra passing test is in
the doctest suite, not a routing change). No routing failure surfaced.

## The 17 pin-only crates (no source changes)

The testbed wires all 17, so its build failed until their pins moved:
analytics, backup, cashier, dompdf, excel, feed, honeypot, image,
mailcoach-mailer, mailcoach-sdk, og-image, pdf, response-cache,
scramble, site-search, sitemap, suspicious-login. Commit 293bbf8
(17 Cargo.tomls, 33 pin lines, 0.1 to 0.2).

Their own suites were then run in one batch: 234 passed, 0 failed.
No source change was needed in any of them — the scope doc's
"pin-only" prediction held.

## The testbed

Commit 524c90e: pin 0.1 to 0.2 plus the `migrations!` spot in
`src/app.rs:35` (`.with_migrations(migrations())`, module-level
declaration above `configure()`).

- `cargo check`: clean.
- Full suite with services up (meilisearch, mock-oauth, mock-mailcoach,
  mock-ga4, mock-ray): 17 passed, 0 failed — same count as on 0.1.4.

The first `cargo check` after the testbed pin showed 28 errors, all
version-mismatch artifacts of the mixed 0.1/0.2 graph, none of them
real 0.2 API breaks: 17 `ServiceProvider` trait-bound failures (the
17 crates above), 5 `?` error-conversion failures (handlers calling
0.1 crates returning the 0.1 `Error` type), 4 mismatched-type errors
(Request/Response/Download across versions), 2 `IntoMiddleware`
failures (response-cache, honeypot). All 28 vanished with the pin
bumps. No other 0.2 API break surfaced anywhere in the workspace.

## Environment incident (not a code problem)

Mid-move, cargo failed writing `Cargo.lock` with "Disk quota
exceeded". The workspace `target/debug/build/` held 253.8 GiB of stale
build-script outputs (542 files over 200 MB, many duplicate
`out/package-*` copies from repeated builds). `cargo clean` removed
147,840 files / 253.8 GiB and writes worked again. `target/` is
gitignored build output; nothing of value was lost, but the rebuild
cost a few minutes per crate. The workspace will bloat again the same
way if `cargo clean` is never run — worth a periodic clean.

## What still pins 0.1

Nothing. All 24 crates that depend on `laravel-rust` now pin 0.2.
The other 14 workspace members do not depend on `laravel-rust` at
all and are untouched. The `rupirate` info crate (0.1.0) has no
framework dependency.

## Next publish versions

A crate on laravel-rust 0.2 cannot ship as a patch release of its
0.1 line: moving the framework dependency across a breaking minor is
itself a breaking change, so each published crate needs at least a
minor bump when it next ships:

- passport 0.1.6 -> 0.2.0
- sanctum 0.2.2 -> 0.3.0
- cashier 0.2.2 -> 0.3.0
- permission 0.2.3 -> 0.3.0
- tenancy 0.3.0 -> 0.4.0
- medialibrary 0.2.0 -> ships as 0.2.0 on laravel-rust 0.2 (the move
  is folded in; it ships once, as the scope doc's second option)
- socialite 0.2.2 -> 0.3.0 if ever re-shipped (removed locally)
- activitylog, settings, and the 17 pin-only crates are all still
  0.1.0 and unpublished; their first publish will be on 0.2 anyway.

Crate versions were NOT bumped in this move — only the framework
pins. The bumps above happen at ship time, with CHANGELOG entries
and the install-snippet check from the skill.

## Known loose ends

- `~/workspace/laravel-rust/REFERENCE.md` was NOT re-read in this
  task (per the brief). It still describes 0.1.4. The 0.2.0 crate
  bundles 69 guides plus `docs/upgrade.md`; a re-read is the
  follow-up if the 0.2.0 docs changed materially.
- `rupirate-testbed/src/app.rs` has two pre-existing rustfmt
  import-ordering diffs (lines 1 and 25) that predate this move.
  Left alone; not introduced here.
- `Cargo.lock` is modified in both repos and deliberately
  uncommitted, per workspace convention.
- Caveats unchanged: nothing here has run in a real app; database
  proofs are SQLite only (Postgres is gone from this VM); Redis was
  never tested live.
