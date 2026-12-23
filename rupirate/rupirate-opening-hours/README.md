# rupirate-opening-hours

[![crates.io](https://img.shields.io/crates/v/rupirate-opening-hours.svg)](https://crates.io/crates/rupirate-opening-hours)
[![downloads](https://img.shields.io/crates/d/rupirate-opening-hours.svg)](https://crates.io/crates/rupirate-opening-hours)
[![license](https://img.shields.io/crates/l/rupirate-opening-hours.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-opening-hours/LICENSE)
[![docs.rs](https://docs.rs/rupirate-opening-hours/badge.svg)](https://docs.rs/rupirate-opening-hours)

Business opening-hours logic for Laravel Rust: is it open now, when does it open next. You describe a weekly schedule with one or more time ranges per day, add exceptions for holidays and special hours, and ask whether the business is open at a time, when it next opens or closes, or how much open time falls between two dates. Ranges may cross midnight, times may use IANA timezones, and schedules import and export schema.org structured data.

## Features

- Weekly schedules with split days, overnight ranges, and `24:00` end-of-day times.
- Exceptions for single dates, recurring month/day dates, and date ranges, with filters that decide any date's hours.
- Next and previous open/close searches, the current open range, and open/closed time differences.
- IANA timezone support for inputs and outputs, with daylight-saving gaps and fall-back hours handled.
- JSON definitions (`OpeningHours::create`) and schema.org `OpeningHoursSpecification` import and export.
- JSON metadata on days and ranges, overlap validation, and optional merging of overlapping ranges.
- Optional `holidays` feature that closes on public holidays from `rupirate-holidays` (through the facade: the `opening_hours_holidays` forwarding feature).
- Typed errors for bad ranges, dates, timezones, and definitions: nothing panics on bad input.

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

## Quick Start

No service provider, config file, or database is needed. Build a schedule and query it:

```rust
use chrono::{NaiveDate, NaiveTime};
use rupirate::opening_hours::OpeningHours;

fn diner_hours() -> OpeningHours {
    OpeningHours::builder()
        .monday("07:00-12:00").unwrap()
        .tuesday("07:00-12:00").unwrap()
        .saturday("08:00-14:00").unwrap()
        .close_on(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap()).unwrap()
        .build()
}

fn monday_morning() {
    let hours = diner_hours();
    let monday_10am = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
        .and_time(NaiveTime::from_hms_opt(10, 0, 0).unwrap());
    assert!(hours.is_open_at(monday_10am));
    assert_eq!(
        hours.next_close_at(monday_10am),
        Some(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
            .and_time(NaiveTime::from_hms_opt(12, 0, 0).unwrap()))
    );
}
```

## Configuration

This crate has no environment variables, no config file, and no service provider. Behaviour that would be configuration elsewhere is fixed and documented here:

| Setting | Value |
| --- | --- |
| Range ends | Exclusive; range starts are inclusive |
| Overnight spill | Off by default; enable with `.overflow(true)` |
| Search horizon | 8 days, or 366 days when any exception is present; change with `.day_limit(n)`, clamped at 3660 |
| Timezone | None by default; naive times are wall times in the business timezone |
| Overlapping ranges | An error, unless merging is enabled |
| Exception ranges | At most 366 days; reversed ranges are an error |

**Note:** `next_open_at` skips the range you are inside, so when the business is open it returns the start of the next range, not the time you asked about.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-opening-hours/DOCUMENTATION.md) for the full guide: exceptions, filters, overnight hours, timezones, JSON definitions, structured data, holidays, and the configuration and API references.

## Limitations

- Fixed numeric offsets such as `-05:00` are not supported as a business timezone; use IANA names such as `Europe/Brussels`.
- Recurring exceptions and filters are not included in schema.org export, and filters are not included in JSON definitions.
- With exceptions or filters installed, the `diff_*` methods walk one day at a time; a plain weekly schedule counts whole weeks arithmetically.
- A closing time that falls in a daylight-saving gap has no local form, so the `*_tz` close queries return `None` instead of guessing.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-opening-hours/LICENSE).
