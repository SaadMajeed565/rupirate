# rupirate-holidays

[![crates.io](https://img.shields.io/crates/v/rupirate-holidays.svg)](https://crates.io/crates/rupirate-holidays)
[![downloads](https://img.shields.io/crates/d/rupirate-holidays.svg)](https://crates.io/crates/rupirate-holidays)
[![license](https://img.shields.io/crates/l/rupirate-holidays.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-holidays/LICENSE)
[![docs.rs](https://docs.rs/rupirate-holidays/badge.svg)](https://docs.rs/rupirate-holidays)

Holiday calendars: country and year to holiday dates, with regions, business days, and custom holidays. You build a calendar for a country and a year and ask for its holidays, whether a date is a holiday, the next holidays, or long weekends. Fixed dates come from built-in tables and moveable feasts are computed, so the crate needs no network and no database.

## Features

- 26 countries with verified holiday tables, from the US federal calendar to Japan's equinox and substitute-holiday rules.
- Regional holidays for Germany (16 states), Australia (8 states and territories), France (Alsace-Moselle and overseas), Brazil (27 states), and Great Britain (England and Wales, Scotland, and Northern Ireland).
- Holiday names in English plus verified translations for German, French, Dutch, Japanese, and Greek.
- Date queries: ranges, upcoming holidays, holiday names, long weekends, and holiday types.
- Business-day checks: is a day a business day, the next and previous business day, adding business days, and counting business days between two dates.
- Custom holidays merged into every query, for company days and other local closures.
- Serde support: a holiday serializes to a stable JSON shape and back.
- Typed errors for unknown countries, unknown regions, out-of-range years, and bad date strings: nothing panics and nothing silently substitutes.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["holidays"] }
```

```bash
# Or with cargo:
cargo add rupirate --features holidays
```

Examples use the facade paths (`rupirate::holidays::`). If you installed the crate directly, use `rupirate_holidays::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-holidays = "0.2.1"
```

There is no service provider, no migration, and no configuration file. The crate is framework-free and works in any Rust application. Dates are `chrono::NaiveDate` values, so add `chrono = "0.4"` when your code constructs dates to ask about.

## Quick Start

Build the 2026 calendar for a US team and ask it about Christmas:

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn christmas_2026() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("US", 2026)?;
    let holidays = calendar.get()?;
    assert_eq!(holidays.len(), 11);

    let christmas = holidays.iter().find(|h| h.name == "Christmas").unwrap();
    assert_eq!(christmas.date.to_string(), "2026-12-25");
    assert!(calendar.is_holiday(christmas.date)?);
    assert!(!calendar.is_business_day(christmas.date)?);
    assert_eq!(
        calendar.next_business_day(christmas.date)?.to_string(),
        "2026-12-28"
    );

    let next = calendar.get_upcoming_from(christmas.date, 2)?;
    assert_eq!(next[0].date.to_string(), "2026-12-25");
    assert_eq!(next[1].date.to_string(), "2027-01-01");
    Ok(())
}
```

Country codes are case-insensitive, and `EL` is accepted for Greece and `UK` for Great Britain. An unknown code is an error, never an empty calendar passed off as correct.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-holidays/DOCUMENTATION.md) for the full guide: date queries, regions, languages, custom holidays, business days, serialization, and the supported-country and API references.

## Limitations

- 26 countries are covered. Lunar, Hebrew, and Umm al-Qura calendars are not built yet, so China, Korea, Saudi Arabia, Israel, India, and similar countries are missing.
- Switzerland ships only its four federal holidays; cantonal regions are not built yet. Spain and Portugal ship national holidays only.
- Holiday names are translated for German, French, Dutch, Japanese, and Greek only; every other locale falls back to English.
- Holiday data follows the rules in force for the year you ask about, but it is not legal advice: check official announcements before using results for legal or payroll decisions.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-holidays/LICENSE).
