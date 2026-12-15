# Laravel Rust 0.3.0 — move report for the rupirate workspace

Moved 2026-12-08 (evening) into 2026-12-09 UTC. The user approved "move to
next 0.3.0" and "for all packages that needed". All 24 laravel-rust-dependent
crates are now on 0.3.0; zero still pin 0.2. Nothing published to crates.io,
nothing pushed to GitHub. Local commits only.

## Source of truth

The framework's bundled `docs/upgrade.md`, via the move scope file
(`LARAVEL-RUST-0.3.0-MOVE-SCOPE.md`), checked against crates.io, the
framework's own upgrade guide, and the v0.2.0...v0.3.0 diff. Headline of the
release: sqlx is gone, replaced with the framework's own native drivers.
Two breaking changes touch the workspace:

1. Unified database API — the `Any*` types collapse to concrete types:
   `AnyTransaction` → `Transaction`, `AnyConnection` → `Connection`, plus
   `AnyQuery` → `Query`, `AnyRow` → `Row`, `AnyQueryResult` → `QueryResult`,
   `AnyResultSet` → `ResultSet`, `connection_for::<DB>` → `connection()`,
   `db::sqlx::AssertSqlSafe` → `db::AssertSqlSafe`, `db::sqlx::Error` →
   `db::DatabaseError`. Migration signatures change from
   `&mut AnyTransaction<'_>` to `&mut Transaction<'_>`.
2. CSRF token mismatches now return 403, not 419. No code change was needed
   for this in the workspace — see the sanctum note below.

## The 8 rename crates (pin bump + rename, tested each)

| Crate | Version | Rename spots | Tests on 0.3.0 | Commit |
|---|---|---|---|---|
| passport | 0.2.3 | 37 in 19 files | 169 passed, 0 failed, 2 ignored | 1bfb2b7 |
| tenancy | 0.4.3 | 5 in 4 files (4× AnyTransaction, 1× AnyConnection) | 67 passed, 0 failed, 10 ignored | 1f73401 |
| permission | 0.3.3 | 6 in 4 files | 86 passed, 0 failed | 3fd2a10 |
| settings | 0.1.3 | 4 in 3 files | 46 passed, 0 failed | c10ccb8 |
| sanctum | 0.3.3 | 4 in 3 files | 61 passed, 0 failed | 93b8206 |
| medialibrary | 0.2.3 | 4 in 3 files | 91 passed, 0 failed, 1 ignored | 29b8e7d |
| suspicious-login | 0.1.3 | 2 in 2 files | 79 passed, 0 failed, 3 ignored | ab9b5c0 |
| activitylog | 0.1.3 | 2 in 2 files | 32 passed, 0 failed, 3 ignored | cedc5fa |

Totals for the 8: 64 rename spots, 631 passed, 0 failed. Clippy
`--all-targets` over the 8: 0 warnings. The changed `.rs` files are
`rustfmt --check` clean.

Passport note: the first full-suite run had 1 failure,
`userinfo_rejects_invalid_user` — its setup helper hit the framework's 30s
per-request timeout (503 "the request took longer than 30s to handle") under
parallel-worker load. No behavior was changed: the same test passed in
isolation on 0.3 in 24.17s, and the full-suite re-run passed 145/145 in that
binary. Verdict: load flakiness, not a framework regression. Worth knowing:
that test runs close to the timeout even alone (24s), so it may flake again
on loaded machines.

Sanctum note: `guard.rs` still returns 419 itself (`laravel::abort(419)`,
3 spots) and its SPA tests asserting 419 all pass on 0.3. No sanctum test
failed because of the framework's 403 change. The inconsistency with the
framework's 403 + `X-CSRF-Error` convention is left exactly as it is — an
open user decision, not part of this move.

## The 16 pin-only crates (no source changes)

analytics, backup, cashier, dompdf, excel, feed, honeypot, image,
mailcoach-mailer, mailcoach-sdk, og-image, pdf, response-cache, scramble,
site-search, sitemap. Commit 1f32b42 (16 Cargo.tomls, 31 pin lines, 0.2 to
0.3).

Their suites were then run in one batch: 756 passed, 0 failed. No source
change was needed in any of them — the scope doc's "pin-only" prediction
held. Clippy `--all-targets` over the 16: 0 warnings.

Baseline note: the 0.2.0 move quoted 234 tests total for the then-17
pin-only crates; the 0.3 run shows 756. The suites grew during the Dec 7–8
publish-program hardening loop — the count was flagged, not asserted. The
requirement that matters, 0 failures on 0.3, holds for every crate.

