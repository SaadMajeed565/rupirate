# rupirate-holidays

Holiday calendars: country and year to holiday dates, with regions, business days, and custom holidays.

You build a calendar for a country and a year and ask for its holidays, whether a date is a holiday, the next holidays, or long weekends.
Fixed dates come from built-in tables and moveable feasts are computed, so the crate needs no network and no database.
It is inspired by Spatie `spatie/holidays` for Laravel PHP and its Rust port, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- 26 countries with verified holiday tables, from the US federal calendar to Japan's equinox and substitute-holiday rules.
- Regional holidays for Germany (16 states), Australia (8 states and territories), France (Alsace-Moselle and overseas), Brazil (27 states), and Great Britain (Scotland and Northern Ireland).
- Holiday names in English plus verified translations for German, French, Dutch, Japanese, and Greek.
- Date queries: ranges, upcoming holidays, holiday names, long weekends, and holiday types.
- Business-day checks: is a day a business day, the next business day, adding business days, and counting business days between two dates.
- Custom holidays merged into every query, for company days and other local closures.
- Serde support: a holiday serializes to the upstream JSON shape.
- Typed errors for unknown countries, unknown regions, out-of-range years, and bad date strings: nothing panics and nothing silently substitutes.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["holidays"] }
```

```bash
# Or with cargo:
cargo add rupirate --features holidays
```

Examples use the facade paths (`rupirate::holidays::`). If you installed the crate directly, use `rupirate_holidays::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-holidays = "0.1.5"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-holidays = { path = "../rupirate-holidays" }
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::holidays::Holidays;

let us_2026 = Holidays::for_country("US", 2026)?.get()?;
assert!(us_2026.iter().any(|h| h.name == "Christmas"));

let christmas = us_2026.iter().find(|h| h.name == "Christmas").unwrap();
assert_eq!(christmas.date.to_string(), "2026-12-25");

let calendar = Holidays::for_country("US", 2026)?;
assert!(calendar.is_holiday(christmas.date)?);
assert!(!calendar.is_business_day(christmas.date)?);
assert_eq!(
    calendar.next_business_day(christmas.date)?.to_string(),
    "2026-12-28"
);

let next = calendar.get_upcoming_from(christmas.date, 2)?;
assert_eq!(next[0].date.to_string(), "2026-12-25");
assert_eq!(next[1].date.to_string(), "2027-01-01");
```

## Configuration

This crate has no environment variables, no config file, and no service provider. Behaviour that would be configuration elsewhere is fixed and documented here:

| Setting | Value |
| --- | --- |
| Supported years | 1..=9999; anything else is an error |
| Default locale | The country's own when one exists, otherwise English |
| Region codes | Case-sensitive, exactly as listed by `regions()` |
| Unknown country or year | An error, never an empty calendar passed off as correct |
| Holiday data | Built-in tables plus computed feasts; no network calls |

**Note:** country codes are case-insensitive, and `EL` is accepted for Greece and `UK` for Great Britain.

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-holidays/DOCUMENTATION.md) for the full guide.

## Limitations

- 26 of upstream's roughly 100 countries are covered; lunar, Hebrew, and Umm al-Qura calendars (China, Korea, Saudi Arabia, Israel, India, and others) are not built yet.
- Switzerland ships only its four federal holidays; cantonal regions are not built yet.
- Holiday names are translated for German, French, Dutch, Japanese, and Greek only; every other locale falls back to English.
- Holiday data follows the rules in force for the year you ask about, but it is not legal advice: check official announcements before using results for legal or payroll decisions.

## License

MIT
