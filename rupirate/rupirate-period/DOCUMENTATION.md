# rupirate-period

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Creating Periods](#creating-periods)
  - [Rounding Down](#rounding-down)
  - [Date Strings](#date-strings)
- [Precision and Boundaries](#precision-and-boundaries)
  - [Precision](#precision)
  - [Boundaries](#boundaries)
  - [The Effective Interval](#the-effective-interval)
- [Comparing Periods](#comparing-periods)
  - [Overlap and Touch](#overlap-and-touch)
  - [Contains](#contains)
  - [Start and End Comparisons](#start-and-end-comparisons)
  - [Equality](#equality)
- [Operations on Two Periods](#operations-on-two-periods)
  - [Intersection and Union](#intersection-and-union)
  - [Gap](#gap)
  - [Subtraction](#subtraction)
  - [Symmetric Difference](#symmetric-difference)
  - [Renewal](#renewal)
- [PeriodCollection](#periodcollection)
  - [Overlap All](#overlap-all)
  - [Subtracting From a Collection](#subtracting-from-a-collection)
  - [Boundaries and Gaps](#boundaries-and-gaps)
  - [Union and Intersect](#union-and-intersect)
  - [Map, Filter, Reduce](#map-filter-reduce)
- [Iterating a Period](#iterating-a-period)
- [Length and Duration](#length-and-duration)
- [Parsing and Display](#parsing-and-display)
- [Visualizing Periods](#visualizing-periods)
- [Errors](#errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-period` gives you date periods and the operations you run on them: overlap checks, containment, intersections, gaps, subtraction, and iteration. You use it wherever two date ranges meet, for example bookings, subscriptions, schedules, and reports.

The package has three ideas you use everywhere:

- A `Period` is an interval between two UTC instants, with a precision and a boundary style.
- Every comparison first reduces a period to its effective half-open interval, so precision and boundaries change results in one predictable place.
- Periods are immutable. Every operation returns a new period or collection.

The running example in this guide is Fern Cottage, a holiday cottage. You track its January 2026 bookings as half-open periods, so a checkout day is free for the next guest.

```rust
use chrono::{TimeZone, Utc};
use rupirate::period::Period;

fn dt(y: i32, m: u32, d: u32) -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(y, m, d, 0, 0, 0).unwrap()
}

let booking_a = Period::new(dt(2026, 1, 10), dt(2026, 1, 15)).unwrap();
let booking_b = Period::new(dt(2026, 1, 15), dt(2026, 1, 20)).unwrap();
let booking_c = Period::new(dt(2026, 1, 25), dt(2026, 1, 28)).unwrap();

assert!(!booking_a.overlaps(&booking_b));
assert!(booking_a.touches(&booking_b));
```

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["period"] }
```

```bash
cargo add rupirate --features period
```

Or install the crate directly:

```toml
[dependencies]
rupirate-period = "0.2.1"
```

Examples use the facade paths (`rupirate::period::`). If you installed the crate directly, use `rupirate_period::` instead.

The examples also use `chrono` directly, because every instant is a `chrono::DateTime<Utc>`. Add it to your own `Cargo.toml`:

```toml
[dependencies]
chrono = "0.4"
```

There is no provider to register, no migration, and no config file.

## Getting Started

You create a period from a start and an end, then ask it questions. `Period::new` builds the usual half-open interval `[start, end)` at second precision, so the end instant itself is not part of the period.

```rust
use chrono::{TimeZone, Utc};
use rupirate::period::Period;

let january = Period::new(
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
    Utc.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap(),
).unwrap();

assert!(january.contains(Utc.with_ymd_and_hms(2026, 1, 31, 0, 0, 0).unwrap()));
assert!(!january.contains(Utc.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap()));
```

The end of one booking is the start of the next, and the two do not overlap. That is the convention the rest of this guide uses.

## Creating Periods

The constructors live in `src/period.rs`. `Period::new` takes a start and an end and returns an error when the end is before the start. An empty period, where start and end are equal, is allowed.

```rust
use chrono::{Duration, TimeZone, Utc};
use rupirate::period::Period;

let start = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
let ten_days = Period::starting_at(start, Duration::days(10)).unwrap();
assert_eq!(ten_days.end(), Utc.with_ymd_and_hms(2026, 1, 11, 0, 0, 0).unwrap());

let ending = Period::ending_at(Utc.with_ymd_and_hms(2026, 1, 11, 0, 0, 0).unwrap(), Duration::days(10)).unwrap();
assert_eq!(ending.start(), start);
```

`starting_at` rejects a negative duration, and both constructors reject a duration that overflows the timeline. `Period::new_unchecked` skips validation for trusted inputs, and every method treats an unchecked inverted period conservatively: comparisons return `false` and operations return `None` or an empty collection.

You adjust an existing period with `with_start` and `with_end`. Both return an error when the result would be reversed, and both keep the period's precision and boundaries.

```rust
let moved = ten_days.with_start(Utc.with_ymd_and_hms(2026, 1, 2, 0, 0, 0).unwrap()).unwrap();
assert_eq!(moved.duration(), Duration::days(9));
```

### Rounding Down

`Period::make` builds a period with an explicit precision and boundary style, and it rounds both endpoints down to the precision first. A day-precision period made from `2026-01-01 10:30` starts at `2026-01-01 00:00`.

```rust
use chrono::{TimeZone, Utc};
use rupirate::period::{Boundaries, Period, Precision};

let start = Utc.with_ymd_and_hms(2026, 1, 1, 10, 30, 0).unwrap();
let end = Utc.with_ymd_and_hms(2026, 1, 3, 15, 0, 0).unwrap();
let p = Period::make(start, end, Precision::Day, Boundaries::ExcludeEnd).unwrap();
assert_eq!(p.start(), Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap());
assert_eq!(p.length(), 2);
```

### Date Strings

`Period::from_date_strs` builds a period from date strings. Each side accepts `YYYY-MM-DD` (midnight UTC) or an RFC 3339 timestamp. The result uses day precision with both endpoints included.

```rust
use rupirate::period::Period;

let january = Period::from_date_strs("2026-01-01", "2026-01-31").unwrap();
assert_eq!(january.length(), 31);
assert!(january.contains(chrono::DateTime::from_timestamp(1767225600, 0).unwrap()));
```

The last assertion holds because 1767225600 is 2026-01-01 00:00:00 UTC, the first included day.

## Precision and Boundaries

Precision and boundaries live in `src/precision.rs` and `src/boundaries.rs`. Together they decide what a period covers.

### Precision

`Precision` has six values, coarsest to finest: `Year`, `Month`, `Day`, `Hour`, `Minute`, `Second`. Precision decides how instants are rounded before any comparison, the step of the period iterator, and the unit of `length()`.

```rust
use chrono::{TimeZone, Utc};
use rupirate::period::{Period, Precision};

let month = Period::make(
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
    Utc.with_ymd_and_hms(2026, 4, 1, 0, 0, 0).unwrap(),
    Precision::Month,
    rupirate::period::Boundaries::ExcludeEnd,
).unwrap();
assert_eq!(month.length(), 3);
```

You change a period's precision with `with_precision`. The raw endpoints do not move, but the effective interval can change because rounding is re-applied at the new precision.

### Boundaries

`Boundaries` has four values: `ExcludeNone` (`[start, end]`), `ExcludeStart` (`(start, end]`), `ExcludeEnd` (`[start, end)`), and `ExcludeAll` (`(start, end)`). `Period::new` uses `ExcludeEnd`, the usual half-open interval.

```rust
use chrono::{TimeZone, Utc};
use rupirate::period::{Boundaries, Period, Precision};

let a = Period::from_date_strs("2026-01-01", "2026-02-01").unwrap();
let b = Period::from_date_strs("2026-02-01", "2026-02-28").unwrap();
assert!(a.overlaps(&b));
```

The two periods share 1 February, so with included boundaries they overlap. With `ExcludeEnd` on both they would only touch. You change a period's boundaries with `with_boundaries`, and you ask about them with `is_start_included`, `is_start_excluded`, `is_end_included`, and `is_end_excluded`.

### The Effective Interval

Every comparison in this crate reduces a period to its effective half-open interval first. The effective start is the start rounded down to the precision, moved one precision unit inward when the start is excluded. The effective end is the end rounded down to the precision, moved one precision unit outward when the end is included.

```rust
use chrono::{TimeZone, Utc};
use rupirate::period::{Boundaries, Period, Precision};

let p = Period::make(
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
    Utc.with_ymd_and_hms(2026, 1, 31, 0, 0, 0).unwrap(),
    Precision::Day,
    Boundaries::ExcludeStart,
).unwrap();
assert_eq!(p.effective_start(), Utc.with_ymd_and_hms(2026, 1, 2, 0, 0, 0).unwrap());
assert_eq!(p.effective_end(), Utc.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap());
assert_eq!(p.included_start(), Utc.with_ymd_and_hms(2026, 1, 2, 0, 0, 0).unwrap());
assert_eq!(p.included_end(), Utc.with_ymd_and_hms(2026, 1, 31, 0, 0, 0).unwrap());
```

`effective_start` and `effective_end` give you the half-open bounds. `included_start` is the first covered instant and `included_end` is the last covered instant, one precision unit before the effective end. `ceiling_end` rounds the end up to a given precision instead: an end of `10:30:45` ceilings to `11:00` at hour precision.

Instants are compared at whole-second resolution at the finest precision. Sub-second parts are truncated when a period is reduced to its effective interval, so a period starting at `00:00:00.5` effectively starts at `00:00:00`.

## Comparing Periods

The comparison methods live in `src/period.rs`. They all use the effective intervals, and they all return `false` for an invalid period.

### Overlap and Touch

`overlaps` is true when the two periods share an instant. Back-to-back periods do not overlap. `touches` is true when one period ends exactly where the other starts, without overlapping. `touches_or_overlaps` covers both cases, and `overlaps_with_any` checks a list.

```rust
assert!(!booking_a.overlaps(&booking_b));
assert!(booking_a.touches(&booking_b));
assert!(booking_a.touches_or_overlaps(&booking_b));
assert!(booking_a.overlaps_with_any(&[booking_b, Period::new(dt(2026, 1, 12), dt(2026, 1, 13)).unwrap()]));
```

Effectively empty periods overlap and touch nothing, even at an instant inside another period.

### Contains

`contains` checks one instant, rounding it down to the period's precision first. At day precision, any time on an included day is contained. `contains_period` checks a whole period.

```rust
assert!(booking_a.contains(Utc.with_ymd_and_hms(2026, 1, 12, 0, 0, 0).unwrap()));
assert!(!booking_a.contains(Utc.with_ymd_and_hms(2026, 1, 15, 0, 0, 0).unwrap()));

let january = Period::from_date_strs("2026-01-01", "2026-01-31").unwrap();
assert!(january.contains_period(&booking_a));
assert!(!booking_a.contains_period(&january));
```

An effectively empty period is contained when its instant lies strictly inside the other period, or when both periods are the same empty instant.

### Start and End Comparisons

Ten methods compare a period's included endpoints with a date, which is rounded down to the period's precision first: `starts_before`, `starts_before_or_at`, `starts_after`, `starts_after_or_at`, `starts_at`, and the matching `ends_*` methods.

```rust
assert!(booking_a.starts_before(Utc.with_ymd_and_hms(2026, 1, 11, 0, 0, 0).unwrap()));
assert!(booking_a.starts_at(Utc.with_ymd_and_hms(2026, 1, 10, 0, 0, 0).unwrap()));
assert!(booking_a.ends_before(Utc.with_ymd_and_hms(2026, 1, 15, 0, 0, 0).unwrap()));
```

The `ends_*` methods compare the last included instant. At second precision that is a single second (`14 January 23:59:59` for a period ending at `15 January 00:00:00`), so `ends_at` with a midnight date is false at second precision and true at day precision.

### Equality

`equals` is semantic equality: two periods are equal when they cover the same instants at the same precision. Two periods with different boundary styles but the same effective interval are equal.

```rust
use chrono::{TimeZone, Utc};
use rupirate::period::{Boundaries, Period, Precision};

let a = Period::make(
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
    Utc.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap(),
    Precision::Day,
    Boundaries::ExcludeEnd,
).unwrap();
let b = Period::make(
    Utc.with_ymd_and_hms(2025, 12, 31, 0, 0, 0).unwrap(),
    Utc.with_ymd_and_hms(2026, 1, 31, 0, 0, 0).unwrap(),
    Precision::Day,
    Boundaries::ExcludeStart,
).unwrap();
assert!(a.equals(&b));
assert_ne!(a, b);
```

The derived `PartialEq` compares the raw stored fields instead, so it says the two periods above are different. Use `equals` when you mean "covers the same time".

## Operations on Two Periods

The operations live in `src/period.rs`. Results keep the receiver's precision and boundaries when that style can represent the result. Near the edges of the timeline the result falls back to a plain half-open period with the same effective interval.

### Intersection and Union

`intersect` returns the shared part, or `None` when the periods do not overlap. `overlap` folds the intersection over a list, and `overlap_any` returns each pairwise intersection as a collection. `union` returns the smallest period covering both, or `None` when a gap separates them.

```rust
let shared = booking_a.intersect(&Period::new(dt(2026, 1, 12), dt(2026, 1, 18)).unwrap()).unwrap();
assert_eq!(shared.start(), dt(2026, 1, 12));
assert_eq!(shared.end(), dt(2026, 1, 15));

let joined = booking_a.union(&booking_b).unwrap();
assert_eq!(joined.start(), dt(2026, 1, 10));
assert_eq!(joined.end(), dt(2026, 1, 20));
assert!(booking_a.union(&booking_c).is_none());
```

### Gap

`gap` returns the period between two disjoint periods, or `None` when they overlap or touch. The gap runs from the end of the earlier period to the start of the later one.

```rust
let gap = booking_b.gap(&booking_c).unwrap();
assert_eq!(gap.start(), dt(2026, 1, 20));
assert_eq!(gap.end(), dt(2026, 1, 25));
assert!(booking_a.gap(&booking_b).is_none());
```

### Subtraction

`subtract` returns the parts of a period that no other period covers, in ascending order, as a `PeriodCollection`. Invalid periods and periods that cover nothing are ignored.

```rust
let january = Period::from_date_strs("2026-01-01", "2026-01-31").unwrap();
let free = january.subtract(&[booking_a, booking_b, booking_c]);
assert_eq!(free.len(), 3);
assert_eq!(free[0].included_start(), dt(2026, 1, 1));
assert_eq!(free[0].included_end(), dt(2026, 1, 9));
```

Subtracting everything leaves an empty collection. Subtracting the same period twice changes nothing the second time.

### Symmetric Difference

`diff_symmetric` returns the parts covered by exactly one of the two periods, in ascending order: this period minus the other, plus the other minus this period.

```rust
let a = Period::new(dt(2026, 1, 1), dt(2026, 1, 20)).unwrap();
let b = Period::new(dt(2026, 1, 10), dt(2026, 1, 30)).unwrap();
let diff = a.diff_symmetric(&b);
assert_eq!(diff.len(), 2);
assert_eq!(diff[0].end(), dt(2026, 1, 10));
assert_eq!(diff[1].start(), dt(2026, 1, 20));
```

Identical periods have an empty symmetric difference, and disjoint periods have both periods in it.

### Renewal

`renew` returns a new period with the same effective length that happens right after this one: it starts at this period's effective end and lasts as long as this period's effective interval.

```rust
let renewed = booking_a.renew().unwrap();
assert_eq!(renewed.start(), dt(2026, 1, 15));
assert_eq!(renewed.end(), dt(2026, 1, 20));
assert_eq!(renewed.duration(), booking_a.duration());
```

Renewing returns an error when the renewed period would overflow the timeline. Renewing an effectively empty period returns a copy of it, because zero length has no "after".

## PeriodCollection

`PeriodCollection` lives in `src/collection.rs`. It groups periods and runs set operations over the whole group. Operations never mutate the collection: they return a new one. Iteration order is insertion order, and set operations sort by effective start internally.

```rust
use rupirate::period::PeriodCollection;

let mut bookings = PeriodCollection::new();
bookings.add(booking_a);
bookings.add(booking_b);
bookings.add(booking_c);
assert_eq!(bookings.len(), 3);
assert!(bookings.contains(dt(2026, 1, 12)));
assert!(!bookings.contains(dt(2026, 1, 22)));
assert!(bookings.overlaps_with(&Period::new(dt(2026, 1, 19), dt(2026, 1, 21)).unwrap()));
```

You can also build a collection from a vector with `PeriodCollection::from_periods`, index into it with `bookings[0]`, and iterate it with a `for` loop. Invalid periods and periods that cover no instant are ignored by every operation below.

### Overlap All

`overlap_all` returns the instant common to every period in the collection, as a collection holding one period, or an empty collection when the periods share no instant.

```rust
let all = PeriodCollection::from_periods(vec![
    Period::new(dt(2026, 1, 1), dt(2026, 2, 1)).unwrap(),
    Period::new(dt(2026, 1, 10), dt(2026, 3, 1)).unwrap(),
    Period::new(dt(2026, 1, 15), dt(2026, 1, 25)).unwrap(),
]);
let common = all.overlap_all();
assert_eq!(common.len(), 1);
assert_eq!(common[0].start(), dt(2026, 1, 15));
assert_eq!(common[0].end(), dt(2026, 1, 25));
```

### Subtracting From a Collection

`subtract` removes every period in a list from every member. `subtract_collection` removes every period in another collection instead.

```rust
let cut = Period::new(dt(2026, 1, 15), dt(2026, 1, 26)).unwrap();
let rest = bookings.subtract(&[cut]);
assert_eq!(rest.len(), 2);
assert_eq!(rest[0].end(), dt(2026, 1, 15));
assert_eq!(rest[1].start(), dt(2026, 1, 26));
```

### Boundaries and Gaps

`boundaries` returns the smallest period covering every member, or `None` for an empty collection. `gaps` returns the gaps between the members in ascending order, merging overlapping or touching members into runs first.

```rust
let bounds = bookings.boundaries().unwrap();
assert_eq!(bounds.start(), dt(2026, 1, 10));
assert_eq!(bounds.end(), dt(2026, 1, 28));

let gaps = bookings.gaps();
assert_eq!(gaps.len(), 1);
assert_eq!(gaps[0].start(), dt(2026, 1, 20));
assert_eq!(gaps[0].end(), dt(2026, 1, 25));
```

### Union and Intersect

`union` merges all members into the smallest set of periods that covers the same instants: overlapping or touching members are joined, and the result is in ascending order. `intersect` keeps only the part of each member that overlaps a given period.

```rust
let merged = bookings.union();
assert_eq!(merged.len(), 2);
assert_eq!(merged[0].start(), dt(2026, 1, 10));
assert_eq!(merged[0].end(), dt(2026, 1, 20));

let hit = bookings.intersect(&Period::new(dt(2026, 1, 12), dt(2026, 1, 26)).unwrap());
assert_eq!(hit.len(), 3);
```

### Map, Filter, Reduce

`map`, `filter`, and `reduce` work like the iterator methods of the same names. `map` applies a function to every period, `filter` keeps the periods that pass a test, and `reduce` folds the periods into one value from an initial value.

```rust
let long_stays = bookings.filter(|p| p.effective_duration() >= chrono::Duration::days(5));
assert_eq!(long_stays.len(), 2);

let total_days = bookings.reduce(0, |acc, p| acc + p.effective_duration().num_days());
assert_eq!(total_days, 13);
```

## Iterating a Period

`iter` yields every instant in the period at its precision, starting at the included start. You can also use the period in a `for` loop. A day-precision period from 1 January to 31 January with both endpoints included yields 31 dates.

```rust
let january = Period::from_date_strs("2026-01-01", "2026-01-05").unwrap();
let days: Vec<_> = january.iter().collect();
assert_eq!(days.len(), 5);
assert_eq!(days[0], dt(2026, 1, 1));
assert_eq!(days[4], dt(2026, 1, 5));

let months: Vec<_> = Period::make(
    dt(2026, 1, 1),
    dt(2026, 4, 1),
    Precision::Month,
    Boundaries::ExcludeEnd,
)
.unwrap()
.iter()
.collect();
assert_eq!(months.len(), 3);
```

Month and year steps are calendar steps: adding one month to 31 January gives 28 February (or 29 in a leap year). The iterator stops instead of overflowing at the end of the timeline. Iterating a long period at a fine precision yields many items, so prefer `length()` when you only need the count.

## Length and Duration

`length` counts the precision units the effective interval spans. A day-precision period from 1 January to 31 January with both endpoints included has length 31. An effectively empty period has length 0, and so does an invalid period.

```rust
let january = Period::from_date_strs("2026-01-01", "2026-01-31").unwrap();
assert_eq!(january.length(), 31);
assert_eq!(booking_a.length(), 5 * 24 * 3600);
```

The second assertion holds because `booking_a` uses second precision, so its length counts seconds. Use `effective_duration` for a calendar length that does not depend on precision, and `duration` for the raw `end - start`.

**Note:** `length()` counts precision units, not days. A second-precision period reports seconds. When you want days, build the period at day precision or divide `effective_duration()`.

`duration_parts` splits the effective length into calendar units: whole years, months, and days, then hours, minutes, and seconds. The fields always add back up to the effective interval.

```rust
let p = Period::from_date_strs("2026-01-31", "2026-03-29").unwrap();
let parts = p.duration_parts();
assert_eq!(parts.months, 1);
assert_eq!(parts.days, 30);
assert_eq!(format!("{parts}"), "1mo 30d");
```

`Period::shift(duration)` moves a period by a duration, keeping its precision and boundaries, and `PeriodCollection::covered_duration()` totals the union of a collection's members without double-counting overlaps. `is_empty` is true when the raw start equals the raw end. `is_effectively_empty` is true when the period covers no instant at its precision and boundaries, for example a single day with both endpoints excluded.

## Parsing and Display

`Display` writes `START..END` in RFC 3339, and `Period::parse` (or `str::parse`) reads it back. Each side also accepts a bare `YYYY-MM-DD` date at midnight UTC.

```rust
let original = Period::new(dt(2026, 1, 1), dt(2026, 2, 1)).unwrap();
let stored = original.to_string();
assert_eq!(stored, "2026-01-01T00:00:00+00:00..2026-02-01T00:00:00+00:00");
let loaded: Period = stored.parse().unwrap();
assert_eq!(loaded, original);

let bare = Period::parse("2026-01-01..2026-02-01").unwrap();
assert_eq!(bare, original);
```

A parsed period uses second precision with the end excluded. It keeps its instants but not the original precision or boundary style. An offset timestamp such as `2026-01-01T01:00:00+01:00` parses to the same UTC instant as `2026-01-01T00:00:00+00:00`.

## Visualizing Periods

`visualize` renders labeled periods as text bars. Each period becomes one line: a label, then a bar of `=` characters positioned inside brackets, scaled to the overall span of the displayable periods. `PeriodCollection::visualize` does the same with position labels (`0`, `1`, ...).

```rust
let out = rupirate::period::visualize(
    &[
        ("A", &Period::from_date_strs("2026-01-01", "2026-01-31").unwrap()),
        ("B", &Period::from_date_strs("2026-02-10", "2026-02-20").unwrap()),
    ],
    27,
);
assert_eq!(out.lines().count(), 2);
assert!(out.lines().next().unwrap().starts_with("A ["));
```

The `width` argument is the bar width in characters, clamped to `1..=10_000`. Control characters in labels are replaced with spaces, so a label cannot break the one-line-per-period shape. Periods that are invalid or cover no instant render as `LABEL []` and do not affect the scale. An empty input renders an empty string.

## Errors

Errors live in `src/error.rs`. `PeriodError` is `#[non_exhaustive]`, so match it with a wildcard arm. It has three variants:

| Variant | Meaning |
| --- | --- |
| `EndBeforeStart { start, end }` | The end instant is before the start instant |
| `Overflow { start }` | The requested period would run past the representable timeline |
| `InvalidFormat { input }` | The input could not be parsed as a period |

```rust
let err = Period::new(dt(2026, 2, 1), dt(2026, 1, 1)).unwrap_err();
assert!(err.to_string().contains("before start"));

let parse_err = Period::parse("not a period").unwrap_err();
assert!(parse_err.to_string().contains("invalid period format"));
```

**Warning:** `Period::new_unchecked` builds a period without validation. Only use it for inputs you have already validated. Every method treats an inverted unchecked period conservatively, but the period itself stays invalid: `is_valid()` returns `false` and `duration()` returns a negative value.

The `InvalidFormat` error echoes at most the first 100 characters of the input, so a hostile multi-kilobyte string cannot bloat the error.

## Configuration

This crate has no environment variables, no config file, and no service provider. Behaviour that would be configuration elsewhere is fixed:

| Setting | Value |
| --- | --- |
| Timezone | UTC only; every instant is a `DateTime<Utc>` |
| Default precision | Second, when you use `Period::new` |
| Default boundaries | End excluded (`[start, end)`), when you use `Period::new` |
| Sub-second parts | Truncated when a period is reduced to its effective interval |
| Invalid periods | Only from `new_unchecked`; every method treats them conservatively |
| Cross-precision comparisons | Allowed; each period is reduced to its own effective interval first |
| Parsing | RFC 3339 or `YYYY-MM-DD`; `Display` writes `START..END` |
| Display | RFC 3339 `START..END`; precision and boundary style are not stored |

## API Reference

### Creating and adjusting

| Method | Effect |
|---|---|
| `Period::new(start, end)` | Half-open `[start, end)` at second precision. |
| `Period::make(start, end, precision, boundaries)` | Any precision and boundary style. Endpoints round down first. |
| `Period::from_date_strs(start, end)` | Day precision, both endpoints included, from `YYYY-MM-DD` or RFC 3339 strings. |
| `Period::parse(input)` / `str::parse` | Parse `START..END`. Second precision, end excluded. |
| `Period::starting_at(start, duration)` / `Period::ending_at(end, duration)` | Build from one endpoint and a duration. |
| `Period::new_unchecked(start, end)` | Skip validation. For inputs you have already validated. |
| `with_start(start)` / `with_end(end)` | Move one endpoint, keeping precision and boundaries. |
| `with_precision(precision)` / `with_boundaries(boundaries)` | Change the style. The raw endpoints do not move. |
| `shift(duration)` / `renew()` | Move the period, or build the same-length period right after it. |

### Reading a period

| Method | Returns |
|---|---|
| `start()` / `end()` | The raw endpoints. |
| `precision()` / `boundaries()` | The period's style. |
| `effective_start()` / `effective_end()` | The half-open bounds every comparison uses. |
| `included_start()` / `included_end()` | The first and last covered instants. |
| `is_start_included()` and friends | Whether each endpoint is included. |
| `length()` | Precision units spanned. Seconds at second precision, days at day precision. |
| `duration()` / `effective_duration()` | Raw `end - start`, and the effective interval's length. |
| `duration_parts()` | Calendar decomposition: years, months, days, hours, minutes, seconds. |
| `is_empty()` / `is_effectively_empty()` / `is_valid()` | Raw emptiness, covered-nothing emptiness, and validity. |
| `iter()` | Every covered instant at the period's precision. |

### Comparing and combining

| Method | Returns |
|---|---|
| `overlaps(other)` / `touches(other)` / `touches_or_overlaps(other)` | Whether the periods share an instant, meet exactly, or either. |
| `contains(instant)` / `contains_period(other)` | Containment of an instant or a whole period. |
| `equals(other)` | Semantic equality: same covered instants at the same precision. |
| `starts_before(date)` and the other `starts_*` / `ends_*` methods | Endpoint comparisons against a date. |
| `intersect(other)` / `overlap(&[others])` / `overlap_any(&[others])` | The shared part, folded over a list, or each pairwise share. |
| `union(other)` / `gap(other)` | The covering period, or the period between two disjoint periods. `None` when neither applies. |
| `subtract(&[others])` / `diff_symmetric(other)` | The uncovered parts, or the parts covered by exactly one period. |

### PeriodCollection

| Method | Returns |
|---|---|
| `PeriodCollection::new()` / `from_periods(vec)` / `add(period)` | Build a collection. |
| `len()` / `is_empty()` / `get(index)` / `iter()` / `as_slice()` / `into_periods()` | Read the members. Indexing and `for` loops work too. |
| `contains(instant)` / `contains_period(other)` / `overlaps_with(other)` | Whether any member covers or overlaps. |
| `overlap_all()` | The instant common to every member, or an empty collection. |
| `subtract(&[periods])` / `subtract_collection(other)` | Remove periods from every member. |
| `boundaries()` / `gaps()` / `union()` / `intersect(period)` | Outer bounds, gaps between members, merged members, and the parts overlapping a period. |
| `covered_duration()` | Total covered time, without double-counting overlaps. |
| `map(f)` / `filter(f)` / `reduce(init, f)` | Transform, select, and fold. |
| `visualize(width)` | Text bars with position labels. |

`Precision` is `Year`, `Month`, `Day`, `Hour`, `Minute`, or `Second`. `Boundaries` is `ExcludeNone`, `ExcludeStart`, `ExcludeEnd`, or `ExcludeAll`. The free function `visualize(&[(label, &period)], width)` renders labeled periods as text bars.

## Limitations

- UTC only. There is no timezone-aware period type, and no daylight-saving handling is needed because every instant is UTC.
- Periods of different precisions compare without a precision-mismatch error. Each period is reduced to its own effective interval first. Containment between periods of different precisions works the same way.
- `length()` counts precision units, so the number it returns depends on the period's precision. A second-precision period reports seconds.
- `Display` writes RFC 3339 timestamps, so a parsed period keeps its instants but not its original precision or boundary style.
- There is no serde support. Store a period as its `Display` string or as its two endpoints, and parse it back.
- `duration()` returns the raw `end - start` as a `chrono::Duration`. Use `duration_parts()` for the calendar decomposition into years, months, days, hours, minutes, and seconds.
- Iteration yields every instant at the period's precision. A second-precision period over a year yields about 31 million items, so check `length()` first when the span is large.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-period/LICENSE).
