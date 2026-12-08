# rupirate-holidays — features report

Upstream: Spatie `spatie/holidays` (PHP) and its Rust port, docs at
<https://spatie.be/docs/holidays-rust/v1/usage>. Country data was
checked against the upstream country files on GitHub `main`
(US, GB/Wales/Scotland/Northern Ireland, DE, FR, NL, CA, AU, JP, BE,
GR, NZ, ZA, BR, MX, DK, CH), not against summaries.

## What was built

### Countries: 8 to 26

Kept and fixed: US, GB, DE, FR, NL, CA, AU, JP. Added: AT, BE, BR,
CH, CZ, DK, ES, FI, GR, IE, IT, MX, NO, NZ, PL, PT, SE, ZA.
Every country is spot-checked for 2026 in `tests/package.rs`, and
every country is checked for duplicate (date, name) pairs and
sorting in 1900, 2000, 2026, and 2100 in `tests/red_team.rs`.

### Query API (upstream Rust parity)

Builder calendar `Holidays::for_country` / `for_current_year`, with
consuming `region`, `locale`, and `with_custom_holiday` builders.
`get`, `get_by_type`, `get_in_range`, `get_in_range_str` (year,
year-month, full date, strict ISO shapes), `is_holiday`,
`is_today_holiday`, `get_name`, `get_upcoming`, `get_upcoming_from`,
`get_long_weekends`, `has`, `countries`, `regions`. `Holiday`
serializes to the upstream JSON shape
(`{"name":...,"date":"2026-12-25","type":"national","region":null}`).
`HolidayType` has all five upstream variants. `easter_sunday` and
`orthodox_easter` are public and return `Option`.

### Regions

DE (16 states, with the upstream year gates), AU (8 states and
territories, lowercase codes), FR (Alsace-Moselle plus 7 overseas
abolition dates), BR (27 states), GB (Scotland and Northern Ireland
as regions of GB; England and Wales is the default). Region codes are
case-sensitive. Countries without regions ignore a supplied region,
as upstream does.

### Locales

Verified translations for `de`, `fr`, `nl`, `ja`, `el`, taken from
the upstream country files. Default locale per country matches
upstream `defaultLocale`. Any other locale falls back to English.

### Business days (rupirate extension, beyond upstream)

`is_business_day`, `next_business_day`, `add_business_days`
(negative counts go backwards), `business_days_between`
(half-open, signed). Custom holidays count as non-business days.

### Custom holidays (rupirate extension)

`with_custom_holiday` merges into every query, is never translated,
and is typed national. Same date and name is dropped; same date
under a different name is kept.

## Data rules that were verified, not assumed

- GB substitute days: Christmas Sunday moves to Tuesday, so it never
  collides with Boxing Day (the old code produced two holidays on
  2022-12-26).
- DE: Ascension and Whit Monday are national (the old code omitted
  them); Unity Day was 17 June 1954-1990 and is 3 October since;
  Reformation Day was a one-off national holiday in 2017.
- AU: King's Birthday from 2023 (2022 in WA), Queen's Birthday
  before; ACT Reconciliation Day is the Monday on or after 27 May
  (checked against the ACT government list: 1 June 2026).
- NL: King's Day moves to Saturday when 27 April is a Sunday;
  Liberation Day is a public holiday every five years.
- JP: equinox formula (same as upstream), Emperor's Birthday history,
  Marine/Sports/Mountain Day Olympic moves in 2020/2021, 2019
  enthronement one-offs, citizen's holidays and substitute holidays.
  2026 proves the rules: a substitute holiday on 6 May and a
  citizen's holiday on 22 September.
- GR: Orthodox Easter (Meeus algorithm, verified against
  2023-04-16, 2024-05-05, 2025-04-20, 2026-04-12) and the Labour
  Day move rule.
- NZ: Mondayisation rules and the Matariki table 2022-2052 from
  Te Papa via upstream.
- ZA: a fixed holiday on a Sunday is also observed the next Monday.
- NO: no holiday ever moves when it falls on a weekend (verified
  against the governing acts).
- DK: Great Prayer Day abolished from 2024; Christmas Eve is a
  holiday.
- CA: Victoria Day is the Monday *preceding* 25 May, so 18 May 2026,
  not 25 May.
- MX: government change on 1 October every six years from 1946.

## Deliberately not built

- The other ~74 upstream countries, above all the lunar, Hebrew,
  and Umm al-Qura calendars (China, Korea, Saudi Arabia, Israel,
  India, Malaysia, Singapore, Taiwan, and others). These are data
  projects, not code, and inventing their dates would be worse than
  omitting them.
- Switzerland: only the four federal holidays. The 26 cantonal
  regions are not built.
- Spain: national holidays only. Autonomous-community regions are
  not built.
- Portugal: national holidays only. The 308 municipalities are not
  built.
- Translations beyond de/fr/nl/ja/el. The other 45 upstream
  translation files are not built.
- One-off single-year holidays, except the British ones upstream
  puts in its main table (early May 2020, Jubilee and funeral 2022,
  coronation 2023). Omitted: Berlin Liberation Day 2020/2025/2028,
  Bavaria St Joseph's Day 1948-1969, and similar.
- Canada's National Day for Truth and Reconciliation and Brazil's
  Black Consciousness Day are included for all years, matching
  upstream. Both are recent, so the tables are not exact before
  their introduction.

## Design decisions (mine, not the user's)

- Holiday type follows the upstream constructor for each holiday,
  even where that looks inconsistent: GB/NZ/ZA substitute days are
  national, Japan's extra days are observed, DE/AU/BR region days
  are regional, FR region days are national. The `region` field is
  set on every region-specific holiday either way.
- `UK` is accepted for Great Britain, alongside upstream's `EL`
  alias for Greece.
- A custom holiday with the same date and name as an existing one
  is dropped; the same date under a different name is kept.
- `next_business_day` is strictly after the given date;
  `add_business_days` never counts the start date and adding zero
  returns the date unchanged; `business_days_between` counts the
  half-open interval and negates when reversed.
- `get_long_weekends` groups successive holidays separated by no
  more than the minimum and keeps groups whose inclusive span meets
  it, following the upstream description. It does not consider
  weekends or time off.
- The pre-release API changed (see CHANGELOG.md): the old
  infallible `for_country` list and `is_holiday`/`on` statics are
  gone. The testbed's two call sites were updated to the new API.
