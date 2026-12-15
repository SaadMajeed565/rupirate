# Changelog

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
