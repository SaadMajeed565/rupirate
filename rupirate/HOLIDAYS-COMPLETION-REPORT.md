# rupirate-holidays — completion report

Loop complete, clean verdict. No publish, no GitHub push (coordinator
handles the ship).

## Verdicts

- **Rich featured: YES.** 26 countries (was 8), regions for DE/AU/
  FR/BR/GB, 5 locales, full upstream query API, business days,
  custom holidays, serde. Remaining gaps are documented in
  HOLIDAYS-FEATURES-REPORT.md and in Limitations: ~74 upstream
  countries (lunar/Hebrew/Umm al-Qura calendars), CH cantons, ES
  regions, PT municipalities, and 45 more locales.
- **Production ready: YES.** 59 tests pass, clippy 0 warnings,
  `cargo fmt --check` clean, `cargo publish --dry-run` passes,
  testbed builds with `cargo check`.
- **Clean docs: YES.** README 83 lines, DOCUMENTATION.md 504 lines,
  both to the two-file spec, 0 em-dashes, 0 testbed mentions,
  install snippets say 0.1.0, doc examples verified by compiling
  tests.

## Tests: before / after

- Before: 8 unit tests + 1 doctest = 9.
- After: 12 unit + 27 integration (`tests/package.rs`) + 13
  red-team (`tests/red_team.rs`) + 6 doc-example
  (`tests/doc_examples.rs`) + 1 doctest = **59 passed, 0 failed**.

## What was built and fixed

Country data was checked against the upstream `spatie/holidays`
country files on GitHub `main` and, for Norway and ACT
Reconciliation Day, against the governing acts and the ACT
government list.

### Bugs in the old code, all proven live against the old code

- **F1 (GB substitute collision):** Christmas Day on a Sunday
  shifted to Monday 26 December, colliding with Boxing Day. The old
  code returned two holidays on 2022-12-26. Fixed with the upstream
  substitute rules (Christmas Sunday moves to Tuesday). Proven by a
  duplicate-date check over every year 2000-2100 for GB, GB-SCT,
  and GB-NIR.
- **F2 (AU stale name):** the old code returned "Queen's Birthday"
  for 2026. Now "King's Birthday" from 2023 (2022 in WA).
- **F3 (DE missing holidays):** Ascension Day and Whit Monday are
  national in Germany and were missing entirely. Added, with the
  Unity Day history and the 2017 Reformation Day one-off.
- **F4 (unvalidated years):** the old code accepted any year
  although `HolidaysError::UnsupportedYear` existed and was never
  constructed. Year 0 returned a calendar starting
  "-0001-12-31" (New Year's Day observed back into year -1), and
  year 300000 panicked at `src/lib.rs:111` (the `fixed()` expect).
  Years are now validated to 1..=9999 everywhere, and
  `easter_sunday`/`orthodox_easter` return `Option`.
- **F5 (CA Victoria Day):** my first implementation returned
  25 May 2026. The rule is the Monday *preceding* 25 May, so
  18 May 2026. Caught by the test, fixed.
- **F6 (GB Christmas Sunday offset):** my first substitute rule
  moved Christmas Sunday by 3 days (28 December 2022) instead of
  to Tuesday (27 December). Caught by the test, fixed.
- **F7 (JP substitute arithmetic):** the substitute/citizen loops
  used unchecked date addition. Now `checked_add_signed`.
- **F8 (`add_business_days` overflow):** `days.abs()` panics on
  `i32::MIN` in debug. Now computed in `i64`. The negative path is
  proven live with -10000 days; the `i32::MIN` case itself is
  fixed by inspection (running it to completion would take
  millions of years of simulated days).
- **F9 (December 9999 parse):** `get_in_range_str("9999-12", ...)`
  wrongly errored because the last-day-of-month helper built
  1 January year 10000. Fixed; regression test added.
- **F10 (NL):** King's Day Sunday shift and the every-five-years
  Liberation Day were missing. Added.
- **F11 (CA):** Civic Holiday, National Day for Truth and
  Reconciliation, and Easter Monday were missing. Added.
- **F12 (JP):** equinoxes, variable holidays, Mountain Day,
  Emperor's Birthday history, and the substitute/citizen rules
  were missing. Added per the upstream file.
- **F13 (US):** Good Friday was listed although it is not a
  federal holiday and upstream does not list it. Removed. Names
  aligned to upstream English ("Christmas", "Thanksgiving",
  "Martin Luther King Day", "Labor Day", "Columbus Day").
- **F14 (US Juneteenth):** kept, gated to 2021+ as upstream does.

### New features

26 countries, regions (DE 16, AU 8, FR 10, BR 27, GB 4), locales
(de/fr/nl/ja/el), `get_in_range` / `get_in_range_str` /
`get_upcoming` / `get_long_weekends` / `get_by_type` /
`is_today_holiday` / `get_name`, business-day helpers,
custom holidays, serde, typed errors. New deps: `serde` (+
`derive`), `serde_json` (dev only), `chrono` with the `serde`
feature. No other new dependencies.

### Pre-release API break (0.1.0 was never published)

`Holidays::for_country` now builds a calendar and returns
`Result`; `easter_sunday`/`orthodox_easter` return `Option`; the
old infallible `is_holiday`/`on` statics are replaced by builder
methods and `Holidays::list`. The testbed's two call sites in
`src/http/handlers/misc.rs` were updated to the new API. The
testbed builds; its suite has one unrelated failure
(`admin_analytics_renders`, connection refused to a Google
Analytics endpoint on 127.0.0.1:18082, a service that is not
running in this VM).

## Docs

- README.md: 83 lines (spec: 80-150). Install snippet says 0.1.0.
- DOCUMENTATION.md: 504 lines, nested TOC, one section per
  feature, source files named per section. Two doc-example bugs
  were caught by compiling the examples as tests (serde `?` does
  not convert to `HolidaysError`; German/French examples needed
  `.locale("en")`).
- CHANGELOG.md: single 0.1.0 entry for the first release, noting
  the pre-release API change.

## Honest caveats

- Never run in a real app. The audit was mine, not independent.
  Design defaults are mine, not the user's (listed in
  HOLIDAYS-FEATURES-REPORT.md).
- Database proofs are SQLite-only by construction (this crate
  uses no database at all); Postgres is gone from this VM.
  Redis was never tested live (this crate does not use Redis).
- Holiday dates were verified against upstream source files and
  official rules where feasible, but the remaining ~74 countries
  were not built and the tables are not exact before a holiday's
  introduction where upstream does not gate (CA Truth and
  Reconciliation, BR Black Consciousness Day). Check official
  announcements before using results for legal or payroll
  decisions.

## Phase A quality sweep (batch F1, 2026-12-15) — 0.2.0 prepared, not published

Split `lib.rs` into `calendar`, `holiday`, and `easter` modules. Cross-year observed/substitute days now belong to the year they fall in (US New Year 2022 observed 2021-12-31 is in the 2021 list and `is_holiday` agrees). `add_business_days`/`business_days_between` use whole-week arithmetic with per-year holiday sets instead of day-by-day table rebuilds. Added `previous_business_day`, `get_names`, `with_custom_holiday_typed`, `locale_code`, `Holiday::new`/`with_region`, `HolidayType` string conversions; `locale()` accepts full tags (`de-DE`). `HolidaysError` is non-exhaustive. Facade and `rupirate-opening-hours` sibling constraints moved to 0.2. Caveats: country data not re-verified rule-by-rule against live upstream in this pass; region codes case-sensitive; unknown locales fall back to English.
