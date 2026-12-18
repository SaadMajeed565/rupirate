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
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate when your app needs to know which days are public holidays. You build a calendar for a country and a year, then you ask it questions.

The pieces you work with are short:

- A `Holidays` calendar, built for one country and one year.
- A `Holiday` value, with a name, a date, a type, and an optional region.
- A `HolidayType`, one of national, regional, observed, religious, or bank.
- A `HolidaysError`, for unknown countries, unknown regions, out-of-range years, and bad date strings.

You run a rota for a US team through 2026 in the examples below. You build the calendar once and you reuse it for every question.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["holidays"] }
```

```bash
# Or with cargo:
cargo add rupirate --features holidays
```

Examples use the facade paths (`rupirate::holidays::`). If you installed the crate directly, use `rupirate_holidays::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-holidays = "0.2"
```

Or point at a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-holidays = { path = "../rupirate-holidays" }
```

The crate needs no network, no database, and no service provider. You depend on it from any Rust app.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

You build a calendar with `Holidays::for_country` and you read its holidays with `get`. The examples in this guide use `?` and they assume a surrounding function that returns `Result<_, HolidaysError>`.

```rust
use rupirate::holidays::Holidays;

let calendar = Holidays::for_country("US", 2026)?;
let holidays = calendar.get()?;
assert_eq!(holidays.len(), 11);
assert!(holidays.iter().any(|h| h.name == "Christmas"));
```

You get a `Vec<Holiday>` sorted by date. Each holiday carries its name, its date, its type, and its region when it is regional.

## Getting holidays for a country

`src/calendar.rs` holds the calendar API. You pass an ISO 3166-1 alpha-2 code, case-insensitively.

```rust
let holidays = Holidays::for_country("US", 2026)?.get()?;
let christmas = holidays.iter().find(|h| h.name == "Christmas").unwrap();
assert_eq!(christmas.date.to_string(), "2026-12-25");
```

You get an error for an unknown code, never an empty list passed off as correct. `EL` is accepted for Greece and `UK` for Great Britain.

```rust
assert!(Holidays::for_country("ZZ", 2026).is_err());
assert!(Holidays::for_country("el", 2026).is_ok());
```

### The current year

You build a calendar for the current year with `for_current_year`. Today and the current year use the system's local timezone.

```rust
let calendar = Holidays::for_current_year("US")?;
let holidays = calendar.get()?;
```

### The infallible list

You use `Holidays::list` when you want no error handling. Unknown codes and out-of-range years return an empty list, with English names, no region, and no custom holidays.

```rust
let holidays = Holidays::list("US", 2026);
assert_eq!(holidays.len(), 11);
assert!(Holidays::list("ZZ", 2026).is_empty());
```

### Supported years

Years run from 1 to 9999. Anything else is an `UnsupportedYear` error, in the constructor and in every query that takes a year.

```rust
assert!(Holidays::for_country("US", 0).is_err());
assert!(Holidays::for_country("US", 10000).is_err());
```

## Checking a date

`src/calendar.rs` holds the date checks. You ask whether a date is a holiday, what its name is, and whether today is one. When several holidays share a date, `get_name` returns the first and `get_names` returns all of them.

```rust
let calendar = Holidays::for_country("US", 2026)?;
let christmas = chrono::NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
assert!(calendar.is_holiday(christmas)?);
assert_eq!(
    calendar.get_name(christmas)?.as_deref(),
    Some("Christmas")
);
assert!(!calendar.is_holiday(christmas - chrono::Duration::days(1))?);
assert_eq!(calendar.get_name(christmas - chrono::Duration::days(1))?, None);
```

The date's own year is used, independently of the year you built the calendar for. You can ask a 2026 calendar about New Year's Day 2027.

```rust
let new_year_2027 = chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
assert!(calendar.is_holiday(new_year_2027)?);
```

You check today with `is_today_holiday`. It uses the system's local timezone.

```rust
let today_is_holiday = calendar.is_today_holiday()?;
```

## Getting holidays between two dates

`src/calendar.rs` holds the range queries. You pass two dates and you get every holiday between them, inclusive.

```rust
let calendar = Holidays::for_country("US", 2026)?;
let from = chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
let to = chrono::NaiveDate::from_ymd_opt(2026, 7, 31).unwrap();
let summer = calendar.get_in_range(from, to)?;
assert_eq!(summer.len(), 2);
```

The endpoints are swappable, and a range can cross years independently of the year you built the calendar for.