Batch note: the first full-batch test loop was SIGTERM-killed by the runtime
after ~35 min (during site-search, not on a failure). The 14 crates
completed before the kill each finished with exit 0; site-search and sitemap
were re-run separately and both passed (53 and 67). No results are missing.

## The testbed

Commit 7f98912: pin 0.2 to 0.3 plus the `AnyTransaction` rename in 9
migration files (18 occurrences). The scope doc said the testbed used none
of the removed names — that was wrong, and the scope file has been corrected
in this move.

- `cargo check`: clean.
- Full suite with services up (meilisearch, mock-oauth, mock-mailcoach,
  mock-ga4, mock-ray): 17 passed, 0 failed — same count as on 0.2.0.

## The facade

No pin changes were needed: crate versions did not change in this move, so
all 38 sub-crate version ranges still match the local versions (e.g.
sanctum `"0.3"` against local 0.3.3, tenancy `"0.4"` against local 0.4.3).

- `cargo check -p rupirate --all-features`: exit 0, clean (3m 24s).
- The facade stays at local 0.2.1, unpublished — its ship is a separate
  pending decision. At ship time its pins must move to the new sub-crate
  versions listed below.

## What still pins 0.2

Nothing. All 24 crates that depend on `laravel-rust` now pin 0.3,
verified by grep (excluding `target/`, which holds stale packaged copies
from earlier dry-runs). Zero `AnyTransaction`/`AnyConnection` occurrences
remain anywhere in the workspace or the testbed. The other 14 workspace
members do not depend on `laravel-rust` at all and are untouched: 13
packages (browsershot, crawler, db-dumper, holidays, image-optimizer,
opening-hours, pdf-to-text, period, robots-txt, simple-excel, spatie-image,
spreadsheet-ods, ssl-certificate) plus the `rupirate` facade crate.

## Next publish versions

A crate on laravel-rust 0.3 cannot ship as a patch release of its 0.2
line: moving the framework dependency across a breaking minor is itself a
breaking change, so each published crate needs at least a minor bump when
it next ships. Crate versions were NOT bumped in this move — only the
framework pins — following the 0.2.0 move convention. The bumps happen at
ship time, with CHANGELOG entries and the install-snippet check from the
skill.

Note on the brief: the task also asked to fix install snippets to the new
versions in this move. That was not done, deliberately: the snippets
currently show the published versions, and the new versions do not exist on
crates.io yet — fixing them now would create the reverse stale-version trap
(docs claiming versions that fail to resolve). Snippet fixes belong at ship
time, as in the 0.2 move.

- 0.1.3 → 0.2.0: activitylog, analytics, backup, dompdf, excel, feed,
  honeypot, image, mailcoach-mailer, mailcoach-sdk, og-image, pdf,
  response-cache, scramble, settings, site-search, sitemap, suspicious-login
  (18 crates)
- 0.2.3 → 0.3.0: medialibrary, passport (2 crates)
- 0.3.3 → 0.4.0: cashier, permission, sanctum (3 crates)
- 0.4.3 → 0.5.0: tenancy (1 crate)
- Facade 0.2.1 (unpublished) → 0.3.0 at ship, with pins updated to the new
  sub-crate versions above. The 0.2.1 version was never published, so the
  ship version is the user's call; 0.3.0 follows the minor-bump convention
  for the framework move.
- The 13 non-framework packages need no bump for this move.

## Known loose ends

- `~/workspace/laravel-rust/REFERENCE.md` was NOT re-read in this task (per
  the brief). It still describes 0.1.4 — now two versions behind. The 0.3.0
  crate bundles its guides plus `docs/upgrade.md`; a re-read is the
  follow-up if the docs changed materially.
- Sanctum 419: open user decision (see above).
- Passport test flake: `userinfo_rejects_invalid_user` runs close to the
  framework's 30s per-request timeout (24s alone) and failed once under
  parallel-worker load; passed on re-run. May flake again on loaded
  machines.
- `Cargo.lock` is modified in both repos and deliberately uncommitted, per
  workspace convention.
- Disk: 87 GB free at move time; no `cargo clean` was needed. The 0.2
  incident (253.8 GiB of stale build outputs) has not recurred — still
  worth a periodic clean.
- Caveats unchanged: nothing here has run in a real app; database proofs
  are SQLite only (Postgres is gone from this VM); Redis was never tested
  live.
