# rupirate-opening-hours — completion report

Loop complete, clean verdict. No publish, no GitHub push (coordinator
handles the ship).

## Verdicts

- **Rich featured: YES.** Everything in OPENING-HOURS-FEATURES-REPORT.md
  is built against upstream Spatie `spatie/opening-hours` and its
  official Rust port, verified against the live upstream docs. The
  remaining gaps are documented there and in Limitations: the
  formatted structured-data export, `get_filters()`, day-level range
  forms, serde impls on value types, and numeric-offset timezones.
- **Production ready: YES.** 117 tests pass, clippy 0 warnings,
  `cargo fmt --check` clean, `cargo publish --dry-run` passes with
  default features and with `--all-features`, testbed builds with
  `cargo check`.
- **Clean docs: YES.** README 82 lines, DOCUMENTATION.md 871 lines,
  both to the two-file spec, 0 em-dashes, 0 testbed mentions, install
  snippets say 0.1.0, TOC slugs verified against headings, doc
  examples verified by compiling tests.

## Tests: before / after

- Before: 8 unit tests + 1 proptest + 1 doctest = 10.
- After: 32 unit + 36 doc-example (`tests/doc_examples.rs`) + 31
  integration (`tests/package.rs`) + 16 red-team
  (`tests/red_team.rs`) + 2 doctests = **117 passed, 0 failed**.

## What was built and fixed

The draft was a 381-line weekly schedule. The loop rebuilt it into a
full upstream-parity crate (see OPENING-HOURS-FEATURES-REPORT.md for
the feature list and the pre-release API changes).

### Security and correctness findings, all proven live

- **F1 (overlap accepted silently):** the draft accepted overlapping
  ranges on one day, which made `next_close_at` return the first
  range's end while the business stayed open. Overlapping ranges are
  now rejected with `OverlappingRanges`, unless merging is enabled.
  Proven by the builder test.
- **F2 (diff double-count):** an overnight spill plus a same-day
  range covering the same minutes would double-count open time in a
  naive sum. Diffs now sum the union of clipped intervals. Proven by
  the `diff_does_not_double_count_spills` test and the oracle test.
- **F3 (calendar-edge panics):** naive date arithmetic near the ends
  of chrono's range could panic on overflow. Every search and diff
  path now uses checked date arithmetic. Proven by the year 1 /
  year 0 / year 9999 / year 10000 tests.
- **F4 (hand-built 24:00 start):** `TimeRange::new` is public, so a
  caller can build a range starting at 24:00, which has no
  `NaiveTime` form. Queries now skip such ranges instead of
  unwrapping or returning a bogus time. Proven by the red-team test.
- **F5 (hostile input):** malformed time strings (unicode dashes,
  full-width digits, trailing junk), hostile JSON definitions
  (wrong types, unknown keys, reversed and oversized ranges, bad
  timezones), and hostile structured data (missing fields,
  `PublicHolidays`, overlapping specs) all fail cleanly with typed
  errors. Proven by table-driven red-team tests and proptest fuzz
  over arbitrary strings.
- **F6 (DST gap):** a closing time inside a spring-forward gap has
  no local form. The `*_tz` close queries return `None` instead of
  guessing, and gap openings are skipped in searches. Proven by the
  2026-03-08 New York tests.
- **F7 (oracle cross-check):** a brute-force minute-by-minute oracle
  built from raw range tuples agrees with `is_open_at`,
  `next_open_at`, `next_close_at`, `previous_open_at`,
  `previous_close_at`, and `diff_in_open_minutes` over ~350 query
  times and four diff spans on a schedule with split days, an
  overnight range, a spill-overlapping same-day range, and
  exceptions. No disagreement was found.

### New dependencies

- `chrono-tz` 0.10 (IANA timezones, pure-Rust data, no network).
- `serde_json` 1 (JSON definitions, structured data, metadata).
- Optional: `rupirate-holidays` 0.1 behind the `holidays` feature
  (default off). `serde` was added during the build and removed
  again as unused.

## Docs

- README.md: 82 lines (spec: 80-150). Install snippet says 0.1.0.
- DOCUMENTATION.md: 871 lines, nested TOC, one section per feature,
  Harbor Diner running example, source file named per section.
  Every code example is mirrored in `tests/doc_examples.rs` and
  compiles. Unsure behaviors are listed at the end of the document.
- CHANGELOG.md: single 0.1.0 entry for the first release.

## Honest caveats

- Never run in a real app. The audit was mine, not independent.
  Design defaults are mine, not the user's (listed in
  OPENING-HOURS-FEATURES-REPORT.md).
- Database proofs are SQLite-only by construction (this crate uses
  no database at all); Postgres is gone from this VM. Redis was
  never tested live (this crate does not use Redis).
- The `cap` / `search_until` semantics for backwards searches and
  the structured-data dayOfWeek-plus-validity behavior are the
  author's readings of upstream, listed under Unsure behaviors in
  DOCUMENTATION.md for the user to confirm.
- The `holidays` feature depends on `rupirate-holidays` 0.1.0,
  which is published on crates.io.

## Install snippet version

0.1.0 in Cargo.toml, README.md, DOCUMENTATION.md (including the
`holidays` feature example), and CHANGELOG.md. The version was not
bumped; the coordinator publishes at 0.1.0.

## Phase A quality sweep (batch F1, 2026-12-15) — 0.2.0 prepared, not published

Split the 3,167-line single file into `time`, `schedule`, `builder`, `definition`, `structured_data`, and `error` modules. Filters must be `Send + Sync` so `OpeningHours` is `Send + Sync` (`OpeningHoursFilter` alias added); `OpeningHoursError` non-exhaustive; stricter time/date/JSON/structured-data parsing (signs, single-digit minutes, unknown metadata keys, invalid seconds, non-string structured fields all error); search horizon clamped at `MAX_DAY_LIMIT` 3660; `diff_*` counts whole weeks arithmetically on plain weekly schedules and streams the union otherwise; structured export of a full-day `00:00-00:00` range now closes at `24:00` so it round-trips; duplicate `dayOfWeek` entries deduped; `TimeRange::is_full_day`, `OpeningHoursForDay::ranges`/`is_full_day`, `SearchOptions` constructors added; docs link fixed. Facade constraint moved to 0.2; the holidays dependency constraint moved to 0.2 with the holidays bump.
