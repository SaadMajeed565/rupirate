# rupirate-holidays

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Getting holidays for a country](#getting-holidays-for-a-country)
  - [The current year](#the-current-year)
  - [The infallible list](#the-infallible-list)
  - [Supported years](#supported-years)
- [Checking a date](#checking-a-date)
- [Getting holidays between two dates](#getting-holidays-between-two-dates)
  - [String endpoints](#string-endpoints)
- [Getting upcoming holidays](#getting-upcoming-holidays)
- [Getting long weekends](#getting-long-weekends)
- [Getting holidays by type](#getting-holidays-by-type)
- [Regional holidays](#regional-holidays)
  - [Regional codes](#regional-codes)
  - [Great Britain](#great-britain)
  - [Germany](#germany)
  - [Australia](#australia)
  - [France](#france)
  - [Brazil](#brazil)
- [Holiday names in other languages](#holiday-names-in-other-languages)
- [Custom holidays](#custom-holidays)
- [Business days](#business-days)
- [Serializing holidays](#serializing-holidays)
- [Checking support](#checking-support)
  - [Supported countries](#supported-countries)
- [Errors](#errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Holidays](#holidays)
  - [Holiday Values](#holiday-values)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use `rupirate-holidays` when your application needs to know which days are public holidays. You build a calendar for a country and a year, then you ask it questions. Fixed dates come from built-in tables in `src/countries.rs`. Moveable feasts (Easter and its dependents, Orthodox Easter for Greece, the Japanese equinoxes) are computed in `src/easter.rs` and the country tables, so no external data or network is needed.

The pieces you work with are short:

- A `Holidays` calendar in `src/calendar.rs`, built for one country and one year, then configured with the consuming builders `region`, `locale`, and `with_custom_holiday`.
- A `Holiday` value in `src/holiday.rs`, with a name, a date, a type, and an optional region.
- A `HolidayType`: national, regional, observed, religious, or bank.
- A `HolidaysError`, for unknown countries, unknown regions, out-of-range years, and bad date strings.

This guide uses one example throughout: you run a rota for a US team through 2026. You build the calendar once and reuse it for every question, and you add a company day in December. Regional and language sections visit the German, British, and Australian calendars where those features live.

Examples use the facade paths (`rupirate::holidays::`). If you installed the crate directly, swap the prefix for `rupirate_holidays::` and every example works unchanged.

## Installation

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["holidays"] }
```

```bash
# Or with cargo:
cargo add rupirate --features holidays
```

Examples use the facade paths (`rupirate::holidays::`). If you installed the crate directly, use `rupirate_holidays::` instead.

```toml
[dependencies]
rupirate-holidays = "0.3.0"
```

The crate needs no network, no database, and no service provider, and there is nothing to migrate. You depend on it from any Rust application. Dates are `chrono::NaiveDate` values, so add `chrono = "0.4"` when your code constructs dates to ask about, as several examples below do.

## Getting Started

Build a calendar with `Holidays::for_country` and read its holidays with `get`:

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn rota_2026() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("US", 2026)?;
    assert_eq!(calendar.country(), "US");
    assert_eq!(calendar.year(), 2026);
    let holidays = calendar.get()?;
    assert_eq!(holidays.len(), 11);
    assert!(holidays.iter().any(|h| h.name == "Christmas"));
    Ok(())
}
```

You get a `Vec<Holiday>` sorted by date. Each holiday carries its name, its date, its type, and its region when it is regional.

## Getting Holidays for a Country

`src/calendar.rs` holds the calendar API. You pass an ISO 3166-1 alpha-2 code, case-insensitively.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_1() -> Result<(), HolidaysError> {
    let holidays = Holidays::for_country("US", 2026)?.get()?;
    let christmas = holidays.iter().find(|h| h.name == "Christmas").unwrap();
    assert_eq!(christmas.date.to_string(), "2026-12-25");
    Ok(())
}
```

You get an error for an unknown code, never an empty list passed off as correct. `EL` is accepted for Greece and `UK` for Great Britain.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_2() -> () {
    assert!(Holidays::for_country("ZZ", 2026).is_err());
    assert!(Holidays::for_country("el", 2026).is_ok());
}
```

### The Current Year

You build a calendar for the current year with `for_current_year`. Today and the current year use the system's local timezone.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_3() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_current_year("US")?;
    let holidays = calendar.get()?;
    Ok(())
}
```

### The Infallible List

You use `Holidays::list` when you want no error handling. Unknown codes and out-of-range years return an empty list, with English names, no region, and no custom holidays.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_4() -> () {
    let holidays = Holidays::list("US", 2026);
    assert_eq!(holidays.len(), 11);
    assert!(Holidays::list("ZZ", 2026).is_empty());
}
```

### Supported Years

Years run from 1 to 9999. Anything else is an `UnsupportedYear` error, in the constructor and in every query that takes a year.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_5() -> () {
    assert!(Holidays::for_country("US", 0).is_err());
    assert!(Holidays::for_country("US", 10000).is_err());
}
```

## Checking a Date

`src/calendar.rs` holds the date checks. You ask whether a date is a holiday, what its name is, and whether today is one. When several holidays share a date, `get_name` returns the first and `get_names` returns all of them.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_6() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("US", 2026)?;
    let christmas = chrono::NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
    assert!(calendar.is_holiday(christmas)?);
    assert_eq!(
        calendar.get_name(christmas)?.as_deref(),
        Some("Christmas")
    );
    assert!(!calendar.is_holiday(christmas - chrono::Duration::days(1))?);
    assert_eq!(calendar.get_name(christmas - chrono::Duration::days(1))?, None);
    Ok(())
}
```

The date's own year is used, independently of the year you built the calendar for. You can ask a 2026 calendar about New Year's Day 2027.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_7() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("US", 2026)?;
    let new_year_2027 = chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
    assert!(calendar.is_holiday(new_year_2027)?);
    Ok(())
}
```

You check today with `is_today_holiday`. It uses the system's local timezone.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_8() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_current_year("US")?;
    let today_is_holiday = calendar.is_today_holiday()?;
    Ok(())
}
```

## Getting Holidays Between Two Dates

`src/calendar.rs` holds the range queries. You pass two dates and you get every holiday between them, inclusive.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_9() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("US", 2026)?;
    let from = chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
    let to = chrono::NaiveDate::from_ymd_opt(2026, 7, 31).unwrap();
    let summer = calendar.get_in_range(from, to)?;
    assert_eq!(summer.len(), 2);
    Ok(())
}
```

The endpoints are swappable, and a range can cross years independently of the year you built the calendar for.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_10() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("US", 2026)?;
    let from = chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
    let to = chrono::NaiveDate::from_ymd_opt(2026, 7, 31).unwrap();
    let summer = calendar.get_in_range(from, to)?;
    let swapped = calendar.get_in_range(to, from)?;
    assert_eq!(summer, swapped);
    let cross = calendar.get_in_range(
        chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(),
        chrono::NaiveDate::from_ymd_opt(2027, 1, 5).unwrap(),
    )?;
    assert_eq!(cross.len(), 2);
    Ok(())
}
```

### String Endpoints

You pass ISO strings instead of dates with `get_in_range_str`. A year, a year-month, or a full date all work.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_11() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("US", 2026)?;
    assert_eq!(calendar.get_in_range_str("2026", "2026")?.len(), 11);
    assert_eq!(calendar.get_in_range_str("2026-06", "2026-06")?.len(), 1);
    assert_eq!(
        calendar.get_in_range_str("2026-12-25", "2026-12-25")?.len(),
        1
    );
    Ok(())
}
```

A partial start expands to the first day of the period. A partial end expands to the last day. The expansion happens before reversed endpoints are swapped, so `"2026-06"` to `"2026-01"` covers 31 January to 1 June.

**Warning:** The strings must be strict ISO shapes: `YYYY`, `YYYY-MM`, or `YYYY-MM-DD`. `2024-1` and `2024/01` are errors, and so are impossible dates such as `2024-02-30`.

## Getting Upcoming Holidays

`src/calendar.rs` holds the upcoming queries. You ask for the next few holidays from today, or from a date you choose.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_12() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("US", 2026)?;
    let next = calendar.get_upcoming_from(
        chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(),
        3,
    )?;
    assert_eq!(next[0].date.to_string(), "2026-12-25");
    assert_eq!(next[1].date.to_string(), "2027-01-01");
    assert_eq!(next[2].date.to_string(), "2027-01-18");
    Ok(())
}
```

Today counts when today is a holiday. A count of zero returns an empty vector. Queries can cross years, and they stop at year 9999 with an error when they cannot collect enough holidays.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_13() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_current_year("US")?;
    let from_today = calendar.get_upcoming(3)?;
    assert_eq!(from_today.len(), 3);
    Ok(())
}
```

## Getting Long Weekends

`src/calendar.rs` holds the long-weekend query. You pass a minimum number of days, and you get groups of at least two holidays close enough together to form a long weekend.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_14() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("DE", 2026)?;
    let weekends = calendar.get_long_weekends(4)?;
    assert_eq!(weekends.len(), 1);
    assert_eq!(weekends[0].start_date.to_string(), "2026-04-03");
    assert_eq!(weekends[0].end_date.to_string(), "2026-04-06");
    assert_eq!(weekends[0].day_count, 4);
    Ok(())
}
```

Successive holidays separated by no more than the minimum are grouped. Only groups whose inclusive span meets the minimum are kept. A group holds its holidays in date order.

**Note:** This groups holidays only. It does not calculate which weekends or working days require time off.

## Getting Holidays by Type

`src/calendar.rs` holds the type filter. Holiday types are national, regional, observed, religious, and bank.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_15() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("DE", 2026)?
        .region("DE-BW")?;
    let regional = calendar.get_by_type(rupirate::holidays::HolidayType::Regional)?;
    assert_eq!(regional.len(), 3);
    let national = calendar.get_by_type(rupirate::holidays::HolidayType::National)?;
    assert_eq!(national.len(), 9);
    Ok(())
}
```

Substitute or Mondayised observances are typed national (Great Britain, New Zealand, South Africa), except Japan, whose extra days are observed. Regional tables use regional, except France, whose regional days are typed national. The `region` field is set on every region-specific holiday either way.

## Regional Holidays

`src/countries.rs` holds the country tables and their regions. You restrict a calendar to a region with the consuming `region` builder.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_16() -> Result<(), HolidaysError> {
    let bavaria = Holidays::for_country("DE", 2026)?
        .locale("en")
        .region("DE-BY")?;
    let holidays = bavaria.get()?;
    assert!(holidays.iter().any(|h| h.name == "Epiphany"));
    Ok(())
}
```

### Regional Codes

Region codes are case-sensitive, exactly as listed. Australia uses lowercase codes. You discover them with `regions()`.

| Country | Regions |
| --- | --- |
| Germany | `DE-BW`, `DE-BY`, `DE-BE`, `DE-BB`, `DE-HB`, `DE-HH`, `DE-HE`, `DE-MV`, `DE-NI`, `DE-NW`, `DE-RP`, `DE-SL`, `DE-SN`, `DE-ST`, `DE-SH`, `DE-TH` |
| Australia | `act`, `nsw`, `nt`, `qld`, `sa`, `tas`, `vic`, `wa` |
| France | `FR-57`, `FR-67`, `FR-68`, `FR-971`, `FR-MF`, `FR-972`, `FR-973`, `FR-974`, `FR-976`, `FR-BL` |
| Brazil | `BR-AC` through `BR-TO` (27 states) |
| Great Britain | `GB-ENG`, `GB-SCT`, `GB-NIR`, `GB-WLS` |

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_17() -> Result<(), HolidaysError> {
    let regions = Holidays::for_country("DE", 2026)?.regions();
    assert_eq!(regions.len(), 16);
    Ok(())
}
```

An unknown region for a country that has regions is an error. A country without a regional calendar ignores a supplied region.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_18() -> Result<(), HolidaysError> {
    assert!(Holidays::for_country("DE", 2026)?.region("DE-XX").is_err());
    assert!(Holidays::for_country("AU", 2026)?.region("ACT").is_err());
    let us = Holidays::for_country("US", 2026)?.region("US-CA")?;
    assert_eq!(us.get()?.len(), 11);
    Ok(())
}
```

### Great Britain

Great Britain defaults to England and Wales. Scotland adds 2nd January and St Andrew's Day, uses the first Monday of August for its summer bank holiday, and has no Easter Monday. Northern Ireland adds St Patrick's Day and the Battle of the Boyne.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_19() -> Result<(), HolidaysError> {
    let scotland = Holidays::for_country("GB", 2026)?.region("GB-SCT")?;
    let holidays = scotland.get()?;
    assert!(holidays.iter().any(|h| h.name == "St Andrew's Day"));
    assert!(!holidays.iter().any(|h| h.name == "Easter Monday"));
    Ok(())
}
```

Substitute days carry a `(substitute day)` suffix. Christmas Day on a Saturday moves to Monday, and on a Sunday it moves to Tuesday, so it never collides with Boxing Day.

### Germany

German Unity Day was 17 June from 1954 to 1990 and is 3 October since. Reformation Day was a one-off national holiday in 2017, and the Day of Repentance and Prayer was national from 1990 to 1994.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_20() -> Result<(), HolidaysError> {
    let de_1990 = Holidays::for_country("DE", 1990)?.locale("en").get()?;
    assert!(de_1990.iter().any(|h| h.name == "German Unity Day"
        && h.date.to_string() == "1990-06-17"));
    Ok(())
}
```

### Australia

The sovereign's birthday is King's Birthday from 2023, or from 2022 in Western Australia, and Queen's Birthday before that. Western Australia keeps it on the last Monday of September. Queensland keeps it on the first Monday of October, and the Northern Territory does not observe it at all.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_21() -> Result<(), HolidaysError> {
    let wa = Holidays::for_country("AU", 2026)?.region("wa")?;
    let holidays = wa.get()?;
    assert!(holidays.iter().any(|h| h.name == "King's Birthday"
        && h.date.to_string() == "2026-09-28"));
    Ok(())
}
```

Reconciliation Day in the ACT falls on the Monday on or after 27 May. Victoria adds the Friday before the AFL Grand Final and Melbourne Cup.

### France

Alsace-Moselle (FR-57, FR-67, FR-68) keeps Good Friday and St Stephen's Day. The overseas departments mark the abolition of slavery on their own dates.

### Brazil

Each state adds its own holidays. Two states in the list, Minas Gerais (`BR-MG`) and Mato Grosso (`BR-MT`), have no extra holidays.

## Holiday Names in Other Languages

`src/i18n.rs` holds the translation tables. Names ship in English, and five locales have verified translations: German, French, Dutch, Japanese, and Greek.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_22() -> Result<(), HolidaysError> {
    let berlin = Holidays::for_country("DE", 2026)?.get()?;
    assert!(berlin.iter().any(|h| h.name == "Neujahr"));
    let paris = Holidays::for_country("FR", 2026)?.get()?;
    assert!(paris.iter().any(|h| h.name == "Noël"));
    Ok(())
}
```

You pick a locale with the consuming `locale` builder. A full language tag works too: `locale("de-DE")` and `locale("en_US")` use their primary subtag. `locale_code()` returns the stored code. The default locale is the country's own when one exists, otherwise English. Any other locale falls back to English names.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_23() -> Result<(), HolidaysError> {
    let english = Holidays::for_country("DE", 2026)?.locale("en").get()?;
    assert!(english.iter().any(|h| h.name == "New Year's Day"));
    let fallback = Holidays::for_country("DE", 2026)?.locale("xx").get()?;
    assert!(fallback.iter().any(|h| h.name == "New Year's Day"));
    Ok(())
}
```

| Country | Default locale |
| --- | --- |
| Germany | `de` |
| France | `fr` |
| Netherlands, Belgium | `nl` |
| Japan | `ja` |
| Greece | `el` |
| All others | `en` |

## Custom Holidays

`src/calendar.rs` holds the custom-holiday builder. You add a company day or another local closure, and it merges into every query.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_24() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("US", 2026)?
        .with_custom_holiday(
            "Company Day",
            chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(),
        );
    assert!(calendar.is_holiday(
        chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()
    )?);
    assert!(!calendar.is_business_day(
        chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()
    )?);
    Ok(())
}
```

Custom holidays are never translated. `with_custom_holiday` types them national; `with_custom_holiday_typed(name, date, HolidayType::Regional)` sets another type, so `get_by_type` and the serialized form carry it. A custom holiday with the same date and name as an existing holiday is dropped. The same date under a different name is kept alongside the original.

## Business Days

`src/calendar.rs` holds the business-day helpers. A business day is a Monday to Friday that is not a holiday in the calendar's country and region.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_25() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("US", 2026)?;
    let eve = chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
    assert!(calendar.is_business_day(eve)?);
    assert_eq!(
        calendar.next_business_day(eve)?.to_string(),
        "2026-12-28"
    );
    assert_eq!(
        calendar.add_business_days(eve, 1)?.to_string(),
        "2026-12-28"
    );
    assert_eq!(
        calendar.business_days_between(
            eve,
            chrono::NaiveDate::from_ymd_opt(2026, 12, 29).unwrap()
        )?,
        2
    );
    Ok(())
}
```

`next_business_day` returns the next business day strictly after the date you pass, and `previous_business_day` returns the one strictly before it. `add_business_days` never counts the start date, and adding zero returns the date unchanged even on a holiday. Negative counts go backwards. `business_days_between` counts the half-open interval `[from, to)` when `from` is first, and it returns the negated count when the interval is reversed.

## Serializing Holidays

`src/holiday.rs` defines the `Holiday` shape. `Holiday::new(name, date, type)` builds one, `with_region` attaches a region, and `HolidayType` converts to and from its lowercase string form with `as_str`, `Display`, and `FromStr`. A holiday serializes to a stable JSON form, with the type as a lowercase string and the region as a string or null.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_26() -> Result<(), HolidaysError> {
    let holidays = Holidays::for_country("US", 2026)?.get()?;
    let christmas = holidays.iter().find(|h| h.name == "Christmas").unwrap();
    let json = serde_json::to_string(christmas).unwrap();
    assert_eq!(
        json,
        r#"{"name":"Christmas","date":"2026-12-25","type":"national","region":null}"#
    );
    let back: rupirate::holidays::Holiday = serde_json::from_str(&json).unwrap();
    assert_eq!(&back, christmas);
    Ok(())
}
```

## Checking Support

`src/calendar.rs` holds the support checks. You list the supported countries and you test a code before you use it.

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_27() -> () {
    assert!(Holidays::has("be"));
    assert!(!Holidays::has("unknown"));
    let countries = Holidays::countries();
    assert_eq!(countries.len(), 26);
    let supported = rupirate::holidays::supported_countries();
    assert_eq!(supported.len(), 26);
}
```

`easter_sunday(year)` and `orthodox_easter(year)` are public for code that needs the computed feast dates directly. Each returns `None` for a year outside the supported range.

### Supported Countries

| Code | Country |
| --- | --- |
| AT | Austria |
| AU | Australia |
| BE | Belgium |
| BR | Brazil |
| CA | Canada |
| CH | Switzerland (federal holidays only) |
| CZ | Czechia |
| DE | Germany |
| DK | Denmark |
| ES | Spain |
| FI | Finland |
| FR | France |
| GB | Great Britain |
| GR | Greece |
| IE | Ireland |
| IT | Italy |
| JP | Japan |
| MX | Mexico |
| NL | Netherlands |
| NO | Norway |
| NZ | New Zealand |
| PL | Poland |
| PT | Portugal |
| SE | Sweden |
| US | United States |
| ZA | South Africa |

## Errors

`src/holiday.rs` defines `HolidaysError`. Every fallible call returns one of four errors. The enum is `#[non_exhaustive]`: match with a wildcard arm.

| Error | When it happens |
| --- | --- |
| `UnsupportedCountry` | The country code is not supported |
| `UnsupportedRegion` | The region code is not supported for this country |
| `UnsupportedYear` | The year is outside 1..=9999 |
| `InvalidDate` | A range string is not a strict ISO date |

```rust
use rupirate::holidays::{Holidays, HolidaysError};

fn example_28() -> () {
    assert_eq!(
        Holidays::for_country("ZZ", 2026).unwrap_err(),
        rupirate::holidays::HolidaysError::UnsupportedCountry("ZZ".to_string())
    );
}
```

Unknown countries and out-of-range years are errors, never panics and never silent substitutes.

## Configuration

This crate has no environment variables, no config file, and no service provider. You configure everything through the builder methods on `Holidays`.

| Setting | Value |
| --- | --- |
| Supported years | 1..=9999; anything else is an error |
| Default locale | The country's own when one exists, otherwise English |
| Country codes | Case-insensitive, with `EL` for Greece and `UK` for Great Britain |
| Region codes | Case-sensitive, exactly as listed by `regions()` |
| Unknown country or year | An error, never an empty calendar passed off as correct |
| Holiday data | Built-in tables plus computed feasts; no network calls |

## API Reference

### Holidays

| Method | What it does |
|---|---|
| `Holidays::for_country(country, year)` | Build a calendar for a country and year |
| `Holidays::for_current_year(country)` | Build a calendar for the current local year |
| `Holidays::list(country, year)` | The infallible holiday list; empty on an unknown code or year |
| `Holidays::has(country)` / `Holidays::countries()` | Support check and the supported codes |
| `country()` / `year()` / `region_code()` / `locale_code()` | Read the calendar back |
| `region(code)` / `regions()` | Restrict to a region, and list a country's region codes |
| `locale(code)` | Set the holiday-name locale |
| `with_custom_holiday(name, date)` | Add a custom national holiday |
| `with_custom_holiday_typed(name, date, type)` | Add a custom holiday with a type |
| `get()` / `get_by_type(type)` | The year's holidays, all or filtered by type |
| `is_holiday(date)` / `is_today_holiday()` | Date and today checks |
| `get_name(date)` / `get_names(date)` | The first holiday name on a date, or all of them |
| `get_in_range(from, to)` / `get_in_range_str(from, to)` | Holidays between two dates or ISO strings |
| `get_upcoming(count)` / `get_upcoming_from(date, count)` | The next holidays from today or a date |
| `get_long_weekends(min_days)` | Holiday groups forming long weekends |
| `is_business_day(date)` | Monday to Friday and not a holiday |
| `next_business_day(date)` / `previous_business_day(date)` | The business day strictly after or before |
| `add_business_days(date, count)` | Move by business days, either direction |
| `business_days_between(from, to)` | Count business days in the half-open interval |

### Holiday Values

| Type | What it carries |
|---|---|
| `Holiday` | `name`, `date`, `holiday_type`, `region`, plus `new(name, date, type)` and `with_region(code)` |
| `HolidayType` | `National`, `Regional`, `Observed`, `Religious`, `Bank`, plus `as_str()`, `Display`, and `FromStr` |
| `LongWeekend` | `start_date`, `end_date`, `day_count`, `holidays` |
| `HolidaysError` | `UnsupportedCountry`, `UnsupportedRegion`, `UnsupportedYear`, `InvalidDate` |
| `supported_countries()` | The supported country codes as a static slice |
| `easter_sunday(year)` / `orthodox_easter(year)` | Computed Easter dates, `None` outside the supported years |

## Limitations

- 26 countries are covered. Lunar, Hebrew, and Umm al-Qura calendars are not built yet, so China, Korea, Saudi Arabia, Israel, India, Malaysia, Singapore, Taiwan, and similar countries are missing.
- Switzerland ships only its four federal holidays. Cantonal regions are not built yet.
- Spain ships national holidays only. Its autonomous communities add their own, and those regions are not built yet.
- Portugal ships national holidays only. Its municipalities add their own, and those regions are not built yet.
- Holiday names are translated for German, French, Dutch, Japanese, and Greek only. Every other locale falls back to English.
- One-off single-year holidays are mostly omitted: Berlin's Liberation Day in 2020, 2025, and 2028, Bavaria's St Joseph's Day from 1948 to 1969, and similar single-year entries. The British one-offs in the main table (the early May move in 2020, the 2022 Jubilee and funeral, the 2023 coronation) are included.
- The Japanese equinox dates are estimates from the standard formula, valid for 1980 to 2099. Official dates are announced the preceding February, so check them for years outside that range.
- New Zealand's Matariki dates are tabled for 2022 to 2052. Outside that table there is no Matariki holiday.
- Canada's National Day for Truth and Reconciliation and Brazil's Black Consciousness Day are included for all years. Both holidays are recent, so the tables are not exact before their introduction.
- Holiday data follows the rules in force for the year you ask about, but it is not legal advice. Check official announcements before using results for legal or payroll decisions.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-holidays/LICENSE).
