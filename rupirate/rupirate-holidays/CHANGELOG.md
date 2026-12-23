# Changelog

## 0.3.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.

## 0.2.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## [0.2.0] - 2026-12-15

- Fixed: observed/substitute days that fall in the neighbouring calendar year now belong to the year they fall in. US New Year's Day 2022 (a Saturday, observed Friday 31 December 2021) is in the 2021 list and `is_holiday(2021-12-31)` agrees; previously it appeared in the 2022 list with a 2021 date. Every holiday returned for a year now falls inside that year.
- Fixed: `add_business_days` and `business_days_between` no longer walk day by day rebuilding the year's holiday table for every step; whole weeks are jumped/counted arithmetically with each year's set built once, so large counts stay fast.
- Added: `previous_business_day`, `get_names` (every holiday on a date), `with_custom_holiday_typed`, `locale_code`, `Holiday::new`/`with_region`, and `HolidayType::as_str` with `Display`/`FromStr`. `locale()` accepts full tags such as `de-DE` and uses the primary subtag.
- Breaking: `HolidaysError` is now `#[non_exhaustive]`, and the cross-year observed-day placement above. The crate is split by concept (`calendar`, `holiday`, `easter`, `countries`, `i18n`); the public API is otherwise unchanged.
- Docs: README documentation links fixed (they pointed at a non-existent `rupirate/rupirate-holidays/` path).

## [0.1.5] - 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io. No code changes.

## [0.1.4] - 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.4. No code changes.

All notable changes to `rupirate-holidays` will be documented in this file.

## [0.1.3] - 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::holidays::`) and the docs recommend the facade. No code changes.

## [0.1.2] - 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install first, matching the README. No code changes.

## [0.1.1] - 2026-12-08

- Docs only: README now shows the facade install instructions (`cargo add rupirate --features holidays`). No code changes.

## [0.1.0] - 2026-12-08

- First release: holiday calendars for 26 countries, regional holidays, locales, business days, custom holidays, serde, and typed errors.
- **Note:** the API was rebuilt during the pre-publish loop and differs from the unpublished 2026-12-02 stub: `Holidays::for_country` now builds a calendar and returns a `Result`, `easter_sunday` and `orthodox_easter` return `Option`, and the old infallible `is_holiday`/`on` statics are replaced by the builder methods and `Holidays::list`.
