# Changelog

All notable changes to `rupirate-opening-hours` will be documented in this file.

## [0.1.3] - 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::opening_hours::`) and the docs recommend the facade. No code changes.

## [0.1.2] - 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade-first install (facade recommended, direct install kept as the alternative) with the import-path note. The direct install snippets now say 0.1.2. No code changes.

## [0.1.1] - 2026-12-08

- Docs only: README now shows the facade install instructions (`cargo add rupirate --features opening-hours`). No code changes.

## [0.1.0] - 2026-12-08

- Initial release: weekly schedules with split days, overnight ranges, and `24:00` end-of-day times; exceptions for single dates, recurring month/day dates, and date ranges; filters; next and previous open/close searches with search options and a day limit; the current open range; open/closed time differences; week and day views; IANA timezone support with daylight-saving handling; JSON definitions with merging of overlapping ranges; schema.org structured-data import and export; JSON metadata on days and ranges; and an optional `holidays` feature that closes on public holidays from `rupirate-holidays`.
