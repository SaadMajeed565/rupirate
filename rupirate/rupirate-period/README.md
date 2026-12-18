# rupirate-period

Date periods and intervals: overlap, contains, boundaries, subtraction, and iteration.

You build a period from two instants, choose a precision (year, month, day, hour, minute, or second) and a boundary style (which endpoints are included), then compare periods, cut them apart, merge them, or walk through them one step at a time. `Period::new` builds the usual half-open interval `[start, end)` at second precision, and `Period::make` builds any precision and boundary style.
It is inspired by Spatie `spatie/period` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.
Periods are immutable: every operation returns a new period, so a period you pass into a comparison never changes.

## Features

- Periods at year, month, day, hour, minute, or second precision, with four boundary styles.
- Overlap, touch, contains, equals, and start/end comparisons between periods and instants.
- Intersection, union, gap, subtraction, symmetric difference, and renewal.
- `PeriodCollection` with overlap-all, subtract, gaps, union, and outer boundaries.
- Iteration over every instant in a period at its precision, plus length and calendar duration parts.
- `starting_at` and `ending_at` constructors, and `with_start` / `with_end` adjustments that keep the period's style.
- Typed errors for reversed periods, timeline overflow, and bad input; nothing panics on bad input.
- Parsing and display as RFC 3339 `START..END`, and text visualization of labeled periods.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["period"] }
```

```bash
# Or with cargo:
cargo add rupirate --features period
```

Examples use the facade paths (`rupirate::period::`). If you installed the crate directly, use `rupirate_period::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-period = "0.2"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-period = { path = "../rupirate-period" }
```

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::period::Period;

let january = Period::from_date_strs("2026-01-01", "2026-01-31").unwrap();
let mid_january = Period::from_date_strs("2026-01-15", "2026-01-20").unwrap();

assert_eq!(january.length(), 31);
assert!(january.contains_period(&mid_january));
assert!(january.overlaps(&mid_january));

let free = january.subtract(&[mid_january]);
assert_eq!(free.len(), 2);

let february = january.renew().unwrap();
assert_eq!(february.length(), 31);
```

## Configuration

This crate has no environment variables, no config file, and no service provider. Behaviour that would be configuration elsewhere is fixed and documented here:

| Setting | Value |
| --- | --- |
| Timezone | UTC only; every instant is a `DateTime<Utc>` |
| Default precision | Second, when you use `Period::new` |
| Default boundaries | End excluded (`[start, end)`), when you use `Period::new` |
| Sub-second parts | Truncated when a period is reduced to its effective interval |
| Invalid periods | Only from `new_unchecked`; every method treats them conservatively |
| Cross-precision comparisons | Allowed; each period is reduced to its own effective interval first |
| Parsing | RFC 3339 or `YYYY-MM-DD`; `Display` writes `START..END` |

**Note:** `length()` counts precision units, so a second-precision period reports seconds. Use day precision or `effective_duration()` when you want a calendar length.

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-period/DOCUMENTATION.md) for the full guide.

## Limitations

- UTC only. There is no timezone-aware period type, and no daylight-saving handling is needed because every instant is UTC.
- Periods of different precisions compare without a precision-mismatch error, unlike `spatie/period`. Each period is reduced to its own effective interval first.
- `length()` counts precision units, so the number it returns depends on the period's precision.
- `Display` writes RFC 3339 timestamps, so a parsed period keeps its instants but not its original precision or boundary style.

## License

MIT
