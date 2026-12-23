# rupirate-opening-hours

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Building a Schedule](#building-a-schedule)
  - [Weekday methods](#weekday-methods)
  - [Split days](#split-days)
  - [Replacing a day](#replacing-a-day)
- [Times and Ranges](#times-and-ranges)
  - [The Time type](#the-time-type)
  - [TimeRange](#timerange)
  - [Overlapping ranges](#overlapping-ranges)
- [Checking If You Are Open](#checking-if-you-are-open)
- [Exceptions](#exceptions)
  - [Single dates](#single-dates)
  - [Recurring dates](#recurring-dates)
  - [Date ranges](#date-ranges)
  - [Precedence](#precedence)
  - [Listing exceptions](#listing-exceptions)
- [Filters](#filters)
- [Overnight Hours](#overnight-hours)
- [Next and Previous Open and Close](#next-and-previous-open-and-close)
  - [Search options](#search-options)
  - [Search horizon](#search-horizon)
- [The Current Open Range](#the-current-open-range)
- [Open and Closed Time Differences](#open-and-closed-time-differences)
- [Week and Day Views](#week-and-day-views)
- [Timezones](#timezones)
  - [Daylight saving](#daylight-saving)
- [JSON Definitions](#json-definitions)
  - [Merging overlapping ranges](#merging-overlapping-ranges)
- [Structured Data](#structured-data)
  - [Import](#import)
  - [Export](#export)
- [Metadata](#metadata)
- [Holidays](#holidays)
- [Always Open and Always Closed](#always-open-and-always-closed)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [OpeningHours](#openinghours)
  - [Builder](#builder)
  - [Time and TimeRange](#time-and-timerange)
- [Limitations](#limitations)
  - [Behaviour Notes](#behaviour-notes)
- [License](#license)

## Introduction

`rupirate-opening-hours` answers questions about a business schedule: is it open now, when does it open next, how much open time falls between two dates. The core types are `OpeningHours`, `OpeningHoursForDay`, `TimeRange`, and `Time`, in `src/schedule.rs` and `src/time.rs`.

The running example is Harbor Diner, a diner with split weekday hours, late nights on Friday and Saturday, and a Christmas closure. You build it once and reuse it through the guide.

```rust
use chrono::Weekday;
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .weekdays(
        &[Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu],
        &["07:00-12:00", "13:00-21:00"],
    )
    .unwrap()
    .day(Weekday::Fri, &["07:00-12:00", "13:00-02:00"])
    .unwrap()
    .saturday("08:00-02:00")
    .unwrap()
    .sunday("08:00-18:00")
    .unwrap()
    .overflow(true)
    .build();
```

The diner opens at 07:00 on weekdays, closes for lunch from 12:00 to 13:00, and serves until 21:00. Friday and Saturday nights run past midnight in the overnight section below. You add the Christmas closure in [Exceptions](#exceptions).

Examples use the facade paths (`rupirate::opening_hours::`). If you installed the crate directly, swap the prefix for `rupirate_opening_hours::` and every example works unchanged.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["opening_hours"] }
```

```bash
# Or with cargo:
cargo add rupirate --features opening_hours
```

Examples use the facade paths (`rupirate::opening_hours::`). If you installed the crate directly, use `rupirate_opening_hours::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-opening-hours = "0.3.0"
```

The crate needs no service provider, no config file, and no database. It depends on `chrono`, `chrono-tz`, `serde_json`, and `thiserror`. The optional `holidays` feature adds `rupirate-holidays`; see [Holidays](#holidays).

## Getting Started

You build a schedule with `OpeningHours::builder()`, then query it with naive local datetimes.

```rust
use chrono::{NaiveDate, NaiveTime};
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .monday("09:00-12:00").unwrap()
    .tuesday("09:00-17:00").unwrap()
    .build();

let monday_10am = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
    .and_time(NaiveTime::from_hms_opt(10, 0, 0).unwrap());
assert!(hours.is_open_at(monday_10am));
```

The query returns `true` because Monday 10:00 falls inside `09:00-12:00`. A range start is inclusive and its end is exclusive, so 12:00 itself is closed. Every builder method that parses a string returns a `Result`; a bad range is an `OpeningHoursError`, never a panic.

## Building a Schedule

The builder lives in `src/builder.rs` as `OpeningHoursBuilder`. You start it with `OpeningHours::builder()` and finish it with `.build()`. Days you never set are closed.

### Weekday methods

```rust
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .monday("09:00-12:00").unwrap()
    .tuesday("09:00-17:00").unwrap()
    .wednesday("09:00-17:00").unwrap()
    .thursday("09:00-17:00").unwrap()
    .friday("09:00-17:00").unwrap()
    .saturday("10:00-14:00").unwrap()
    .sunday("10:00-14:00").unwrap()
    .build();
```

Each weekday method takes one range string. The methods return `Result`, so you handle a bad range with `?` or `unwrap()` in a test. Sunday is set here, so the diner is open on Sundays in this example.

### Split days

```rust
use chrono::Weekday;
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .day(Weekday::Mon, &["07:00-12:00", "13:00-21:00"])
    .unwrap()
    .build();
```

You pass several ranges to `day()` for a split day. The diner is closed from 12:00 to 13:00. You can also set the same ranges for several weekdays at once with `weekdays()`.

```rust
use chrono::Weekday;
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .weekdays(
        &[Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri],
        &["09:00-17:00"],
    )
    .unwrap()
    .build();
```

The five weekdays share `09:00-17:00`. `day()` also accepts typed ranges through `day_ranges()` when you already have `TimeRange` values.

### Replacing a day

```rust
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .monday("09:00-12:00").unwrap()
    .monday("10:00-14:00").unwrap()
    .build();

assert_eq!(hours.ranges_for_day(chrono::Weekday::Mon).len(), 1);
```

Calling a weekday method twice replaces the first ranges. The final Monday is `10:00-14:00` only. This is the builder only; the JSON factory in [JSON definitions](#json-definitions) rejects duplicate weekday definitions instead.

## Times and Ranges

`Time` and `TimeRange` live in `src/time.rs`. You rarely construct them by hand, but they are the values the query methods return.

### The Time type

```rust
use rupirate::opening_hours::Time;

let nine = Time::parse("09:00").unwrap();
assert_eq!(nine.hours(), 9);
assert_eq!(nine.minutes(), 0);
assert_eq!(nine.to_string(), "09:00");
assert_eq!(Time::END_OF_DAY.to_string(), "24:00");
```

`Time` is a minute-precision wall time from `00:00` to `24:00`. `24:00` means midnight at the end of the day, so a range may close at `24:00`. Seconds are not kept: a `NaiveTime` converts with its seconds truncated. `Time::parse` accepts a one- or two-digit hour and a two-digit minute (`"9:05"`); signs, single-digit minutes, and inner whitespace are errors. `Time::from_hms(24, 1)` returns `None`, and `24:00` has no `NaiveTime` form, so `to_naive_time()` returns `None` for it.

### TimeRange

```rust
use rupirate::opening_hours::TimeRange;

let range = TimeRange::parse("09:00-17:00").unwrap();
assert_eq!(range.duration_minutes(), 480);
assert!(!range.overflows_next_day());

let night = TimeRange::parse("22:00-02:00").unwrap();
assert!(night.overflows_next_day());
assert_eq!(night.duration_minutes(), 240);
```

A range start is inclusive and its end is exclusive. A range whose end is not after its start crosses midnight: `22:00-02:00` covers 22:00-24:00 on its day and 00:00-02:00 on the next day. `00:00-00:00` is a full-day range, and `00:00-24:00` is the canonical way to write one. `TimeRange::from_midnight()` builds `00:00-24:00`. A range may not start at `24:00`, so `TimeRange::parse("24:00-02:00")` errors.

### Overlapping ranges

```rust
use chrono::Weekday;
use rupirate::opening_hours::{OpeningHours, OpeningHoursError};

let err = OpeningHours::builder()
    .day(Weekday::Mon, &["09:00-12:00", "11:00-13:00"])
    .unwrap_err();
assert!(matches!(err, OpeningHoursError::OverlappingRanges(_)));
```

Ranges on one day must not overlap, and the builder rejects them. Ranges that only touch do not overlap: `09:00-12:00` and `12:00-13:00` are fine, because ends are exclusive. You merge overlapping ranges instead with `merge_overlapping_ranges(true)` on the builder or `create_and_merge_overlapping_ranges` on a JSON definition; see [Merging overlapping ranges](#merging-overlapping-ranges).

## Checking If You Are Open

The query methods live on `OpeningHours` in `src/schedule.rs`. They take naive datetimes in the business timezone, or `DateTime<Tz>` values through the `*_tz` methods in [Timezones](#timezones).

```rust
use chrono::{NaiveDate, NaiveTime};
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .monday("09:00-12:00").unwrap()
    .tuesday("09:00-17:00").unwrap()
    .build();

let at = |h: u32, m: u32| {
    NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
        .and_time(NaiveTime::from_hms_opt(h, m, 0).unwrap())
};
assert!(hours.is_open_at(at(10, 0)));
assert!(!hours.is_open_at(at(12, 0)));
assert!(hours.is_closed_at(at(8, 0)));
```

`is_open_at` checks the time against the day's ranges, with exceptions and filters applied. `is_closed_at` is its inverse. `is_open()` and `is_closed()` check right now in the system's local timezone.

You check whole days with `is_open_on`, which takes a weekday name, a full date, or a recurring month/day date.

```rust
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .monday("09:00-12:00").unwrap()
    .build();

assert!(hours.is_open_on("monday").unwrap());
assert!(hours.is_open_on("Monday").unwrap());
assert!(hours.is_open_on("2026-12-07").unwrap());
assert!(hours.is_open_on("12-07").unwrap());
assert!(hours.is_closed_on("sunday").unwrap());
```

A weekday name checks the regular schedule. A full date checks exceptions too. A `MM-DD` date uses the current year. An unknown name or date returns an error. `for_date_time` returns the ranges covering an instant, including yesterday's overnight ranges.

```rust
use chrono::{NaiveDate, NaiveTime};
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .overflow(true)
    .friday("22:00-02:00").unwrap()
    .build();

let saturday_1am = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap()
    .and_time(NaiveTime::from_hms_opt(1, 0, 0).unwrap());
assert_eq!(hours.for_date_time(saturday_1am).len(), 1);
```

Saturday 01:00 is covered by Friday's overnight range, so one range comes back. The list is empty when the business is closed.

## Exceptions

Exceptions live in `src/builder.rs` and on `OpeningHours` in `src/schedule.rs`. An exception replaces the weekly schedule on its dates. An empty range list closes the date.

### Single dates

```rust
use chrono::NaiveDate;
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .monday("09:00-17:00").unwrap()
    .close_on(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap()).unwrap()
    .exception(
        NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(),
        &["09:00-12:00"],
    )
    .unwrap()
    .build();
```

Christmas Day 2026 is closed, and Christmas Eve has morning hours only. `exception()` takes ranges; `close_on()` closes the date. You can also pass a typed day with `exception_day()`. Defining the same date twice is a `DuplicateDefinition` error.

### Recurring dates

```rust
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .monday("09:00-17:00").unwrap()
    .close_on_recurring(1, 1).unwrap()
    .recurring_exception(12, 25, &["10:00-14:00"]).unwrap()
    .build();
```

New Year's Day is closed every year, and Christmas has special hours every year. February 29 is allowed: it applies in leap years only. An invalid month or day, such as February 30, is an error. `close_on_recurring()` closes the date every year.

### Date ranges

```rust
use chrono::NaiveDate;
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .monday("09:00-17:00").unwrap()
    .exception_range(
        NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(),
        NaiveDate::from_ymd_opt(2026, 12, 26).unwrap(),
        &[],
    )
    .unwrap()
    .recurring_exception_range((12, 24), (12, 26), &[])
    .unwrap()
    .build();
```

The diner closes from Christmas Eve through Boxing Day in 2026, and every Christmas after that through the recurring range. A range covers both endpoints. Full-date ranges must not be reversed and must span at most 366 days. Recurring ranges must not be reversed either: you split a year-end holiday such as December 30 to January 2 into two ranges.

### Precedence

```rust
use chrono::NaiveDate;
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .monday("09:00-17:00").unwrap()
    .recurring_exception(12, 7, &["10:00-11:00"]).unwrap()
    .close_on(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()).unwrap()
    .build();

let monday_1030 = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
    .and_time(chrono::NaiveTime::from_hms_opt(10, 30, 0).unwrap());
assert!(!hours.is_open_at(monday_1030));
```

A full-date exception beats a recurring exception, which beats the weekly schedule. The Monday above is closed by its full-date exception even though the recurring exception would open it 10:00-11:00. Filters beat everything; see [Filters](#filters).

### Listing exceptions

```rust
use chrono::NaiveDate;
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .close_on(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap()).unwrap()
    .close_on_recurring(1, 1).unwrap()
    .build();

assert_eq!(hours.exceptions().len(), 2);
assert_eq!(
    hours.exceptional_closing_dates(),
    vec!["2026-12-25".to_string(), "01-01".to_string()]
);
```

`exceptions()` returns `(key, hours)` pairs, full dates first as `YYYY-MM-DD`, then recurring dates as `MM-DD`. Ranges given at creation are expanded into single dates. `exceptional_closing_dates()` returns only the closed keys.

## Filters

Filters live on `OpeningHours` in `src/schedule.rs` and its builder in `src/builder.rs`. A filter is a closure that takes a date and returns that date's hours, or `None` when it does not apply. The first filter returning `Some` wins, ahead of exceptions and the weekly schedule.

```rust
use chrono::NaiveDate;
use rupirate::opening_hours::{OpeningHours, OpeningHoursForDay};

let hours = OpeningHours::builder()
    .monday("09:00-17:00").unwrap()
    .filter(|date| {
        if date.month() == 12 && date.day() == 25 {
            return Some(OpeningHoursForDay::default());
        }
        None
    })
    .build();
```

Christmas is closed by the filter. `Some(OpeningHoursForDay::default())` means closed all day. Filters run on every query and are not cached, so you keep them fast. A filter must be `Send + Sync`, so the schedule itself is `Send + Sync` and can be shared between threads, for example behind an `Arc` in a web handler. You add a filter to a built schedule with `add_filter()`, and `filter_count()` tells you how many are installed. Filters cannot be serialized: `to_definition()` leaves them out.

**Warning:** A filter that returns `Some` for every date replaces the whole schedule. Return `None` for dates the filter does not cover, so the weekly schedule still applies.

## Overnight Hours

Overnight ranges live on `TimeRange` in `src/time.rs` and `OpeningHours` in `src/schedule.rs`. A range such as `22:00-02:00` starts on its day and ends on the next day. Whether the after-midnight part counts for `is_open_at` depends on the `overflow` flag.

```rust
use chrono::Weekday;
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .overflow(true)
    .day(Weekday::Fri, &["22:00-02:00"])
    .unwrap()
    .build();
```

Friday night runs until 02:00 on Saturday. With `overflow(true)`, Saturday 01:00 is open. With `overflow(false)`, the default, Saturday 01:00 is closed even though the range started on Friday. You can also split a night at midnight with `22:00-24:00` followed by `00:00-07:00` on the next day. A range ending at `24:00` closes at midnight.

**Note:** `current_open_range` reports yesterday's spill even when `overflow` is off. Only `is_open_at` (and the searches built on it) respects the flag.

## Next and Previous Open and Close

The search methods live on `OpeningHours` in `src/schedule.rs`. They return `Option<NaiveDateTime>`: `None` when nothing opens or closes inside the search horizon.

```rust
use chrono::{NaiveDate, NaiveTime};
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .monday("09:00-12:00").unwrap()
    .tuesday("09:00-17:00").unwrap()
    .build();

let monday_10am = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
    .and_time(NaiveTime::from_hms_opt(10, 0, 0).unwrap());
assert_eq!(
    hours.next_open_at(monday_10am),
    Some(NaiveDate::from_ymd_opt(2026, 12, 8).unwrap()
        .and_time(NaiveTime::from_hms_opt(9, 0, 0).unwrap()))
);
assert_eq!(
    hours.next_close_at(monday_10am),
    Some(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
        .and_time(NaiveTime::from_hms_opt(12, 0, 0).unwrap()))
);
```

`next_open_at` skips the range you are inside, so from Monday 10:00 it returns Tuesday 09:00, not Monday 10:00. `next_close_at` returns the end of the range you are in, or the close after the next opening when you are closed. An overnight range closes on the next day.

```rust
use chrono::{NaiveDate, NaiveTime};
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .monday("09:00-12:00").unwrap()
    .tuesday("09:00-17:00").unwrap()
    .build();

let tuesday_8am = NaiveDate::from_ymd_opt(2026, 12, 8).unwrap()
    .and_time(NaiveTime::from_hms_opt(8, 0, 0).unwrap());
assert_eq!(
    hours.previous_open_at(tuesday_8am),
    Some(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
        .and_time(NaiveTime::from_hms_opt(9, 0, 0).unwrap()))
);
assert_eq!(
    hours.previous_close_at(tuesday_8am),
    Some(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
        .and_time(NaiveTime::from_hms_opt(12, 0, 0).unwrap()))
);
```

`previous_open_at` and `previous_close_at` search backwards. A boundary exactly at the query time counts: `previous_close_at` at 12:00 on Monday returns 12:00.

### Search options

```rust
use chrono::{NaiveDate, NaiveTime};
use rupirate::opening_hours::{OpeningHours, SearchOptions};

let hours = OpeningHours::builder()
    .monday("09:00-12:00").unwrap()
    .build();

let from = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
    .and_time(NaiveTime::from_hms_opt(7, 0, 0).unwrap());
let capped = hours
    .next_open_at_with(
        from,
        SearchOptions {
            cap: Some(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
                .and_time(NaiveTime::from_hms_opt(8, 0, 0).unwrap())),
            search_until: None,
        },
    )
    .unwrap();
assert_eq!(
    capped,
    NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
        .and_time(NaiveTime::from_hms_opt(8, 0, 0).unwrap())
);
```

The `_with` forms take a `SearchOptions` with a `cap` and a `search_until`. When the next opening lies past the cap, the cap itself comes back instead. When the search would pass `search_until`, it fails and returns `None`. For backwards searches both act as lower bounds.

### Search horizon

The default horizon is 8 days, or 366 days when any exception is present. You change it with `set_day_limit()` on the schedule or `day_limit()` on the builder. `day_limit()` returns the effective horizon. A horizon of 0 finds nothing. Values above `OpeningHours::MAX_DAY_LIMIT` (3660 days, about ten years) are clamped, so a huge limit cannot make a search walk the calendar for effectively ever.

## The Current Open Range

`current_open_range` lives on `OpeningHours` in `src/schedule.rs`. It returns the `DateTimeRange` the business is open for at a time, or `None` when closed.

```rust
use chrono::{NaiveDate, NaiveTime};
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .overflow(true)
    .friday("22:00-02:00").unwrap()
    .build();

let friday_2330 = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()
    .and_time(NaiveTime::from_hms_opt(23, 30, 0).unwrap());
let range = hours.current_open_range(friday_2330).unwrap();
assert_eq!(
    range.start(),
    NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()
        .and_time(NaiveTime::from_hms_opt(22, 0, 0).unwrap())
);
assert_eq!(
    range.end(),
    NaiveDate::from_ymd_opt(2026, 12, 12).unwrap()
        .and_time(NaiveTime::from_hms_opt(2, 0, 0).unwrap())
);
```

The range starts on Friday 22:00 and ends on Saturday 02:00. `current_open_range_start` and `current_open_range_end` return the endpoints directly. `DateTimeRange` also has `duration()` and `contains()`.

## Open and Closed Time Differences

The `diff_*` methods live on `OpeningHours` in `src/schedule.rs`. They return signed floats: reversing the dates reverses the sign. Seconds keep subsecond precision.

```rust
use chrono::{NaiveDate, NaiveTime};
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .monday("09:00-12:00").unwrap()
    .tuesday("09:00-17:00").unwrap()
    .build();

let start = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
    .and_time(NaiveTime::from_hms_opt(8, 0, 0).unwrap());
let end = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
    .and_time(NaiveTime::from_hms_opt(13, 0, 0).unwrap());
assert_eq!(hours.diff_in_open_hours(start, end), 3.0);
assert_eq!(hours.diff_in_closed_hours(start, end), 2.0);
```

Monday 08:00 to 13:00 holds 3 open hours (09:00-12:00) and 2 closed hours. The methods are `diff_in_open_seconds`, `diff_in_open_minutes`, `diff_in_open_hours`, `diff_in_open_days`, and the matching `diff_in_closed_*` methods. Overlapping ranges, such as a spill plus a same-day range, are counted once: the methods sum the union of open intervals. With no exceptions and no filters, whole weeks inside a long span are counted arithmetically, so a span of years costs the same as a span of weeks. With exceptions or filters, every day in the span is walked, in constant extra memory.

## Week and Day Views

The view methods live on `OpeningHours` in `src/schedule.rs`. They return the schedule as data, so you can render it.

```rust
use chrono::Weekday;
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .weekdays(
        &[Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri],
        &["09:00-17:00"],
    )
    .unwrap()
    .saturday("10:00-14:00")
    .unwrap()
    .build();

let combined = hours.for_week_combined();
assert_eq!(combined.len(), 3);
assert_eq!(combined[0].0.len(), 5);
```

`for_week()` returns `(weekday, hours)` pairs, Monday first. `for_week_combined()` groups days with the same hours, in Monday-to-Sunday order. `for_week_consecutive_days()` groups only adjacent days with the same hours, so Monday and Sunday sharing hours stay in separate groups. `for_day()` returns the regular hours for a weekday, `for_day_name("monday")` does the same by name, and `for_date()` applies exceptions and filters for a date. `ranges_for_day()` returns the weekday's ranges as `TimeRange` values. `regular_closing_days()` returns the weekdays with no regular hours, and `regular_closing_days_iso()` returns their ISO numbers (1 is Monday).

## Timezones

Timezone support lives on `OpeningHours` in `src/schedule.rs` and uses `chrono-tz`. You set an IANA timezone as the business timezone, and naive times are wall times in it.

```rust
use chrono::TimeZone;
use chrono_tz::Tz;
use rupirate::opening_hours::OpeningHours;

let mut hours = OpeningHours::builder()
    .monday("09:00-17:00").unwrap()
    .build();
hours.set_timezone(Some(Tz::America__New_York));

// Monday 2026-12-07 14:00 UTC is 09:00 in New York.
let utc_14 = Tz::UTC
    .with_ymd_and_hms(2026, 12, 7, 14, 0, 0)
    .unwrap();
assert!(hours.is_open_at_tz(utc_14));
```

`set_timezone()` sets the business timezone: input `DateTime<Tz>` values convert to it before querying. `set_output_timezone()` sets the timezone results convert to; without it, results come back in the input timezone. The `*_tz` methods are `is_open_at_tz`, `is_closed_at_tz`, `next_open_at_tz`, `next_close_at_tz`, `previous_open_at_tz`, `previous_close_at_tz`, and `current_open_range_tz`. You can also set the timezones on the builder with `timezone()` and `output_timezone()`. Without a business timezone, you pass `DateTime<Tz>` values already in the schedule's timezone.

```rust
use chrono::TimeZone;
use chrono_tz::Tz;
use rupirate::opening_hours::OpeningHours;

let mut hours = OpeningHours::builder()
    .monday("09:00-17:00").unwrap()
    .build();
hours.set_timezone(Some(Tz::America__New_York));
hours.set_output_timezone(Some(Tz::UTC));

let sunday = Tz::America__New_York
    .with_ymd_and_hms(2026, 12, 6, 12, 0, 0)
    .unwrap();
let next = hours.next_open_at_tz(sunday).unwrap();
assert_eq!(next.timezone(), Tz::UTC);
```

The next opening is Monday 09:00 in New York, returned as 14:00 UTC. Fixed numeric offsets such as `-05:00` are not supported as a business timezone; use IANA names.

### Daylight saving

Daylight-saving transitions need care, and the `*_tz` methods handle them without guessing. A candidate opening that falls in a spring-forward gap is skipped, so the search returns the next real opening. An ambiguous fall-back time maps to its earliest occurrence when converting back. A closing that falls in a gap has no local form, so `next_close_at_tz` returns `None` instead of inventing a time.

```rust
use chrono::TimeZone;
use chrono_tz::Tz;
use rupirate::opening_hours::OpeningHours;

let mut hours = OpeningHours::builder()
    .sunday("02:30-04:00").unwrap()
    .day_limit(14)
    .build();
hours.set_timezone(Some(Tz::America__New_York));

// 2026-03-08 is the US spring-forward day: 02:00-03:00 does not exist.
let saturday = Tz::America__New_York
    .with_ymd_and_hms(2026, 3, 7, 12, 0, 0)
    .unwrap();
let next = hours.next_open_at_tz(saturday).unwrap();
assert_eq!(
    next,
    Tz::America__New_York
        .with_ymd_and_hms(2026, 3, 15, 2, 30, 0)
        .unwrap()
);
```

The 02:30 opening on March 8 falls in the gap, so the next opening is Sunday March 15 at 02:30.

## JSON Definitions

The JSON factory lives in `src/definition.rs`. You build a schedule from a `serde_json::Value`, usually written with `json!`. This is the portable form: the same shape also comes back from `to_definition()`.

```rust
use rupirate::opening_hours::OpeningHours;
use serde_json::json;

let hours = OpeningHours::create(json!({
    "monday": ["09:00-12:00", "13:00-18:00"],
    "exceptions": {
        "2016-12-25": [],
        "01-01": [],
        "12-25": ["09:00-12:00"]
    }
})).unwrap();
assert!(hours.is_open_on("monday").unwrap());
```

Exceptions with a full date take precedence over recurring month/day exceptions, and filters take precedence over both (filters are closures, so they are not part of a JSON definition). Day keys accept ranges: `"monday to friday"` and `"monday - wednesday"` set several weekdays at once. Duplicate definitions, including overlapping day ranges, are errors. Exception keys accept ranges too: `"12-24 to 12-26"`, `"2024-06-25 to 2024-07-01"`, and the compact form `"11-30-12-01"`. Reversed ranges are errors, and full-date ranges span at most 366 days.

```rust
use rupirate::opening_hours::OpeningHours;
use serde_json::json;

let hours = OpeningHours::create(json!({
    "monday": ["09:00-12:00", "13:00-18:00"],
    "timezone": { "input": "America/New_York", "output": "Europe/Oslo" },
    "overflow": true,
})).unwrap();
assert!(hours.overflow());
```

`"overflow"` is a boolean. `"timezone"` is an IANA name or an object with `"input"` and `"output"` names. Unknown keys are errors at every level, including inside day and range objects (only `"hours"` and `"data"` are allowed there), so a typo fails loudly instead of being ignored.

### Merging overlapping ranges

```rust
use rupirate::opening_hours::OpeningHours;
use serde_json::json;

let hours = OpeningHours::create_and_merge_overlapping_ranges(
    json!({"monday": ["08:00-11:00", "10:00-12:00"]}),
    true,
).unwrap();
assert_eq!(hours.ranges_for_day(chrono::Weekday::Mon).len(), 1);
```

Creating a schedule with overlapping daily ranges returns an error. `create_and_merge_overlapping_ranges` merges them instead. With `ignore_data` false, only ranges with equal metadata merge; ranges left overlapping because their metadata differs still error. `merge_overlapping_ranges` returns the merged definition as JSON without building a schedule. The builder form is `merge_overlapping_ranges(true)`, which merges only ranges with equal metadata.

## Structured Data

Structured-data import and export live in `src/structured_data.rs`. They read and write schema.org `OpeningHoursSpecification` values.

### Import

```rust
use rupirate::opening_hours::OpeningHours;
use serde_json::json;

let hours = OpeningHours::create_from_structured_data(json!([
    {
        "@type": "OpeningHoursSpecification",
        "opens": "08:00", "closes": "12:00",
        "dayOfWeek": ["https://schema.org/Monday", "Tuesday"]
    },
    {
        "@type": "OpeningHoursSpecification",
        "opens": "00:00", "closes": "00:00",
        "validFrom": "2023-12-25", "validThrough": "2023-12-25"
    }
])).unwrap();
```

`dayOfWeek` takes names (`"Monday"`) or schema.org URLs (`"https://schema.org/Monday"`), one or many. `validFrom` and `validThrough` turn a specification into date exceptions. `00:00-00:00` means closed all day, `23:59` as a closing time means the end of the day, and seconds in times are stripped (they must still be a real seconds value: `"08:00:99"` is an error). A present but non-string `opens`, `closes`, `validFrom`, or `validThrough` is an error, not a missing value. A weekday listed twice in one specification counts once. Overnight ranges are allowed. `create_from_structured_data_str` accepts a JSON string. A specification with both `dayOfWeek` and a validity window applies on matching weekdays inside the window. `PublicHolidays` is not supported and errors.

### Export

```rust
use rupirate::opening_hours::OpeningHours;
use serde_json::json;

let hours = OpeningHours::create_from_structured_data(json!([
    {
        "opens": "08:00", "closes": "12:00",
        "dayOfWeek": ["Monday", "Tuesday"]
    }
])).unwrap();
let exported = hours.as_structured_data();
assert_eq!(exported.as_array().unwrap().len(), 1);
```

`as_structured_data()` exports one specification per distinct set of weekday hours, plus one per full-date exception. Closed days are omitted; a closed exception date exports as `00:00-00:00`. A full-day `00:00-00:00` range exports as closing at `24:00`, so it imports back as a full day rather than a closed day. Recurring exceptions and metadata are not included.

## Metadata

Metadata lives on `TimeRange` and `OpeningHoursForDay` in `src/time.rs`. You attach any JSON value to a day or a range and read it back.

```rust
use chrono::Weekday;
use rupirate::opening_hours::OpeningHours;
use serde_json::json;

let hours = OpeningHours::builder()
    .day_with_data(Weekday::Mon, &["09:00-12:00"], json!("Typical Monday"))
    .unwrap()
    .build();
assert_eq!(
    hours.for_day(Weekday::Mon).data(),
    Some(&json!("Typical Monday"))
);
```

In JSON definitions, a day is `{"hours": [...], "data": ...}` and a range is `{"hours": "19:00-21:00", "data": ...}`. Metadata does not change any query: two days with the same hours but different metadata are different days for `for_week_combined`. Structured-data export does not include metadata.

## Holidays

The holidays integration needs the `holidays` feature, which adds a dependency on the `rupirate-holidays` crate. Through the facade, enable the `opening_hours_holidays` forwarding feature (`opening_hours` plus the crate's `holidays` feature):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["opening_hours_holidays"] }
```

Or enable it on the direct crate install:

```toml
[dependencies]
rupirate-opening-hours = { version = "0.3.0", features = ["holidays"] }
rupirate-holidays = "0.3.0"
```

Then you close on every public holiday in a calendar with `close_on_holidays()`. This example uses the direct crate paths:

```rust
use chrono::Weekday;
use rupirate_holidays::Holidays;
use rupirate_opening_hours::OpeningHours;

fn diner_with_holidays() -> OpeningHours {
    let calendar = Holidays::for_country("US", 2026).unwrap();
    OpeningHours::builder()
        .weekdays(
            &[Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri],
            &["09:00-17:00"],
        )
        .unwrap()
        .close_on_holidays(calendar)
        .build()
}
```

Christmas Day 2026 is a US federal holiday, so the diner is closed that Friday. The filter uses the date's own year, so one calendar covers any year. Holiday calendars themselves live in `rupirate-holidays`; this crate does not duplicate them. You can also wire holidays by hand with a filter, as shown in [Filters](#filters), without enabling the feature.

## Always Open and Always Closed

`is_always_open` and `is_always_closed` live on `OpeningHours` in `src/schedule.rs`. They answer whether the schedule is open around the clock or closed every day.

```rust
use chrono::Weekday;
use rupirate::opening_hours::OpeningHours;

let hours = OpeningHours::builder()
    .weekdays(
        &[
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
            Weekday::Sat,
            Weekday::Sun,
        ],
        &["00:00-24:00"],
    )
    .unwrap()
    .build();
assert!(hours.is_always_open());
```

`is_always_open` is true only when every regular and exceptional day is exactly `00:00-24:00` (or `00:00-00:00`) and no filters are installed. `is_always_closed` is true only when every day is empty and no filters are installed. An empty schedule is always closed. If an empty schedule is invalid in your domain, you use these methods to report an error.

## Configuration

| Setting | Default | How to change |
| --- | --- | --- |
| Range ends | Exclusive; starts are inclusive | Fixed |
| Overnight spill (`overflow`) | Off | `.overflow(true)` on the builder, `"overflow": true` in JSON |
| Search horizon | 8 days, or 366 days with exceptions; clamped at 3660 | `.day_limit(n)` on the builder, `set_day_limit(n)` on the schedule |
| Business timezone | None | `.timezone(tz)` on the builder, `set_timezone(Some(tz))` on the schedule |
| Output timezone | Input timezone | `.output_timezone(tz)` on the builder, `set_output_timezone(Some(tz))` on the schedule |
| Overlapping ranges | Error | `.merge_overlapping_ranges(true)` on the builder, `create_and_merge_overlapping_ranges` in JSON |
| Exception range length | At most 366 days | Fixed |

There are no environment variables. The crate reads nothing from the environment and writes nothing to disk.

## API Reference

### OpeningHours

| Method | What it does |
|---|---|
| `OpeningHours::builder()` | Start building a schedule |
| `OpeningHours::create(json)` | Build from a JSON definition |
| `OpeningHours::create_and_merge_overlapping_ranges(json, ignore_data)` | Build, merging overlapping ranges |
| `OpeningHours::create_from_structured_data(json)` | Import schema.org specifications |
| `is_open_at(at)` / `is_closed_at(at)` | Open at a naive datetime |
| `is_open()` / `is_closed()` | Open right now, system local time |
| `is_open_on(day)` / `is_closed_on(day)` | Open on a weekday name, date, or recurring date |
| `is_always_open()` / `is_always_closed()` | Around the clock, or never |
| `next_open_at(from)` / `next_close_at(from)` | The next boundary after a time |
| `previous_open_at(from)` / `previous_close_at(from)` | The previous boundary before a time |
| `next_open_at_with(from, options)` and the other `_with` forms | Search with a cap and a search bound |
| `current_open_range(from)` | The `DateTimeRange` covering a time, or `None` |
| `current_open_range_start(from)` / `current_open_range_end(from)` | Its endpoints directly |
| `for_date_time(at)` | Ranges covering an instant, overnight spill included |
| `diff_in_open_hours(start, end)` and the other `diff_*` forms | Signed open or closed time between two datetimes |
| `for_day(weekday)` / `for_day_name(name)` / `for_date(date)` | One day's hours as data |
| `for_week()` / `for_week_combined()` / `for_week_consecutive_days()` | The week as data, grouped three ways |
| `ranges_for_day(weekday)` | A weekday's ranges as `TimeRange` values |
| `exceptions()` / `exceptional_closing_dates()` | Installed exceptions and closed keys |
| `regular_closing_days()` / `regular_closing_days_iso()` | Weekdays with no regular hours |
| `is_open_at_tz(at)` and the other `*_tz` forms | The same queries with `DateTime<Tz>` values |
| `set_timezone(tz)` / `set_output_timezone(tz)` | Business and output timezones |
| `timezone()` / `output_timezone()` / `overflow()` | Read the settings back |
| `day_limit()` / `set_day_limit(n)` | The search horizon, clamped at 3660 |
| `add_filter(closure)` / `filter_count()` | Date filters that beat exceptions |
| `to_definition()` | The schedule as a JSON definition; filters are left out |
| `as_structured_data()` | Schema.org export |

### Builder

Every builder method that parses a string returns a `Result`. Finish with `build()`:

| Method | What it does |
|---|---|
| `monday(range)` through `sunday(range)` | One range for one weekday; calling twice replaces |
| `day(weekday, &[ranges])` | Several ranges for one weekday, for split days |
| `day_ranges(weekday, ranges)` | Typed `TimeRange` values for one weekday |
| `day_with_data(weekday, &[ranges], data)` | A day with JSON metadata |
| `weekdays(&[weekdays], &[ranges])` | The same ranges for several weekdays |
| `exception(date, &[ranges])` / `close_on(date)` | Special hours or a closure on one date |
| `recurring_exception(month, day, &[ranges])` / `close_on_recurring(month, day)` | The same, every year |
| `exception_range(from, to, &[ranges])` | A date range, at most 366 days |
| `recurring_exception_range(from, to, &[ranges])` | A recurring date range |
| `filter(closure)` | A date filter |
| `overflow(true)` | Count overnight spill after midnight |
| `day_limit(n)` | The search horizon |
| `timezone(tz)` / `output_timezone(tz)` | Business and output timezones |
| `merge_overlapping_ranges(true)` | Merge overlaps instead of erroring |
| `close_on_holidays(calendar)` | Close on public holidays; needs the `holidays` feature |

### Time and TimeRange

| Method | What it does |
|---|---|
| `Time::parse(text)` | A minute-precision wall time, `00:00` to `24:00` |
| `Time::from_hms(hours, minutes)` | Build one, or `None` when invalid |
| `Time::END_OF_DAY` | `24:00` |
| `hours()` / `minutes()` / `to_naive_time()` | The parts; `24:00` has no `NaiveTime` form |
| `TimeRange::parse(text)` | A range such as `09:00-17:00` or `22:00-02:00` |
| `TimeRange::from_midnight()` | The full day, `00:00-24:00` |
| `duration_minutes()` | Length in minutes, overnight included |
| `overflows_next_day()` | Whether the range crosses midnight |
| `OpeningHoursForDay::default()` | A closed day; also what a filter returns to close a date |
| `data()` | JSON metadata on a day |

Bad ranges, dates, timezones, and definitions return an `OpeningHoursError`. Nothing panics on bad input.

## Limitations

- Fixed numeric offsets such as `-05:00` are not supported as a business timezone; use IANA names such as `Europe/Brussels`.
- Recurring exceptions and filters are not included in schema.org export, and filters are not included in JSON definitions.
- With exceptions or filters installed, the `diff_*` methods walk one day at a time, so a span of years costs one iteration per day. A plain weekly schedule counts whole weeks arithmetically.
- A closing time that falls in a daylight-saving gap has no local form, so the `*_tz` close queries return `None` instead of guessing.
- Exception ranges longer than 366 days are rejected; you split longer closures into several ranges.
- `is_open()` and `is_closed()` use the system's local timezone, so they answer for the machine the code runs on, not for the business timezone unless the two match.

### Behaviour Notes

These edge cases are specified behaviour, stated plainly so you can rely on them:

- `next_open_at` skips the range you are inside. When the business is open, it returns the start of the next range, not the time you asked about.
- `next_close_at` returns the end of the range you are in, even when the next range starts exactly at that end. Adjacent ranges are not chained into one closing time.
- When two ranges cover the same instant, such as an overnight spill plus a same-day range, `next_close_at` and `current_open_range` use the latest end of the covering ranges.
- The `cap` in `SearchOptions` returns the cap itself when the next opening or closing lies past it, and `search_until` fails the search with `None`. For backwards searches both act as lower bounds.
- Structured-data import treats a specification with both `dayOfWeek` and a validity window as exceptions on matching weekdays inside the window.
- A `00:00-00:00` range parses as a full-day (24 hour) range. Only structured-data import treats `00:00-00:00` as closed all day.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-opening-hours/LICENSE).
