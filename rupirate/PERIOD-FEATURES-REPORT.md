# rupirate-period: features report

Upstream: Spatie `spatie/period` (PHP), verified against the live upstream
README at https://raw.githubusercontent.com/spatie/period/main/README.md
on 2026-12-08. The starting crate had one half-open `[start, end)`
interval type with 17 methods and no precision, boundaries, difference,
collection, iteration, parsing, or visualization. This report lists what
was built to reach parity.

## Period creation

| Upstream | Built |
| --- | --- |
| `Period::make(dates, precision, boundaries)` | `Period::make` (floors both endpoints down to the precision, as upstream and period-go do) |
| Manual constructor with precision and boundaries | `Period::new` (second precision, end excluded) plus `with_precision` / `with_boundaries` |
| `Period::make` with date strings | `Period::from_date_strs` (day precision, both endpoints included; `2026-01-01` to `2026-01-31` has length 31, as upstream) |
| `Period::fromString` | `Period::parse` and `FromStr` for `START..END` (RFC 3339 or `YYYY-MM-DD` per side) |
| Precision YEAR / MONTH / DAY / HOUR / MINUTE / SECOND | `Precision` enum with all six, plus floor, add-one-unit, and calendar month/year stepping |
| Boundaries EXCLUDE_NONE / START / END / ALL | `Boundaries` enum with all four |
| `starting_at` equivalent | `starting_at` (kept) and new `ending_at` |

## Comparisons

| Upstream | Built |
| --- | --- |
| `overlapsWith` | `overlaps`, plus `overlaps_with_any` |
| `touchesWith` | `touches` and `touches_or_overlaps` (kept) |
| `contains(date or period)` | `contains` (instant) and `contains_period` (kept, extended to empty-period rules) |
| `equals` | `equals` (semantic: same effective interval at the same precision) |
| `startsBefore`, `startsBeforeOrAt`, `startsAfter`, `startsAfterOrAt`, `startsAt` | All five |
| `endsBefore`, `endsBeforeOrAt`, `endsAfter`, `endsAfterOrAt`, `endsAt` | All five |
| `isStartIncluded`, `isStartExcluded`, `isEndIncluded`, `isEndExcluded` | All four |
| `start()`, `end()`, `includedStart()`, `includedEnd()` | `start`, `end`, `included_start`, `included_end`, plus `effective_start` / `effective_end` (the half-open bounds) |
| `ceilingEnd(precision)` | `ceiling_end` (saturates at the end of the timeline instead of overflowing) |
| `length()` | `length` (precision units in the effective interval) |
| `duration()` returning a PeriodDuration | `duration_parts()` returning `PeriodDuration` (years, months, days, hours, minutes, seconds); `duration()` keeps returning `chrono::Duration` for backward compatibility |
| `precision()`, `boundaries()` | Both getters |

## Operations

| Upstream | Built |
| --- | --- |
| `overlap(others)` | `overlap` (fold) and `overlap_any` (pairwise collection); `intersect` kept |
| `subtract(others)` | `subtract` (multi-piece results, ascending order) |
| `gap(period)` | `gap` (kept, now effective-interval based) |
| `diffSymmetric(other)` | `diff_symmetric` (ascending order) |
| `renew()` | `renew` (returns `Result`; error on timeline overflow; empty renews to itself) |
| `union` (collection-level in upstream; pairwise here) | `union` kept (pairwise, `None` on a gap) |

## PeriodCollection

| Upstream | Built |
| --- | --- |
| `overlapAll` | `overlap_all` |
| `subtract(Period or Collection)` | `subtract` and `subtract_collection` |
| `boundaries()` | `boundaries` |
| `gaps()` | `gaps` |
| `intersect(period)` | `intersect` |
| `union()` | `union` (merges overlapping/touching members) |
| `add`, `map`, `reduce`, `filter`, `isEmpty` | All, plus `len`, `iter`, `as_slice`, indexing, `contains`, `contains_period`, `overlaps_with`, `From<Vec<Period>>`, `FromIterator`, `Extend` |

## Iteration and visualization

| Upstream | Built |
| --- | --- |
| `IteratorAggregate` (iterate at precision) | `iter()` and `IntoIterator for &Period` (`PeriodIter`, with `size_hint`; stops instead of overflowing at the timeline end) |
| `Visualizer` | `visualize` free function and `PeriodCollection::visualize` (bar width, `LABEL []` for undisplayable periods) |

## Design decisions (the builder's defaults, not the user's)

- `Period::new` keeps the pre-existing crate's exact semantics (second
  precision, end excluded) so existing callers do not change behavior.
- Every comparison reduces each period to its effective half-open
  interval first: the start rounded down to the precision (moved one
  unit inward when excluded), the end rounded down (moved one unit
  outward when included).
- Unlike upstream, periods of different precisions can be compared: each
  period is reduced to its own effective interval first, and there is no
  precision-mismatch error. Documented in README, DOCUMENTATION.md, and
  the completion report.
- `make` floors both endpoints down to the precision, matching upstream
  and period-go.
- Instants compare at whole-second resolution at the finest precision;
  sub-second parts are truncated in the effective interval.
- `Display` writes RFC 3339 `START..END` (the old format was chrono's
  default `2026-01-01 00:00:00 UTC`, which did not round-trip). Parsing
  keeps instants but not precision or boundary style.
- `equals` is semantic (same effective interval, same precision) and
  differs from derived `PartialEq` (raw stored fields).
- Effectively empty periods overlap and touch nothing. An empty period is
  contained only when its instant lies strictly inside, or when both
  periods are the same empty instant.
- Results keep the receiver's precision and boundaries when that style
  can represent the result; near the timeline edges they fall back to a
  plain half-open period with the same effective interval.
- `InvalidFormat` echoes at most the first 100 characters of the input.
- No new dependencies were added (`chrono` and `thiserror` only).

## Deliberately not built

- Serde support. Upstream has none either, so this is not a gap.
- Timezone-aware periods. The crate is UTC only (`DateTime<Utc>`
  throughout); upstream accepts any `DateTime`, but a Rust port that
  took timezones would need an IANA database dependency for no
  calendar benefit, since UTC has no daylight-saving transitions.
- A precision-mismatch error. Deliberate deviation, documented above.
- A Laravel provider, config, or migrations. The crate is a
  framework-agnostic utility; there is no framework surface to wire.
- Carbon compatibility. A PHP-only concept with no Rust equivalent.
- `duration()` returning a `PeriodDuration` object. The existing method
  returns `chrono::Duration`; changing its return type would break
  existing callers, so `duration_parts()` is the equivalent.
