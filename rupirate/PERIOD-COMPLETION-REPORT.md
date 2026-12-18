# rupirate-period: completion report

Date: 2026-12-08. Loop worker report for the rupirate publish program
(package #29). The loop ran to a clean verdict. Nothing was published
to crates.io and nothing was pushed to GitHub; the coordinator handles
publishing.

## Verdict

- Rich featured: YES. Full parity with Spatie `spatie/period`, verified
  against the live upstream README. Every upstream method is built
  (see PERIOD-FEATURES-REPORT.md), except the items listed under
  "Deliberately not built", each with its reason.
- Production ready: YES. 74 tests pass, 0 failures; clippy 0 warnings;
  `cargo fmt --check` clean; `cargo publish --dry-run` passes (14
  files, 96.3 KiB); testbed builds with `cargo check`; `cargo doc`
  builds with no warnings.
- Clean docs: YES. README is 80 lines (spec: 80-150), DOCUMENTATION.md
  is 586 lines, both to the two-file spec, 0 em-dashes in either, no
  testbed mentions. All 30 Rust code blocks in DOCUMENTATION.md were
  extracted and run as a test: all compile and pass. The running
  example (Fern Cottage bookings) is locked in as an integration test.

## Test counts

Before: 13 unit tests + 1 doctest (14 total). The starting crate had an
empty `tests/` directory even though its README claimed integration
tests lived there.

After: 51 unit tests + 10 integration tests (`tests/package.rs`) +
12 red-team tests (`tests/redteam.rs`) + 1 doctest = 74 total, 0 failed.

## What was built

The starting crate was one 321-line `src/lib.rs` with a half-open
interval and 8 methods. It is now 5 modules plus tests:

- `src/precision.rs`: `Precision` (Year, Month, Day, Hour, Minute,
  Second) with flooring, one-unit steps, and calendar month/year
  stepping with chrono clamping (31 Jan + 1 month is 28 Feb).
- `src/boundaries.rs`: `Boundaries` (ExcludeNone, ExcludeStart,
  ExcludeEnd, ExcludeAll).
- `src/period.rs`: `Period` and `PeriodDuration`. Added `make`,
  `from_date_strs`, `parse`/`FromStr`, `ending_at`, `with_precision`,
  `with_boundaries`, `with_start`/`with_end` (now style-preserving),
  `length`, `duration_parts`, `effective_duration`,
  `effective_start`/`effective_end`, `included_start`/`included_end`,
  inclusion flags, `ceiling_end`, `touches`, `overlaps_with_any`,
  `equals`, all ten start/end comparisons, `overlap`, `overlap_any`,
  `subtract`, `diff_symmetric`, `renew`, and the `PeriodIter`
  iterator. All comparisons run on the effective half-open interval.
- `src/collection.rs`: `PeriodCollection` with overlap-all, subtract,
  subtract-collection, boundaries, gaps, union, intersect, map,
  filter, reduce, and visualization.
- `src/visualizer.rs`: `visualize`, mirroring Spatie's Visualizer.
- `src/error.rs`: `PeriodError` gained an `InvalidFormat` variant
  (input truncated to 100 characters in the error).

## What was fixed

Pre-existing issues found on the first re-read:

- `cargo fmt --check` failed on the starting code. Fixed by running
  `cargo fmt`.
- The README said "Not on crates.io yet", had no crates.io install
  snippet, was 45 lines (below the 80-150 spec), and pointed at
  integration tests that did not exist (`tests/` was empty). Rewritten
  to the two-file spec; DOCUMENTATION.md written from scratch.
- `CHANGELOG.md` said only "Initial release." Expanded to describe
  the 0.1.0 feature set.

Logic bugs found in re-read and fixed before they shipped:

- `duration_parts` first added calendar years/months with
  `Precision::add_units`, which adds precision units: for a
  second-precision period it would have added seconds instead of
  months. Fixed to calendar month addition with overflow step-back.
- `overlap` with no `others` returned a copy of an invalid period
  instead of `None`. Fixed with a validity guard.
- Three DOCUMENTATION.md examples were wrong as first written (an
  `overlaps_with_any` assertion that is false, a `subtract` piece
  count of 4 instead of 3, a collection subtract that leaves 1 piece
  instead of 2). All three were caught by extracting and running the
  doc examples, then fixed; all 30 blocks now pass.

Red-team findings (all proven live by `tests/redteam.rs`):

- No security vulnerability was found. Inverted periods built with
  `new_unchecked` stay conservative in every new method (comparisons
  false, operations `None`/empty), including a wide inverted span
  designed to spoof collection operations. Empty periods cannot claim
  membership anywhere. Timeline-edge values (`MIN_UTC`/`MAX_UTC`)
  error or saturate instead of panicking or looping. Malformed parse
  input (including a 10 KB string) is rejected with a short error.
  Month/year stepping handles clamping and leap years.

## Docs

- README.md: 80 lines. Install snippets say `rupirate-period =
  "0.1.0"` (crates.io) and the path form.
- DOCUMENTATION.md: 586 lines. Nested-bullet TOC, Introduction,
  Installation, Getting Started, one section per feature,
  Configuration, Limitations, License. Running example: Fern Cottage
  January 2026 bookings.
- CHANGELOG.md: 0.1.0 entry dated 2026-12-08 describing the full
  feature set. Version NOT bumped; the coordinator publishes at 0.1.0.
- No new dependencies. No version mentions of any other version in
  either doc file.

## Verification

- `cargo test -p rupirate-period`: 51 unit + 10 integration + 12
  red-team + 1 doctest, 0 failed.
- `cargo clippy -p rupirate-period --all-targets`: 0 warnings.
- `cargo fmt -p rupirate-period -- --check`: clean.
- `cargo publish -p rupirate-period --dry-run --allow-dirty`: passes.
- `cargo check` in `~/workspace/rupirate-testbed`: builds.
- `cargo doc -p rupirate-period --no-deps`: no warnings.
- DOCUMENTATION.md: 30 Rust code blocks extracted and run as a test:
  all compile and pass (temporary test file deleted after the run).

## Honest caveats

- The crate has never run in a real app.
- The audit was the loop worker's own, not independent.
- The design defaults listed in PERIOD-FEATURES-REPORT.md are the
  builder's, not the user's. The largest is the deliberate deviation
  from upstream: cross-precision comparisons are allowed instead of
  returning a precision-mismatch error.
- Database proofs do not apply (the crate has no database use), and
  Redis was never involved.
- `Display` changed format in this build (from chrono's default
  `2026-01-01 00:00:00 UTC` to RFC 3339). The crate is pre-publish at
  0.1.0, so this is a pre-release change, but any code that stored the
  old display form will not parse back to the same string.
- `length()` counts precision units, so a second-precision period
  reports seconds. This is documented in both doc files, but it is the
  easiest thing for a user porting from Spatie to get wrong: the
  Spatie-like default is `from_date_strs` / `make` with day precision.

## Phase A quality sweep (batch F1, 2026-12-15) — 0.2.0 prepared, not published

`PeriodDuration`/`PeriodIter` split into `duration`/`iter` modules (`PeriodIter` is now `FusedIterator`). `PeriodError` non-exhaustive with a dedicated `Overflow` variant replacing misleading equal-endpoint `EndBeforeStart` on timeline overflow. `Precision::add_units` returns `None` for negative/hostile counts instead of panicking or wrapping. `visualize` clamps width to `1..=10_000` and sanitizes control characters in labels. `subtract` merges cutters before sweeping (linearithmic). Added `Period::shift`, `PeriodCollection::covered_duration`/`get`/`into_periods`, and `as_str`/`Display`/`FromStr` for `Precision` and `Boundaries`. `DOCUMENTATION.md` added to the published include list, docs link fixed, facade constraint moved to 0.2. UTC-only and cross-precision comparison remain deliberate, documented deviations.
