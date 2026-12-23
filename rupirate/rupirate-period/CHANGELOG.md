# Changelog

## 0.3.0 — 2026-12-23

- Re-released in step with the ecosystem security-hardening wave and minor-line move. This package needed no code change in the audit; extreme-input regression tests now pin that its period arithmetic does not panic at the representable date bounds.

## 0.2.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## [0.2.0] - 2026-12-15

- `PeriodDuration` and `PeriodIter` moved to their own modules (`src/duration.rs`, `src/iter.rs`); public paths are unchanged. `PeriodIter` now implements `FusedIterator`.
- Breaking: `PeriodError` is now `#[non_exhaustive]`; match it with a wildcard arm.
- Timeline overflow is its own error, `PeriodError::Overflow`, instead of a misleading `EndBeforeStart` with equal endpoints. `starting_at`, `ending_at`, and `renew` return it when the result would leave the representable timeline.
- `Precision::add_units` no longer panics or wraps on hostile counts: negative counts and counts that overflow the duration/month arithmetic return `None`.
- `visualize` clamps its width to `1..=10_000` and replaces control characters in labels with spaces, so a hostile width cannot force a huge allocation and a label cannot break the one-line-per-period shape or inject terminal escapes.
- `Period::subtract` merges its cutters before sweeping, so many cutters cost linearithmic time instead of pieces-times-cutters.
- Added `Period::shift`, `PeriodCollection::covered_duration` (union length, no double-counting), `get`, and `into_periods`, plus `as_str` / `Display` / `FromStr` for `Precision` and `Boundaries`.
- `DOCUMENTATION.md` now ships in the published crate (it was missing from the Cargo `include` list), the README documentation link no longer has a doubled `rupirate/` path segment, and the install snippets say 0.2.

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
