# Changelog

## 0.3.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- The `rupirate-holidays` requirement (the `holidays` feature) moves to the 0.3 line, and the facade gains the `opening_hours_holidays` forwarding feature for it.

## 0.2.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## [0.2.0] - 2026-12-15

- The single-file crate is split by concept: `src/time.rs` (`Time`, `TimeRange`, `OpeningHoursForDay`, `SearchOptions`), `src/schedule.rs` (`OpeningHours`), `src/builder.rs`, `src/definition.rs` (JSON definitions), `src/structured_data.rs` (schema.org), and `src/error.rs`. Public paths are unchanged.
- Breaking: filters must now be `Send + Sync`, so `OpeningHours` is `Send + Sync` and can be shared between threads. `OpeningHoursFilter` names the boxed filter type.
- Breaking: `OpeningHoursError` is now `#[non_exhaustive]`; match it with a wildcard arm.
- Breaking (stricter parsing): `Time::parse` rejects signs, single-digit minutes, and inner whitespace; definition dates reject signed or space-padded parts; unknown keys inside JSON day/range objects are errors; structured-data times reject invalid seconds (`"08:00:99"`), and a non-string `opens`/`closes`/`validFrom`/`validThrough` is an error instead of being treated as missing.
- The search horizon is clamped at `OpeningHours::MAX_DAY_LIMIT` (3660 days), so a huge `day_limit` cannot make a search walk the calendar for effectively ever.
- `diff_*` on a plain weekly schedule counts whole weeks arithmetically instead of walking every day, and the day-walking form no longer builds an interval list.
- Structured-data export writes a full-day `00:00-00:00` range as closing at `24:00`, so it round-trips as a full day instead of importing back as closed. A weekday listed twice in one specification counts once.
- Added `TimeRange::is_full_day`, `OpeningHoursForDay::ranges` and `is_full_day`, and `SearchOptions::new` / `with_cap` / `with_search_until`.
- Docs: the README documentation link no longer has a doubled `rupirate/` path segment, and the install snippets say 0.2.

## [0.1.5] - 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io. No code changes.

## [0.1.4] - 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.4. No code changes.

All notable changes to `rupirate-opening-hours` will be documented in this file.

## [0.1.3] - 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::opening_hours::`) and the docs recommend the facade. No code changes.

## [0.1.2] - 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade-first install (facade recommended, direct install kept as the alternative) with the import-path note. The direct install snippets now say 0.1.2. No code changes.

## [0.1.1] - 2026-12-08

- Docs only: README now shows the facade install instructions (`cargo add rupirate --features opening-hours`). No code changes.

## [0.1.0] - 2026-12-08

- Initial release: weekly schedules with split days, overnight ranges, and `24:00` end-of-day times; exceptions for single dates, recurring month/day dates, and date ranges; filters; next and previous open/close searches with search options and a day limit; the current open range; open/closed time differences; week and day views; IANA timezone support with daylight-saving handling; JSON definitions with merging of overlapping ranges; schema.org structured-data import and export; JSON metadata on days and ranges; and an optional `holidays` feature that closes on public holidays from `rupirate-holidays`.
