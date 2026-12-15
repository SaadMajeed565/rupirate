# Changelog

## [0.1.5] - 2026-12-09

- Docs only: README.md and DOCUMENTATION.md links to DOCUMENTATION.md and LICENSE now use absolute GitHub URLs, so they work from crates.io. No code changes.

## [0.1.4] - 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.4. No code changes.

## [0.1.3] - 2026-12-08

Docs only, no code changed. README.md and DOCUMENTATION.md examples now use
the facade import paths (`rupirate::period::`), with the import-path note
flipped and the facade recommendation line added. The direct install snippets
now say 0.1.3.

All notable changes to `rupirate-period` will be documented in this file.

## [0.1.2] - 2026-12-08

- Docs only, no code changed. DOCUMENTATION.md now shows the facade-first
  install instructions (facade recommended, direct install kept as the
  alternative) with the import-path note. The direct install snippets now
  say 0.1.2.

## [0.1.1] - 2026-12-08

- Docs only, no code changed. README now shows the facade install
  instructions (`cargo add rupirate --features period`). The direct install
  snippets now say 0.1.1.

## [0.1.0] - 2026-12-08

- Initial release: full Spatie `spatie/period` parity build. `Period` with year, month, day, hour, minute, and second precision and four boundary styles; overlap, touch, contains, equals, and start/end comparisons; intersect, union, gap, subtract, symmetric difference, and renew; `PeriodCollection` with overlap-all, subtract, gaps, union, intersect, boundaries, map, filter, and reduce; iteration at precision, length, calendar duration parts, RFC 3339 parsing and display, and text visualization.
