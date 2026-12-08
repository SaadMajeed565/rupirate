# rupirate-opening-hours — features report

Upstream: Spatie `spatie/opening-hours` (PHP) and its official Rust
port `spatie-opening-hours`, verified against the live docs at
<https://spatie.be/docs/opening-hours-rust/v1/usage> (read 2026-12-08)
and the PHP README. The crate started as a 381-line draft with only a
weekly schedule, `is_open_at`, `next_open_at`, `next_close_at`, and
`ranges_for_day`. Everything below was built in this loop.

## Built

- **Times and ranges:** `Time` (minute precision, `00:00` to `24:00`,
  `24:00` as a valid end-of-day time), `TimeRange` with
  `contains_time` / `contains_night_time` / `overlaps` /
  `overflows_next_day` / `is_reversed` / `duration_minutes` /
  `with_data`, `TimeRange::from_midnight`, `from_list`, `Display`.
- **Day values:** `OpeningHoursForDay` (sorted, non-overlapping
  ranges plus metadata) with `from_strings` / `from_ranges` /
  `from_merged_ranges` / `from_definition`, `is_open_at` /
  `is_open_at_night`, day-level `next_open` / `next_close` /
  `previous_open` / `previous_close`, `for_time` /
  `for_night_time`, indexing and iteration.
- **Exceptions:** full dates, recurring month/day dates (Feb 29
  allowed), date ranges for both kinds, `close_on` /
  `close_on_recurring`, typed-day variants, precedence
  filters > full-date > recurring > weekly, `exceptions()` and
  `exceptional_closing_dates()`.
- **Filters:** closures deciding any date's hours, first `Some` wins,
  on the builder (`filter`) and the schedule (`add_filter`),
  `filter_count()`.
- **Overnight hours:** `overflow` flag (default off, matching
  upstream); `current_open_range` reports the spill even when the
  flag is off.
- **Searches:** `next_open_at` (skips the current range),
  `next_close_at`, `previous_open_at`, `previous_close_at`, all with
  `_with` forms taking `SearchOptions` (`cap`, `search_until`) and a
  configurable day limit (default 8, or 366 with exceptions).
- **Current range:** `current_open_range` plus `*_start` / `*_end`,
  returning a `DateTimeRange` with `start` / `end` / `duration` /
  `contains`.
- **Diffs:** `diff_in_open_*` and `diff_in_closed_*` in seconds,
  minutes, hours, and days, signed, subsecond-precise, union-based
  so overlapping ranges are never double-counted.
- **Week and day views:** `for_week`, `for_week_combined`,
  `for_week_consecutive_days`, `for_day`, `for_day_name`,
  `for_date`, `for_date_time`, `ranges_for_day`,
  `regular_closing_days` / `regular_closing_days_iso`.
- **Day checks:** `is_open_on` (weekday name, full date, `MM-DD`),
  `is_closed_on`, `is_open` / `is_closed` (now, local time),
  `is_always_open` / `is_always_closed`.
- **Timezones:** `chrono-tz` IANA timezones, business and output
  timezones, `*_tz` query methods, daylight-saving gaps skipped and
  ambiguous fall-back times resolved to earliest.
- **JSON definitions:** `OpeningHours::create`,
  `create_and_merge_overlapping_ranges`,
  `merge_overlapping_ranges`, `to_definition` (round-trips),
  day ranges (`"monday to friday"`, `"monday - wednesday"`),
  exception ranges, per-day and per-range metadata, timezone objects.
- **Structured data:** `create_from_structured_data` /
  `create_from_structured_data_str` / `as_structured_data`
  (schema.org `OpeningHoursSpecification`, dayOfWeek names and URLs,
  `validFrom` / `validThrough`, `00:00-00:00` closed, `23:59` end of
  day, seconds stripped, `PublicHolidays` rejected).
- **Metadata:** JSON data on days (`day_with_data`) and ranges
  (`with_data`), round-tripped through JSON definitions.
- **Holidays:** optional `holidays` feature (default off) with
  `close_on_holidays(Holidays)` from the sibling
  `rupirate-holidays` crate; no holiday calendars are duplicated
  here. Without the feature, the same wiring works by hand with a
  filter, and that pattern is documented.

## Design decisions (mine, not the user's)

- `next_open_at` skips the range you are inside (upstream behavior).
  The draft returned the query time itself when open.
- `overflow` defaults to off (upstream default). The draft always
  overflowed.
- Overlapping ranges are an error by default; merging is opt-in.
- Exception ranges cap at 366 days; reversed ranges error.
- Fixed numeric offsets (`-05:00`) are not a business timezone;
  IANA names only.
- `next_close_at` returns the end of the range you are in, even when
  the next range starts exactly at that end (no chaining of adjacent
  ranges). When two ranges cover one instant, the latest end wins.
- `cap` / `search_until` in backwards searches act as lower bounds
  (the author's symmetric reading of the upstream forward case).
- Structured-data import treats a spec with both `dayOfWeek` and a
  validity window as exceptions on matching weekdays inside the
  window (upstream does not spell this case out).
- `00:00-00:00` parses as a full-day range; only structured-data
  import treats it as closed all day.
- `to_definition` emits all 7 weekdays and expands exception ranges
  into single dates. Filters are not serialized.
- A closing time in a daylight-saving gap returns `None` from the
  `*_tz` close queries instead of a guessed time.

## Deliberately not built

- `as_structured_data_formatted` (custom strftime plus offsets
  applied on 1970-01-01): the plain export covers the use case.
- `get_filters()`: closures have no stable identity to return;
  `filter_count()` is provided instead.
- Day-level `_range` forms and a subsecond `PreciseTime` type:
  minute-precision `Time` plus subsecond-aware `NaiveDateTime`
  handling in the diffs covers the behavior.
- Serde impls on the value types: the JSON definition API is the
  serialization story.
- A Laravel provider or database storage: the crate is a
  framework-agnostic utility by design (per the necessity report),
  with no config, no migrations, and no env vars.
- Numeric-offset business timezones: `chrono-tz` is IANA-only.
  Callers with a fixed offset convert to naive local time first.

## Pre-release API changes (0.1.0 was never published)

- `next_open_at` skips the current range instead of returning the
  query time when open.
- `overflow` defaults to false instead of always on.
- `ranges_for_day` returns `Vec<TimeRange>` instead of
  `Vec<(NaiveTime, NaiveTime)>` (the old form cannot express
  `24:00`).
- `OpeningHours` no longer implements `Clone` (filters hold
  closures); `Debug` is implemented by hand.
- The testbed's two call sites (`builder().day(..)` and
  `is_open_at`) are unchanged and still compile.