```rust
let swapped = calendar.get_in_range(to, from)?;
assert_eq!(summer, swapped);
let cross = calendar.get_in_range(
    chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(),
    chrono::NaiveDate::from_ymd_opt(2027, 1, 5).unwrap(),
)?;
assert_eq!(cross.len(), 2);
```

### String endpoints

You pass ISO strings instead of dates with `get_in_range_str`. A year, a year-month, or a full date all work.

```rust
assert_eq!(calendar.get_in_range_str("2026", "2026")?.len(), 11);
assert_eq!(calendar.get_in_range_str("2026-06", "2026-06")?.len(), 1);
assert_eq!(
    calendar.get_in_range_str("2026-12-25", "2026-12-25")?.len(),
    1
);
```

A partial start expands to the first day of the period. A partial end expands to the last day. The expansion happens before reversed endpoints are swapped, so `"2026-06"` to `"2026-01"` covers 31 January to 1 June.

> [!WARNING]
> The strings must be strict ISO shapes: `YYYY`, `YYYY-MM`, or `YYYY-MM-DD`. `2024-1` and `2024/01` are errors, and so are impossible dates such as `2024-02-30`.

## Getting upcoming holidays

`src/calendar.rs` holds the upcoming queries. You ask for the next few holidays from today, or from a date you choose.

```rust
let calendar = Holidays::for_country("US", 2026)?;
let next = calendar.get_upcoming_from(
    chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(),
    3,
)?;
assert_eq!(next[0].date.to_string(), "2026-12-25");
assert_eq!(next[1].date.to_string(), "2027-01-01");
assert_eq!(next[2].date.to_string(), "2027-01-18");
```

Today counts when today is a holiday. A count of zero returns an empty vector. Queries can cross years, and they stop at year 9999 with an error when they cannot collect enough holidays.

```rust
let from_today = calendar.get_upcoming(3)?;
assert_eq!(from_today.len(), 3);
```

## Getting long weekends

`src/calendar.rs` holds the long-weekend query. You pass a minimum number of days, and you get groups of at least two holidays close enough together to form a long weekend.

```rust
let calendar = Holidays::for_country("DE", 2026)?;
let weekends = calendar.get_long_weekends(4)?;
assert_eq!(weekends.len(), 1);
assert_eq!(weekends[0].start_date.to_string(), "2026-04-03");
assert_eq!(weekends[0].end_date.to_string(), "2026-04-06");
assert_eq!(weekends[0].day_count, 4);
```

Successive holidays separated by no more than the minimum are grouped. Only groups whose inclusive span meets the minimum are kept. A group holds its holidays in date order.

> [!NOTE]
> This groups holidays only. It does not calculate which weekends or working days require time off.

## Getting holidays by type

`src/calendar.rs` holds the type filter. Holiday types are national, regional, observed, religious, and bank.

```rust
let calendar = Holidays::for_country("DE", 2026)?
    .region("DE-BW")?;
let regional = calendar.get_by_type(rupirate::holidays::HolidayType::Regional)?;
assert_eq!(regional.len(), 3);
let national = calendar.get_by_type(rupirate::holidays::HolidayType::National)?;
assert_eq!(national.len(), 9);
```

The type follows the upstream constructor for each holiday. Substitute or Mondayised observances are national upstream (Great Britain, New Zealand, South Africa), except Japan, whose extra days are observed. Regional tables use regional, except France, whose regional days are national upstream. The `region` field is set on every region-specific holiday either way.

## Regional holidays

`src/countries.rs` holds the country tables and their regions. You restrict a calendar to a region with the consuming `region` builder.

```rust
let bavaria = Holidays::for_country("DE", 2026)?
    .locale("en")
    .region("DE-BY")?;
let holidays = bavaria.get()?;
assert!(holidays.iter().any(|h| h.name == "Epiphany"));
```

### Regional codes

Region codes are case-sensitive, exactly as upstream lists them. Australia uses lowercase codes. You discover them with `regions()`.

| Country | Regions |
| --- | --- |
| Germany | `DE-BW`, `DE-BY`, `DE-BE`, `DE-BB`, `DE-HB`, `DE-HH`, `DE-HE`, `DE-MV`, `DE-NI`, `DE-NW`, `DE-RP`, `DE-SL`, `DE-SN`, `DE-ST`, `DE-SH`, `DE-TH` |
| Australia | `act`, `nsw`, `nt`, `qld`, `sa`, `tas`, `vic`, `wa` |
| France | `FR-57`, `FR-67`, `FR-68`, `FR-971`, `FR-MF`, `FR-972`, `FR-973`, `FR-974`, `FR-976`, `FR-BL` |
| Brazil | `BR-AC` through `BR-TO` (27 states) |
| Great Britain | `GB-ENG`, `GB-SCT`, `GB-NIR`, `GB-WLS` |

