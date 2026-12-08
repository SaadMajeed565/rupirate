# Changelog

All notable changes to `rupirate-holidays` will be documented in this file.

## [0.1.0] - 2026-12-08

- First release: holiday calendars for 26 countries, regional holidays, locales, business days, custom holidays, serde, and typed errors.
- **Note:** the API was rebuilt during the pre-publish loop and differs from the unpublished 2026-12-02 stub: `Holidays::for_country` now builds a calendar and returns a `Result`, `easter_sunday` and `orthodox_easter` return `Option`, and the old infallible `is_holiday`/`on` statics are replaced by the builder methods and `Holidays::list`.
