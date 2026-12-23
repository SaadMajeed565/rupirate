# rupirate-period

[![crates.io](https://img.shields.io/crates/v/rupirate-period.svg)](https://crates.io/crates/rupirate-period)
[![downloads](https://img.shields.io/crates/d/rupirate-period.svg)](https://crates.io/crates/rupirate-period)
[![license](https://img.shields.io/crates/l/rupirate-period.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-period/LICENSE)
[![docs.rs](https://docs.rs/rupirate-period/badge.svg)](https://docs.rs/rupirate-period)

Period gives you date periods and the operations you run on them: overlap checks, containment, intersections, gaps, subtraction, and iteration. You build a period from two instants, choose a precision (year, month, day, hour, minute, or second) and a boundary style (which endpoints are included), then compare periods, cut them apart, merge them, or walk through them one step at a time. Use it wherever two date ranges meet: bookings, subscriptions, schedules, and reports. Periods are immutable, so every operation returns a new period and a period you pass into a comparison never changes.

## Features

- Periods at year, month, day, hour, minute, or second precision, with four boundary styles.
- Overlap, touch, contains, equals, and start and end comparisons between periods and instants.
- Intersection, union, gap, subtraction, symmetric difference, and renewal.
- `PeriodCollection` with overlap-all, subtract, gaps, union, outer boundaries, and covered duration.
- Iteration over every instant in a period at its precision, plus length and calendar duration parts.
- `starting_at` and `ending_at` constructors, and `with_start` and `with_end` adjustments that keep the period's style.
- Typed errors for reversed periods, timeline overflow, and bad input. Nothing panics on bad input.
- Parsing and display as RFC 3339 `START..END`, and text visualization of labeled periods.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["period"] }
```

```bash
cargo add rupirate --features period
```

Or install the crate directly:

```toml
[dependencies]
rupirate-period = "0.3.0"
```

Examples use the facade paths (`rupirate::period::`). If you installed the crate directly, use `rupirate_period::` instead.

The examples also use `chrono` directly, because every instant is a `chrono::DateTime<Utc>`. Add `chrono = "0.4"` to your own `Cargo.toml`. There is no provider to register, no migration, and no config file.

## Quick Start

January 2026 at day precision with both endpoints included, a booking inside it, and the free time around that booking:

```rust
use rupirate::period::{Period, PeriodError};

fn main() -> Result<(), PeriodError> {
    let january = Period::from_date_strs("2026-01-01", "2026-01-31")?;
    let mid_january = Period::from_date_strs("2026-01-15", "2026-01-20")?;

    assert_eq!(january.length(), 31);
    assert!(january.contains_period(&mid_january));
    assert!(january.overlaps(&mid_january));

    let free = january.subtract(&[mid_january]);
    assert_eq!(free.len(), 2);

    // The same-length period right after January: 31 more days.
    let next = january.renew()?;
    assert_eq!(next.length(), 31);

    println!("January covers {} days, in {} free pieces", january.length(), free.len());
    Ok(())
}
```

`Period::new` builds the usual half-open interval `[start, end)` at second precision, so the end instant itself is not part of the period and back-to-back bookings touch without overlapping. `Period::make` builds any precision and boundary style, rounding both endpoints down first.

**Note:** `length()` counts precision units, so a second-precision period reports seconds. Use day precision, or `effective_duration()`, when you want a calendar length.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-period/DOCUMENTATION.md) for the full guide: creating periods, precision and boundaries, comparisons, operations, collections, iteration, length and duration, parsing, visualization, errors, and the API reference.

## Limitations

- UTC only. There is no timezone-aware period type. Every instant is a `DateTime<Utc>`, so daylight-saving transitions are your application's concern before instants reach this crate.
- `length()` counts precision units, so the number it returns depends on the period's precision.
- `Display` writes RFC 3339 timestamps, so a parsed period keeps its instants but not its original precision or boundary style.
- There is no serde support. Store a period as its `Display` string or as its two endpoints, and parse it back.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-period/LICENSE).