```rust
let regions = Holidays::for_country("DE", 2026)?.regions();
assert_eq!(regions.len(), 16);
```

An unknown region for a country that has regions is an error. A country without a regional calendar ignores a supplied region.

```rust
assert!(Holidays::for_country("DE", 2026)?.region("DE-XX").is_err());
assert!(Holidays::for_country("AU", 2026)?.region("ACT").is_err());
let us = Holidays::for_country("US", 2026)?.region("US-CA")?;
assert_eq!(us.get()?.len(), 11);
```

### Great Britain

Great Britain defaults to England and Wales. Scotland adds 2nd January and St Andrew's Day, uses the first Monday of August for its summer bank holiday, and has no Easter Monday. Northern Ireland adds St Patrick's Day and the Battle of the Boyne.

```rust
let scotland = Holidays::for_country("GB", 2026)?.region("GB-SCT")?;
let holidays = scotland.get()?;
assert!(holidays.iter().any(|h| h.name == "St Andrew's Day"));
assert!(!holidays.iter().any(|h| h.name == "Easter Monday"));
```

Substitute days carry a `(substitute day)` suffix. Christmas Day on a Saturday moves to Monday, and on a Sunday it moves to Tuesday, so it never collides with Boxing Day.

### Germany

German Unity Day was 17 June from 1954 to 1990 and is 3 October since. Reformation Day was a one-off national holiday in 2017, and the Day of Repentance and Prayer was national from 1990 to 1994.

```rust
let de_1990 = Holidays::for_country("DE", 1990)?.locale("en").get()?;
assert!(de_1990.iter().any(|h| h.name == "German Unity Day"
    && h.date.to_string() == "1990-06-17"));
```

### Australia

The sovereign's birthday is King's Birthday from 2023, or from 2022 in Western Australia, and Queen's Birthday before that. Western Australia keeps it on the last Monday of September. Queensland keeps it on the first Monday of October, and the Northern Territory does not observe it at all.

```rust
let wa = Holidays::for_country("AU", 2026)?.region("wa")?;
let holidays = wa.get()?;
assert!(holidays.iter().any(|h| h.name == "King's Birthday"
    && h.date.to_string() == "2026-09-28"));
```

Reconciliation Day in the ACT falls on the Monday on or after 27 May. Victoria adds the Friday before the AFL Grand Final and Melbourne Cup.

### France

Alsace-Moselle (FR-57, FR-67, FR-68) keeps Good Friday and St Stephen's Day. The overseas departments mark the abolition of slavery on their own dates.

### Brazil

Each state adds its own holidays. Two states in the upstream list, Minas Gerais (`BR-MG`) and Mato Grosso (`BR-MT`), have no extra holidays.

## Holiday names in other languages

`src/i18n.rs` holds the translation tables. Names ship in English, and five locales have verified translations taken from the upstream country files: German, French, Dutch, Japanese, and Greek.

```rust
let berlin = Holidays::for_country("DE", 2026)?.get()?;
assert!(berlin.iter().any(|h| h.name == "Neujahr"));
let paris = Holidays::for_country("FR", 2026)?.get()?;
assert!(paris.iter().any(|h| h.name == "Noël"));
```

You pick a locale with the consuming `locale` builder. A full language tag works too: `locale("de-DE")` and `locale("en_US")` use their primary subtag. `locale_code()` returns the stored code. The default locale is the country's own when one exists, otherwise English. Any other locale falls back to English names.

```rust
let english = Holidays::for_country("DE", 2026)?.locale("en").get()?;
assert!(english.iter().any(|h| h.name == "New Year's Day"));
let fallback = Holidays::for_country("DE", 2026)?.locale("xx").get()?;
assert!(fallback.iter().any(|h| h.name == "New Year's Day"));
```

| Country | Default locale |
| --- | --- |
| Germany | `de` |
| France | `fr` |
| Netherlands, Belgium | `nl` |
| Japan | `ja` |
| Greece | `el` |
| All others | `en` |

## Custom holidays

`src/calendar.rs` holds the custom-holiday builder. You add a company day or another local closure, and it merges into every query.

```rust
let calendar = Holidays::for_country("US", 2026)?
    .with_custom_holiday(
        "Company Day",
        chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(),
    )?;
assert!(calendar.is_holiday(
    chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()
)?);
assert!(!calendar.is_business_day(
    chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()
)?);
```

Custom holidays are never translated. `with_custom_holiday` types them national; `with_custom_holiday_typed(name, date, HolidayType::Regional)` sets another type, so `get_by_type` and the serialized form carry it. A custom holiday with the same date and name as an existing holiday is dropped. The same date under a different name is kept alongside the original.

## Business days

`src/calendar.rs` holds the business-day helpers. A business day is a Monday to Friday that is not a holiday in the calendar's country and region.

```rust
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
```

`next_business_day` returns the next business day strictly after the date you pass, and `previous_business_day` returns the one strictly before it. `add_business_days` never counts the start date, and adding zero returns the date unchanged even on a holiday. Negative counts go backwards. `business_days_between` counts the half-open interval `[from, to)` when `from` is first, and it returns the negated count when the interval is reversed.

## Serializing holidays

`src/holiday.rs` defines the `Holiday` shape. `Holiday::new(name, date, type)` builds one, `with_region` attaches a region, and `HolidayType` converts to and from its lowercase string form with `as_str`, `Display`, and `FromStr`. A holiday serializes to the upstream JSON form, with the type as a lowercase string and the region as a string or null.

```rust
let holidays = Holidays::for_country("US", 2026)?.get()?;
let christmas = holidays.iter().find(|h| h.name == "Christmas").unwrap();
let json = serde_json::to_string(christmas).unwrap();
assert_eq!(
    json,
    r#"{"name":"Christmas","date":"2026-12-25","type":"national","region":null}"#
);
let back: rupirate::holidays::Holiday = serde_json::from_str(&json).unwrap();
assert_eq!(&back, christmas);
```

## Checking support

`src/calendar.rs` holds the support checks. You list the supported countries and you test a code before you use it.

```rust
assert!(Holidays::has("be"));
assert!(!Holidays::has("unknown"));
let countries = Holidays::countries();
assert_eq!(countries.len(), 26);
let supported = rupirate::holidays::supported_countries();
assert_eq!(supported.len(), 26);
```

### Supported countries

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

`src/holiday.rs` defines `HolidaysError`. Every fallible call returns one of four errors.

| Error | When it happens |
| --- | --- |
| `UnsupportedCountry` | The country code is not supported |
| `UnsupportedRegion` | The region code is not supported for this country |
| `UnsupportedYear` | The year is outside 1..=9999 |
| `InvalidDate` | A range string is not a strict ISO date |

```rust
assert_eq!(
    Holidays::for_country("ZZ", 2026).unwrap_err(),
    rupirate::holidays::HolidaysError::UnsupportedCountry("ZZ".to_string())
);
```

Unknown countries and out-of-range years are errors, never panics and never silent substitutes.

## Configuration

This crate has no environment variables, no config file, and no service provider. You configure everything through the builder methods on `Holidays`.

| Setting | Value |
| --- | --- |
| Supported years | 1..=9999; anything else is an error |
| Default locale | The country's own when one exists, otherwise English |
| Region codes | Case-sensitive, exactly as listed by `regions()` |
| Unknown country or year | An error, never an empty calendar passed off as correct |
| Holiday data | Built-in tables plus computed feasts; no network calls |

## Limitations

- 26 of upstream's roughly 100 countries are covered. Lunar, Hebrew, and Umm al-Qura calendars are not built yet, so China, Korea, Saudi Arabia, Israel, India, Malaysia, Singapore, Taiwan, and similar countries are missing.
- Switzerland ships only its four federal holidays. Cantonal regions are not built yet.
- Spain ships national holidays only. Its autonomous communities add their own, and those regions are not built yet.
- Portugal ships national holidays only. Its 308 municipalities are regions upstream, and those are not built yet.
- Holiday names are translated for German, French, Dutch, Japanese, and Greek only. Every other locale falls back to English.
- One-off single-year holidays are mostly omitted: Berlin's Liberation Day in 2020, 2025, and 2028, Bavaria's St Joseph's Day from 1948 to 1969, and similar single-year entries. The British one-offs that upstream puts in its main table (the early May move in 2020, the 2022 Jubilee and funeral, the 2023 coronation) are included.
- The Japanese equinox dates are estimates from the standard formula, valid for 1980 to 2099. Official dates are announced the preceding February, so check them for years outside that range.
- New Zealand's Matariki dates are tabled for 2022 to 2052. Outside that table there is no Matariki holiday.
- Canada's National Day for Truth and Reconciliation and Brazil's Black Consciousness Day are included for all years, matching upstream. Both holidays are recent, so the tables are not exact before their introduction.
- Holiday data follows the rules in force for the year you ask about, but it is not legal advice. Check official announcements before using results for legal or payroll decisions.

## License

MIT
