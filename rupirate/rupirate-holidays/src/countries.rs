//! Holiday tables, one function per country.
//!
//! Data is checked against the upstream `spatie/holidays` country files
//! (fetched live during the loop) and, where upstream is silent, against
//! the official rules for the country. English names follow upstream's
//! English names; native names live in `i18n.rs`.
//!
//! Type rule: the `holiday_type` follows the upstream constructor for
//! that holiday. Substitute or Mondayised observances are `National`
//! upstream (GB, NZ, ZA) except Japan, whose extra days are
//! `Observed`; region tables use `Regional` (DE, AU, BR) except
//! France, whose regional days are `National` upstream. The `region`
//! field is set on every region-specific holiday either way.

use chrono::{Datelike, Duration, NaiveDate, Weekday};

use crate::HolidayType;

/// Gregorian Easter for a validated year (1..=9999): infallible here
/// because the caller validated the year before dispatch.
fn easter(year: i32) -> NaiveDate {
    crate::easter_sunday(year).expect("year is validated before dispatch")
}

/// Orthodox Easter for a validated year.
fn orthodox(year: i32) -> NaiveDate {
    crate::orthodox_easter(year).expect("year is validated before dispatch")
}

/// A holiday before locale translation: `key` is the stable identifier
/// used by `i18n::translate`, `name` is the English name.
#[derive(Debug, Clone)]
pub struct RawHoliday {
    pub key: &'static str,
    pub name: String,
    pub date: NaiveDate,
    pub holiday_type: HolidayType,
    pub region: Option<String>,
}

impl RawHoliday {
    fn national(key: &'static str, name: &str, date: NaiveDate) -> Self {
        Self {
            key,
            name: name.to_string(),
            date,
            holiday_type: HolidayType::National,
            region: None,
        }
    }

    fn regional(key: &'static str, name: &str, date: NaiveDate, region: &str) -> Self {
        Self {
            key,
            name: name.to_string(),
            date,
            holiday_type: HolidayType::Regional,
            region: Some(region.to_string()),
        }
    }

    fn observed(key: &'static str, name: &str, date: NaiveDate) -> Self {
        Self {
            key,
            name: name.to_string(),
            date,
            holiday_type: HolidayType::Observed,
            region: None,
        }
    }
}

/// Canonical supported country codes, sorted.
pub const COUNTRIES: &[&str] = &[
    "AT", "AU", "BE", "BR", "CA", "CH", "CZ", "DE", "DK", "ES", "FI", "FR", "GB", "GR", "IE", "IT",
    "JP", "MX", "NL", "NO", "NZ", "PL", "PT", "SE", "US", "ZA",
];

/// Normalize a caller-supplied country code: trim, uppercase, apply
/// aliases. `EL` is the upstream alias for Greece; `UK` is accepted
/// for Great Britain. Returns `None` for unknown codes.
pub fn normalize_country(code: &str) -> Option<&'static str> {
    let upper = code.trim().to_ascii_uppercase();
    let canonical = match upper.as_str() {
        "EL" => "GR",
        "UK" => "GB",
        other => other,
    };
    COUNTRIES.iter().copied().find(|c| *c == canonical)
}

/// Region codes a country supports (empty when it has no regions).
/// Codes are case-sensitive, exactly as upstream lists them: Australia
/// uses lowercase (`act`, `nsw`, ...), the rest uppercase.
pub fn regions_for(country: &str) -> &'static [&'static str] {
    match country {
        "DE" => &[
            "DE-BW", "DE-BY", "DE-BE", "DE-BB", "DE-HB", "DE-HH", "DE-HE", "DE-MV", "DE-NI",
            "DE-NW", "DE-RP", "DE-SL", "DE-SN", "DE-ST", "DE-SH", "DE-TH",
        ],
        "AU" => &["act", "nsw", "nt", "qld", "sa", "tas", "vic", "wa"],
        "FR" => &[
            "FR-57", "FR-67", "FR-68", "FR-971", "FR-MF", "FR-972", "FR-973", "FR-974", "FR-976",
            "FR-BL",
        ],
        "BR" => &[
            "BR-AC", "BR-AL", "BR-AP", "BR-AM", "BR-BA", "BR-CE", "BR-DF", "BR-ES", "BR-GO",
            "BR-MA", "BR-MG", "BR-MS", "BR-MT", "BR-PA", "BR-PB", "BR-PE", "BR-PI", "BR-PR",
            "BR-RJ", "BR-RN", "BR-RO", "BR-RR", "BR-RS", "BR-SC", "BR-SE", "BR-SP", "BR-TO",
        ],
        "GB" => &["GB-ENG", "GB-SCT", "GB-NIR", "GB-WLS"],
        _ => &[],
    }
}

/// All holidays for a country, year, and optional region. `year` must
/// already be validated to 1..=9999 by the caller.
pub fn holidays_for(country: &str, year: i32, region: Option<&str>) -> Vec<RawHoliday> {
    match country {
        "US" => us(year),
        "GB" => gb(year, region),
        "DE" => de(year, region),
        "FR" => fr(year, region),
        "NL" => nl(year),
        "CA" => ca(year),
        "AU" => au(year, region),
        "JP" => jp(year),
        "BE" => be(year),
        "ES" => es(year),
        "IT" => it(year),
        "IE" => ie(year),
        "AT" => at(year),
        "CH" => ch(year),
        "SE" => se(year),
        "NO" => no(year),
        "DK" => dk(year),
        "FI" => fi(year),
        "PT" => pt(year),
        "PL" => pl(year),
        "CZ" => cz(year),
        "GR" => gr(year),
        "NZ" => nz(year),
        "ZA" => za(year),
        "BR" => br(year, region),
        "MX" => mx(year),
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Date helpers
// ---------------------------------------------------------------------------

fn fixed(year: i32, month: u32, day: u32, key: &'static str, name: &'static str) -> RawHoliday {
    RawHoliday::national(
        key,
        name,
        NaiveDate::from_ymd_opt(year, month, day).expect("fixed holiday date is valid"),
    )
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => unreachable!("month is 1..=12"),
    }
}

/// Nth weekday of a month (e.g. 3rd Monday of January).
fn nth_weekday(year: i32, month: u32, weekday: Weekday, n: u32) -> NaiveDate {
    let first = NaiveDate::from_ymd_opt(year, month, 1).expect("month start is valid");
    let offset = (weekday.num_days_from_monday() + 7 - first.weekday().num_days_from_monday()) % 7;
    first + Duration::days((offset + (n - 1) * 7) as i64)
}

/// Last weekday of a month (e.g. last Monday of May).
fn last_weekday(year: i32, month: u32, weekday: Weekday) -> NaiveDate {
    let mut d = NaiveDate::from_ymd_opt(year, month, days_in_month(year, month))
        .expect("month end is valid");
    while d.weekday() != weekday {
        d -= Duration::days(1);
    }
    d
}

/// First weekday on or after a date (e.g. first Monday on or after 27 May).
fn first_weekday_on_or_after(mut d: NaiveDate, weekday: Weekday) -> NaiveDate {
    while d.weekday() != weekday {
        d += Duration::days(1);
    }
    d
}

/// The next `weekday` strictly after `date`.
fn next_weekday(mut d: NaiveDate, weekday: Weekday) -> NaiveDate {
    loop {
        d += Duration::days(1);
        if d.weekday() == weekday {
            return d;
        }
    }
}

/// The Saturday falling in the 7-day week starting at `start`
/// (Midsummer and All Saints' Day in Sweden and Finland: the Saturday
/// of the week starting 20 June, and of the week starting 31 October).
fn saturday_in_week(start: NaiveDate) -> NaiveDate {
    let mut d = start;
    for _ in 0..7 {
        if d.weekday() == Weekday::Sat {
            return d;
        }
        d += Duration::days(1);
    }
    unreachable!("a Saturday always falls in a 7-day week");
}

// ---------------------------------------------------------------------------
// United States
// ---------------------------------------------------------------------------

/// Shift a holiday that falls on a weekend to the nearest weekday
/// (Saturday -> Friday, Sunday -> Monday), as the US federal calendar does.
fn observed_us(date: NaiveDate, key: &'static str, name: &'static str) -> RawHoliday {
    let shifted = match date.weekday() {
        Weekday::Sat => date - Duration::days(1),
        Weekday::Sun => date + Duration::days(1),
        _ => date,
    };
    RawHoliday::national(key, name, shifted)
}

fn us(year: i32) -> Vec<RawHoliday> {
    use Weekday::*;
    let mut h = vec![
        observed_us(
            NaiveDate::from_ymd_opt(year, 1, 1).unwrap(),
            "new-year",
            "New Year's Day",
        ),
        RawHoliday::national(
            "mlk",
            "Martin Luther King Day",
            nth_weekday(year, 1, Mon, 3),
        ),
        RawHoliday::national(
            "presidents",
            "Presidents' Day",
            nth_weekday(year, 2, Mon, 3),
        ),
        RawHoliday::national("memorial", "Memorial Day", last_weekday(year, 5, Mon)),
        observed_us(
            NaiveDate::from_ymd_opt(year, 7, 4).unwrap(),
            "independence",
            "Independence Day",
        ),
        RawHoliday::national("labor", "Labor Day", nth_weekday(year, 9, Mon, 1)),
        RawHoliday::national("columbus", "Columbus Day", nth_weekday(year, 10, Mon, 2)),
        observed_us(
            NaiveDate::from_ymd_opt(year, 11, 11).unwrap(),
            "veterans",
            "Veterans Day",
        ),
        RawHoliday::national(
            "thanksgiving",
            "Thanksgiving",
            nth_weekday(year, 11, Thu, 4),
        ),
        observed_us(
            NaiveDate::from_ymd_opt(year, 12, 25).unwrap(),
            "christmas",
            "Christmas",
        ),
    ];
    // Federal holiday since 2021.
    if year >= 2021 {
        h.push(observed_us(
            NaiveDate::from_ymd_opt(year, 6, 19).unwrap(),
            "juneteenth",
            "Juneteenth National Independence Day",
        ));
    }
    h
}

// ---------------------------------------------------------------------------
// Great Britain (England & Wales by default; Scotland and Northern
// Ireland as regions). Substitute-day rules follow upstream Wales /
// Scotland / NorthernIreland, which share the HasObservedHolidays logic.
// ---------------------------------------------------------------------------

/// A weekend date moves to the next Monday; returns `None` on weekdays.
fn weekend_to_next_monday(date: NaiveDate) -> Option<NaiveDate> {
    match date.weekday() {
        Weekday::Sat => Some(date + Duration::days(2)),
        Weekday::Sun => Some(date + Duration::days(1)),
        _ => None,
    }
}

/// Christmas Day: Saturday -> next Monday, Sunday -> next Tuesday.
fn observed_christmas(date: NaiveDate) -> Option<NaiveDate> {
    match date.weekday() {
        Weekday::Sat => Some(date + Duration::days(2)),
        Weekday::Sun => Some(date + Duration::days(2)),
        _ => None,
    }
}

/// Boxing Day: Saturday -> next Monday, Sunday -> next Tuesday.
fn observed_boxing(date: NaiveDate) -> Option<NaiveDate> {
    observed_christmas(date)
}

/// 2nd January (Scotland) and the NZ day-after-New-Year rule: when
/// 1 January is a Friday the 2nd moves to Monday; when it is a
/// Saturday or Sunday the 2nd moves to Tuesday.
fn second_of_january(year: i32) -> Option<NaiveDate> {
    let jan1 = NaiveDate::from_ymd_opt(year, 1, 1).unwrap();
    let jan2 = jan1 + Duration::days(1);
    match jan1.weekday() {
        Weekday::Fri => Some(next_weekday(jan2, Weekday::Mon)),
        Weekday::Sat | Weekday::Sun => Some(next_weekday(jan2, Weekday::Tue)),
        _ => None,
    }
}

/// One fixed-date holiday with the substitute-day rule applied.
/// `shift` picks the rule: plain weekend-to-Monday, the Christmas rule,
/// the Boxing Day rule, or the 2nd-of-January rule.
fn gb_observed(
    year: i32,
    month: u32,
    day: u32,
    key: &'static str,
    name: &'static str,
    rule: &str,
) -> RawHoliday {
    let date = NaiveDate::from_ymd_opt(year, month, day).unwrap();
    let shifted = match rule {
        "christmas" => observed_christmas(date),
        "boxing" => observed_boxing(date),
        "jan2" => second_of_january(year),
        _ => weekend_to_next_monday(date),
    };
    match shifted {
        Some(d) => RawHoliday::national(key, &format!("{name} (substitute day)"), d),
        None => RawHoliday::national(key, name, date),
    }
}

fn gb_early_may(year: i32) -> RawHoliday {
    if year == 2020 {
        // VE Day 75th anniversary: the bank holiday moved to Friday 8 May.
        RawHoliday::national(
            "early-may",
            "Early May bank holiday (VE day)",
            NaiveDate::from_ymd_opt(2020, 5, 8).unwrap(),
        )
    } else {
        RawHoliday::national(
            "early-may",
            "Early May bank holiday",
            nth_weekday(year, 5, Weekday::Mon, 1),
        )
    }
}

fn gb_one_offs(year: i32) -> Vec<RawHoliday> {
    match year {
        2022 => vec![
            RawHoliday::national(
                "jubilee",
                "Platinum Jubilee bank holiday",
                NaiveDate::from_ymd_opt(2022, 6, 3).unwrap(),
            ),
            RawHoliday::national(
                "funeral",
                "Bank Holiday for the State Funeral of Queen Elizabeth II",
                NaiveDate::from_ymd_opt(2022, 9, 19).unwrap(),
            ),
        ],
        2023 => vec![RawHoliday::national(
            "coronation",
            "Bank holiday for the coronation of King Charles III",
            NaiveDate::from_ymd_opt(2023, 5, 8).unwrap(),
        )],
        _ => Vec::new(),
    }
}

fn gb(year: i32, region: Option<&str>) -> Vec<RawHoliday> {
    use Weekday::*;
    let easter = easter(year);
    let mut h = Vec::new();
    match region {
        Some("GB-SCT") => {
            h.push(gb_observed(
                year,
                1,
                1,
                "new-year",
                "New Year's Day",
                "monday",
            ));
            h.push(gb_observed(year, 1, 2, "jan2", "2nd January", "jan2"));
            h.push(gb_observed(
                year,
                11,
                30,
                "st-andrew",
                "St Andrew's Day",
                "monday",
            ));
            h.push(gb_observed(
                year,
                12,
                25,
                "christmas",
                "Christmas Day",
                "christmas",
            ));
            h.push(gb_observed(year, 12, 26, "boxing", "Boxing Day", "boxing"));
            h.push(RawHoliday::national(
                "good-friday",
                "Good Friday",
                easter - Duration::days(2),
            ));
            h.push(gb_early_may(year));
            h.push(RawHoliday::national(
                "spring",
                "Spring bank holiday",
                last_weekday(year, 5, Mon),
            ));
            h.push(RawHoliday::national(
                "summer",
                "Summer bank holiday",
                nth_weekday(year, 8, Mon, 1),
            ));
        }
        Some("GB-NIR") => {
            h.push(gb_observed(
                year,
                1,
                1,
                "new-year",
                "New Year's Day",
                "monday",
            ));
            h.push(gb_observed(
                year,
                3,
                17,
                "st-patrick",
                "St Patrick's Day",
                "monday",
            ));
            h.push(gb_observed(
                year,
                7,
                12,
                "boyne",
                "Battle of the Boyne (Orangemen's Day)",
                "monday",
            ));
            h.push(gb_observed(
                year,
                12,
                25,
                "christmas",
                "Christmas Day",
                "christmas",
            ));
            h.push(gb_observed(year, 12, 26, "boxing", "Boxing Day", "boxing"));
            h.push(RawHoliday::national(
                "good-friday",
                "Good Friday",
                easter - Duration::days(2),
            ));
            h.push(RawHoliday::national(
                "easter-monday",
                "Easter Monday",
                easter + Duration::days(1),
            ));
            h.push(gb_early_may(year));
            h.push(RawHoliday::national(
                "spring",
                "Spring bank holiday",
                last_weekday(year, 5, Mon),
            ));
            h.push(RawHoliday::national(
                "summer",
                "Summer bank holiday",
                last_weekday(year, 8, Mon),
            ));
        }
        _ => {
            // England & Wales (default).
            h.push(gb_observed(
                year,
                1,
                1,
                "new-year",
                "New Year's Day",
                "monday",
            ));
            h.push(gb_observed(
                year,
                12,
                25,
                "christmas",
                "Christmas Day",
                "christmas",
            ));
            h.push(gb_observed(year, 12, 26, "boxing", "Boxing Day", "boxing"));
            h.push(RawHoliday::national(
                "good-friday",
                "Good Friday",
                easter - Duration::days(2),
            ));
            h.push(RawHoliday::national(
                "easter-monday",
                "Easter Monday",
                easter + Duration::days(1),
            ));
            h.push(gb_early_may(year));
            h.push(RawHoliday::national(
                "spring",
                "Spring bank holiday",
                last_weekday(year, 5, Mon),
            ));
            h.push(RawHoliday::national(
                "summer",
                "Summer bank holiday",
                last_weekday(year, 8, Mon),
            ));
        }
    }
    h.extend(gb_one_offs(year));
    h
}

// ---------------------------------------------------------------------------
// Germany
// ---------------------------------------------------------------------------

/// Day of Repentance and Prayer: the Wednesday after 15 November.
fn repentance_day(year: i32) -> NaiveDate {
    let nov15 = NaiveDate::from_ymd_opt(year, 11, 15).unwrap();
    next_weekday(nov15, Weekday::Wed)
}

fn de(year: i32, region: Option<&str>) -> Vec<RawHoliday> {
    let easter = easter(year);
    let mut h = vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        RawHoliday::national("ascension", "Ascension Day", easter + Duration::days(39)),
        RawHoliday::national("whit-monday", "Whit Monday", easter + Duration::days(50)),
        fixed(year, 5, 1, "labour", "Labour Day"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "christmas-2", "Second Christmas Day"),
    ];
    // Unity Day was 17 June from 1954 to 1990, 3 October since.
    if (1954..=1990).contains(&year) {
        h.push(fixed(year, 6, 17, "unity", "German Unity Day"));
    } else {
        h.push(fixed(year, 10, 3, "unity", "German Unity Day"));
    }
    // National Day of Repentance and Prayer, 1990-1994 only.
    if (1990..=1994).contains(&year) {
        h.push(RawHoliday::national(
            "repentance",
            "Day of Repentance and Prayer",
            repentance_day(year),
        ));
    }
    // Reformation Day was a one-off national holiday in 2017.
    if year == 2017 {
        h.push(fixed(year, 10, 31, "reformation", "Reformation Day"));
    }
    if let Some(r) = region {
        h.extend(de_region(year, r, easter));
    }
    h
}

fn de_region(year: i32, region: &str, easter: NaiveDate) -> Vec<RawHoliday> {
    let reg = |key: &'static str, name: &'static str, date: NaiveDate| {
        RawHoliday::regional(key, name, date, region)
    };
    let fixed_reg = |month: u32, day: u32, key: &'static str, name: &'static str| {
        reg(
            key,
            name,
            NaiveDate::from_ymd_opt(year, month, day).unwrap(),
        )
    };
    match region {
        "DE-BW" => vec![
            fixed_reg(1, 6, "epiphany", "Epiphany"),
            reg(
                "corpus-christi",
                "Corpus Christi",
                easter + Duration::days(60),
            ),
            fixed_reg(11, 1, "all-saints", "All Saints' Day"),
        ],
        "DE-BY" => vec![
            fixed_reg(1, 6, "epiphany", "Epiphany"),
            reg(
                "corpus-christi",
                "Corpus Christi",
                easter + Duration::days(60),
            ),
            fixed_reg(11, 1, "all-saints", "All Saints' Day"),
            fixed_reg(8, 15, "assumption", "Assumption Day"),
        ],
        "DE-BE" => {
            let mut v = Vec::new();
            if year >= 2019 {
                v.push(fixed_reg(3, 8, "womens-day", "International Women's Day"));
            }
            v
        }
        "DE-BB" => {
            let mut v = vec![
                reg("easter-sunday", "Easter Sunday", easter),
                reg("whit-sunday", "Whit Sunday", easter + Duration::days(49)),
            ];
            if year >= 1991 {
                v.push(fixed_reg(10, 31, "reformation", "Reformation Day"));
            }
            v
        }
        "DE-HB" | "DE-HH" | "DE-NI" | "DE-SH" => {
            if year >= 2017 {
                vec![fixed_reg(10, 31, "reformation", "Reformation Day")]
            } else {
                Vec::new()
            }
        }
        "DE-HE" => vec![
            reg("easter-sunday", "Easter Sunday", easter),
            reg("whit-sunday", "Whit Sunday", easter + Duration::days(49)),
            reg(
                "corpus-christi",
                "Corpus Christi",
                easter + Duration::days(60),
            ),
        ],
        "DE-MV" => {
            let mut v = Vec::new();
            if year >= 1990 {
                v.push(fixed_reg(10, 31, "reformation", "Reformation Day"));
            }
            if year >= 2023 {
                v.push(fixed_reg(3, 8, "womens-day", "International Women's Day"));
            }
            v
        }
        "DE-NW" | "DE-RP" => vec![
            reg(
                "corpus-christi",
                "Corpus Christi",
                easter + Duration::days(60),
            ),
            fixed_reg(11, 1, "all-saints", "All Saints' Day"),
        ],
        "DE-SL" => vec![
            reg(
                "corpus-christi",
                "Corpus Christi",
                easter + Duration::days(60),
            ),
            fixed_reg(11, 1, "all-saints", "All Saints' Day"),
            fixed_reg(8, 15, "assumption", "Assumption Day"),
        ],
        "DE-SN" => {
            let mut v = Vec::new();
            if year >= 1990 {
                v.push(fixed_reg(10, 31, "reformation", "Reformation Day"));
            }
            if year > 1994 {
                v.push(reg(
                    "repentance",
                    "Day of Repentance and Prayer",
                    repentance_day(year),
                ));
            }
            v
        }
        "DE-ST" => {
            let mut v = Vec::new();
            if year >= 1990 {
                v.push(fixed_reg(10, 31, "reformation", "Reformation Day"));
            }
            if year >= 1991 {
                v.push(fixed_reg(1, 6, "epiphany", "Epiphany"));
            }
            v
        }
        "DE-TH" => {
            let mut v = Vec::new();
            if year >= 1990 {
                v.push(fixed_reg(10, 31, "reformation", "Reformation Day"));
            }
            if year >= 2019 {
                v.push(fixed_reg(9, 20, "childrens-day", "World Children's Day"));
            }
            v
        }
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// France
// ---------------------------------------------------------------------------

fn fr(year: i32, region: Option<&str>) -> Vec<RawHoliday> {
    let easter = easter(year);
    let mut h = vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        fixed(year, 5, 1, "labour", "Labour Day"),
        fixed(year, 5, 8, "victory", "Victory Day"),
        RawHoliday::national("ascension", "Ascension Day", easter + Duration::days(39)),
        RawHoliday::national("whit-monday", "Whit Monday", easter + Duration::days(50)),
        fixed(year, 7, 14, "bastille", "Bastille Day"),
        fixed(year, 8, 15, "assumption", "Assumption Day"),
        fixed(year, 11, 1, "all-saints", "All Saints' Day"),
        fixed(year, 11, 11, "armistice", "Armistice Day"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
    ];
    if let Some(r) = region {
        // Alsace-Moselle keeps Good Friday and St Stephen's Day; the
        // overseas departments mark the abolition of slavery.
        let national_reg = |key: &'static str, name: &'static str, date: NaiveDate| RawHoliday {
            key,
            name: name.to_string(),
            date,
            holiday_type: HolidayType::National,
            region: Some(r.to_string()),
        };
        match r {
            "FR-57" | "FR-67" | "FR-68" => {
                h.push(national_reg(
                    "good-friday",
                    "Good Friday",
                    easter - Duration::days(2),
                ));
                h.push(national_reg(
                    "st-stephen",
                    "St Stephen's Day",
                    NaiveDate::from_ymd_opt(year, 12, 26).unwrap(),
                ));
            }
            "FR-971" | "FR-MF" => h.push(national_reg(
                "abolition",
                "Abolition of Slavery",
                NaiveDate::from_ymd_opt(year, 5, 27).unwrap(),
            )),
            "FR-972" => h.push(national_reg(
                "abolition",
                "Abolition of Slavery",
                NaiveDate::from_ymd_opt(year, 5, 22).unwrap(),
            )),
            "FR-973" => h.push(national_reg(
                "abolition",
                "Abolition of Slavery",
                NaiveDate::from_ymd_opt(year, 6, 10).unwrap(),
            )),
            "FR-974" => h.push(national_reg(
                "abolition",
                "Abolition of Slavery",
                NaiveDate::from_ymd_opt(year, 12, 20).unwrap(),
            )),
            "FR-976" => h.push(national_reg(
                "abolition",
                "Abolition of Slavery",
                NaiveDate::from_ymd_opt(year, 4, 27).unwrap(),
            )),
            "FR-BL" => h.push(national_reg(
                "abolition",
                "Abolition of Slavery",
                NaiveDate::from_ymd_opt(year, 10, 9).unwrap(),
            )),
            _ => {}
        }
    }
    h
}

// ---------------------------------------------------------------------------
// Netherlands
// ---------------------------------------------------------------------------

fn nl(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    // King's Day moves to Saturday when 27 April is a Sunday.
    let mut kings = NaiveDate::from_ymd_opt(year, 4, 27).unwrap();
    if kings.weekday() == Weekday::Sun {
        kings -= Duration::days(1);
    }
    let mut h = vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        RawHoliday::national("easter-sunday", "Easter Sunday", easter),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        RawHoliday::national("kings-day", "King's Day", kings),
        RawHoliday::national("ascension", "Ascension Day", easter + Duration::days(39)),
        RawHoliday::national("whit-sunday", "Whit Sunday", easter + Duration::days(49)),
        RawHoliday::national("whit-monday", "Whit Monday", easter + Duration::days(50)),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "boxing", "Boxing Day"),
    ];
    // Liberation Day is a public holiday every five years.
    if year % 5 == 0 {
        h.push(fixed(year, 5, 5, "liberation", "Liberation Day"));
    }
    h
}

// ---------------------------------------------------------------------------
// Canada
// ---------------------------------------------------------------------------

fn ca(year: i32) -> Vec<RawHoliday> {
    use Weekday::*;
    let easter = easter(year);
    // Victoria Day: the Monday preceding 25 May. When 25 May is
    // itself a Monday, the preceding Monday is a week earlier.
    let mut victoria = NaiveDate::from_ymd_opt(year, 5, 25).unwrap() - Duration::days(1);
    while victoria.weekday() != Mon {
        victoria -= Duration::days(1);
    }
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        RawHoliday::national("victoria", "Victoria Day", victoria),
        fixed(year, 7, 1, "canada", "Canada Day"),
        RawHoliday::national("civic", "Civic Holiday", nth_weekday(year, 8, Mon, 1)),
        RawHoliday::national("labour", "Labour Day", nth_weekday(year, 9, Mon, 1)),
        fixed(
            year,
            9,
            30,
            "truth-reconciliation",
            "National Day for Truth and Reconciliation",
        ),
        RawHoliday::national(
            "thanksgiving",
            "Thanksgiving",
            nth_weekday(year, 10, Mon, 2),
        ),
        fixed(year, 11, 11, "remembrance", "Remembrance Day"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "boxing", "Boxing Day"),
    ]
}

// ---------------------------------------------------------------------------
// Australia
// ---------------------------------------------------------------------------

/// "King's Birthday" from 2023 (2022 in Western Australia), before that
/// "Queen's Birthday".
fn sovereign_name(year: i32, region: &str) -> &'static str {
    let change_year = if region == "wa" { 2022 } else { 2023 };
    if year >= change_year {
        "King's Birthday"
    } else {
        "Queen's Birthday"
    }
}

/// Friday before the AFL Grand Final (Victoria, from 2015).
fn afl_friday(year: i32) -> Option<NaiveDate> {
    if year < 2015 {
        return None;
    }
    Some(match year {
        2015 => NaiveDate::from_ymd_opt(2015, 10, 2).unwrap(),
        2020 => NaiveDate::from_ymd_opt(2020, 10, 23).unwrap(),
        2022 => NaiveDate::from_ymd_opt(2022, 9, 23).unwrap(),
        _ => last_weekday(year, 9, Weekday::Fri),
    })
}

fn au(year: i32, region: Option<&str>) -> Vec<RawHoliday> {
    use Weekday::*;
    let easter = easter(year);
    let mut h = vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        fixed(year, 1, 26, "australia", "Australia Day"),
        fixed(year, 4, 25, "anzac", "ANZAC Day"),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "boxing", "Boxing Day"),
    ];
    if let Some(r) = region {
        let reg = |key: &'static str, name: &'static str, date: NaiveDate| {
            RawHoliday::regional(key, name, date, r)
        };
        let easter_sat = easter - Duration::days(1);
        match r {
            "act" => {
                h.push(reg(
                    "canberra",
                    "Canberra Day",
                    nth_weekday(year, 3, Mon, 2),
                ));
                h.push(reg("easter-saturday", "Easter Saturday", easter_sat));
                h.push(reg("easter-sunday", "Easter Sunday", easter));
                h.push(reg(
                    "reconciliation",
                    "Reconciliation Day",
                    first_weekday_on_or_after(NaiveDate::from_ymd_opt(year, 5, 27).unwrap(), Mon),
                ));
                h.push(reg(
                    "sovereign",
                    sovereign_name(year, r),
                    nth_weekday(year, 6, Mon, 2),
                ));
                h.push(reg("labour", "Labour Day", nth_weekday(year, 10, Mon, 1)));
            }
            "nsw" => {
                h.push(reg("easter-saturday", "Easter Saturday", easter_sat));
                h.push(reg("easter-sunday", "Easter Sunday", easter));
                h.push(reg(
                    "sovereign",
                    sovereign_name(year, r),
                    nth_weekday(year, 6, Mon, 2),
                ));
                h.push(reg("labour", "Labour Day", nth_weekday(year, 10, Mon, 1)));
            }
            "nt" => {
                h.push(reg("easter-saturday", "Easter Saturday", easter_sat));
                h.push(reg("may-day", "May Day", nth_weekday(year, 5, Mon, 1)));
                h.push(reg("picnic", "Picnic Day", nth_weekday(year, 8, Mon, 1)));
            }
            "qld" => {
                h.push(reg(
                    "day-after-good-friday",
                    "The day after Good Friday",
                    easter_sat,
                ));
                h.push(reg("easter-sunday", "Easter Sunday", easter));
                h.push(reg("labour", "Labour Day", nth_weekday(year, 5, Mon, 1)));
                h.push(reg(
                    "sovereign",
                    sovereign_name(year, r),
                    nth_weekday(year, 10, Mon, 1),
                ));
            }
            "sa" => {
                let adelaide = if year < 2006 {
                    nth_weekday(year, 5, Mon, 3)
                } else {
                    nth_weekday(year, 3, Mon, 2)
                };
                h.push(reg("adelaide-cup", "Adelaide Cup Day", adelaide));
                h.push(reg(
                    "day-after-good-friday",
                    "The day after Good Friday",
                    easter_sat,
                ));
                h.push(reg(
                    "sovereign",
                    sovereign_name(year, r),
                    nth_weekday(year, 6, Mon, 2),
                ));
                h.push(reg("labour", "Labour Day", nth_weekday(year, 10, Mon, 1)));
            }
            "tas" => {
                h.push(reg(
                    "eight-hours",
                    "Eight Hours Day",
                    nth_weekday(year, 3, Mon, 2),
                ));
                h.push(reg(
                    "sovereign",
                    sovereign_name(year, r),
                    nth_weekday(year, 6, Mon, 2),
                ));
            }
            "vic" => {
                h.push(reg("labour", "Labour Day", nth_weekday(year, 3, Mon, 2)));
                h.push(reg(
                    "saturday-before-easter",
                    "Saturday before Easter Sunday",
                    easter_sat,
                ));
                h.push(reg("easter-sunday", "Easter Sunday", easter));
                h.push(reg(
                    "sovereign",
                    sovereign_name(year, r),
                    nth_weekday(year, 6, Mon, 2),
                ));
                if let Some(d) = afl_friday(year) {
                    h.push(reg("afl-friday", "Friday before AFL Grand Final", d));
                }
                h.push(reg(
                    "melbourne-cup",
                    "Melbourne Cup",
                    nth_weekday(year, 11, Tue, 1),
                ));
            }
            "wa" => {
                h.push(reg("labour", "Labour Day", nth_weekday(year, 3, Mon, 1)));
                h.push(reg("easter-sunday", "Easter Sunday", easter));
                h.push(reg(
                    "wa-day",
                    "Western Australia Day",
                    nth_weekday(year, 6, Mon, 1),
                ));
                h.push(reg(
                    "sovereign",
                    sovereign_name(year, r),
                    last_weekday(year, 9, Mon),
                ));
            }
            _ => {}
        }
    }
    h
}

// ---------------------------------------------------------------------------
// Japan
// ---------------------------------------------------------------------------

/// Equinox day estimate, valid 1980-2099; outside that range the
/// formula can leave the month, in which case there is no equinox
/// holiday to add. Mirrors the upstream formula exactly.
fn equinox(year: i32, month: u32, base: f64) -> Option<NaiveDate> {
    let y = (year - 1980) as f64;
    let day = (base + 0.242194 * y - (y / 4.0).floor()).floor() as i32;
    NaiveDate::from_ymd_opt(year, month, day as u32)
}

fn jp(year: i32) -> Vec<RawHoliday> {
    use Weekday::*;
    let mut h = vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        fixed(year, 2, 11, "foundation", "National Foundation Day"),
        fixed(year, 4, 29, "showa", "Showa Day"),
        fixed(year, 5, 3, "constitution", "Constitution Memorial Day"),
        fixed(year, 5, 4, "greenery", "Greenery Day"),
        fixed(year, 5, 5, "children", "Children's Day"),
        fixed(year, 11, 3, "culture", "Culture Day"),
        fixed(
            year,
            11,
            23,
            "labour-thanksgiving",
            "Labour Thanksgiving Day",
        ),
        RawHoliday::national(
            "coming-of-age",
            "Coming of Age Day",
            nth_weekday(year, 1, Mon, 2),
        ),
        RawHoliday::national(
            "respect-aged",
            "Respect for the Aged Day",
            nth_weekday(year, 9, Mon, 3),
        ),
    ];
    if let Some(d) = equinox(year, 3, 20.8431) {
        h.push(RawHoliday::national(
            "vernal-equinox",
            "Vernal Equinox Day",
            d,
        ));
    }
    if let Some(d) = equinox(year, 9, 23.2488) {
        h.push(RawHoliday::national(
            "autumnal-equinox",
            "Autumnal Equinox Day",
            d,
        ));
    }
    // Emperor's Birthday: 23 December up to 2018, none in 2019,
    // 23 February from 2020.
    match year {
        i32::MIN..=2018 => h.push(fixed(
            year,
            12,
            23,
            "emperors-birthday",
            "Emperor's Birthday",
        )),
        2019 => {}
        _ => h.push(fixed(
            year,
            2,
            23,
            "emperors-birthday",
            "Emperor's Birthday",
        )),
    }
    // Marine Day: moved for the Tokyo Olympics in 2020 and 2021.
    let marine = match year {
        2020 => NaiveDate::from_ymd_opt(2020, 7, 23).unwrap(),
        2021 => NaiveDate::from_ymd_opt(2021, 7, 22).unwrap(),
        _ => nth_weekday(year, 7, Mon, 3),
    };
    h.push(RawHoliday::national("marine", "Marine Day", marine));
    // Sports Day (Health and Sports Day before 2020), also moved in 2020/2021.
    let (sports_key, sports_name, sports_date) = match year {
        2020 => (
            "sports",
            "Sports Day",
            NaiveDate::from_ymd_opt(2020, 7, 24).unwrap(),
        ),
        2021 => (
            "sports",
            "Sports Day",
            NaiveDate::from_ymd_opt(2021, 7, 23).unwrap(),
        ),
        y if y >= 2020 => ("sports", "Sports Day", nth_weekday(year, 10, Mon, 2)),
        _ => (
            "sports-old",
            "Health and Sports Day",
            nth_weekday(year, 10, Mon, 2),
        ),
    };
    h.push(RawHoliday::national(sports_key, sports_name, sports_date));
    // Mountain Day, from 2016; moved for the Olympics in 2020 and 2021.
    if year >= 2016 {
        let mountain = match year {
            2020 => NaiveDate::from_ymd_opt(2020, 8, 10).unwrap(),
            2021 => NaiveDate::from_ymd_opt(2021, 8, 8).unwrap(),
            _ => NaiveDate::from_ymd_opt(year, 8, 11).unwrap(),
        };
        h.push(RawHoliday::national("mountain", "Mountain Day", mountain));
    }
    // One-off enthronement holidays in 2019.
    if year == 2019 {
        h.push(fixed(
            year,
            5,
            1,
            "enthronement",
            "Emperor's Enthronement Day",
        ));
        h.push(fixed(
            year,
            10,
            22,
            "enthronement-ceremony",
            "Enthronement Ceremony Day",
        ));
    }
    // Extra days the law adds: a weekday sandwiched between two
    // holidays becomes a holiday, and a holiday on a Sunday moves to
    // the next free weekday.
    h.extend(jp_additional(&h));
    h
}

/// Citizen's holidays (a day between two holidays) and substitute
/// holidays (a Sunday holiday moves to the next free weekday).
fn jp_additional(base: &[RawHoliday]) -> Vec<RawHoliday> {
    let mut occupied: Vec<NaiveDate> = base.iter().map(|h| h.date).collect();
    let mut extra = Vec::new();
    let mut sorted: Vec<&RawHoliday> = base.iter().collect();
    sorted.sort_by_key(|h| h.date);
    for h in &sorted {
        let Some(between) = h.date.checked_add_signed(Duration::days(1)) else {
            continue;
        };
        if between.weekday() == Weekday::Sun || occupied.contains(&between) {
            continue;
        }
        let Some(after) = between.checked_add_signed(Duration::days(1)) else {
            continue;
        };
        if !occupied.contains(&after) {
            continue;
        }
        occupied.push(between);
        extra.push(RawHoliday::observed(
            "citizens",
            "Citizen's Holiday",
            between,
        ));
    }
    for h in &sorted {
        if h.date.weekday() != Weekday::Sun {
            continue;
        }
        let Some(mut sub) = h.date.checked_add_signed(Duration::days(1)) else {
            continue;
        };
        while occupied.contains(&sub) {
            match sub.checked_add_signed(Duration::days(1)) {
                Some(next) => sub = next,
                None => break,
            }
        }
        if occupied.contains(&sub) {
            continue;
        }
        occupied.push(sub);
        extra.push(RawHoliday::observed(
            "substitute",
            "Substitute Holiday",
            sub,
        ));
    }
    extra
}

// ---------------------------------------------------------------------------
// Belgium
// ---------------------------------------------------------------------------

fn be(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        fixed(year, 5, 1, "labour", "Labour Day"),
        RawHoliday::national("ascension", "Ascension Day", easter + Duration::days(39)),
        RawHoliday::national("whit-monday", "Whit Monday", easter + Duration::days(50)),
        fixed(year, 7, 21, "national-day", "Belgian National Day"),
        fixed(year, 8, 15, "assumption", "Assumption Day"),
        fixed(year, 11, 1, "all-saints", "All Saints' Day"),
        fixed(year, 11, 11, "armistice", "Armistice Day"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
    ]
}

// ---------------------------------------------------------------------------
// Spain (national holidays only; regions add their own)
// ---------------------------------------------------------------------------

fn es(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        fixed(year, 1, 6, "epiphany", "Epiphany"),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        fixed(year, 5, 1, "labour", "Labour Day"),
        fixed(year, 8, 15, "assumption", "Assumption Day"),
        fixed(year, 10, 12, "national-day", "National Day"),
        fixed(year, 11, 1, "all-saints", "All Saints' Day"),
        fixed(year, 12, 6, "constitution", "Constitution Day"),
        fixed(year, 12, 8, "immaculate", "Immaculate Conception"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
    ]
}

// ---------------------------------------------------------------------------
// Italy
// ---------------------------------------------------------------------------

fn it(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        fixed(year, 1, 6, "epiphany", "Epiphany"),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        fixed(year, 4, 25, "liberation", "Liberation Day"),
        fixed(year, 5, 1, "labour", "Labour Day"),
        fixed(year, 6, 2, "republic", "Republic Day"),
        fixed(year, 8, 15, "assumption", "Assumption Day"),
        fixed(year, 11, 1, "all-saints", "All Saints' Day"),
        fixed(year, 12, 8, "immaculate", "Immaculate Conception"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "st-stephen", "St Stephen's Day"),
    ]
}

// ---------------------------------------------------------------------------
// Ireland
// ---------------------------------------------------------------------------

fn ie(year: i32) -> Vec<RawHoliday> {
    use Weekday::*;
    let easter = easter(year);
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        fixed(year, 3, 17, "st-patrick", "St Patrick's Day"),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        RawHoliday::national("may-bank", "May Bank Holiday", nth_weekday(year, 5, Mon, 1)),
        RawHoliday::national(
            "june-bank",
            "June Bank Holiday",
            nth_weekday(year, 6, Mon, 1),
        ),
        RawHoliday::national(
            "august-bank",
            "August Bank Holiday",
            nth_weekday(year, 8, Mon, 1),
        ),
        RawHoliday::national(
            "october-bank",
            "October Bank Holiday",
            last_weekday(year, 10, Mon),
        ),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "st-stephen", "St Stephen's Day"),
    ]
}

// ---------------------------------------------------------------------------
// Austria
// ---------------------------------------------------------------------------

fn at(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        fixed(year, 1, 6, "epiphany", "Epiphany"),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        fixed(year, 5, 1, "labour", "Labour Day"),
        RawHoliday::national("ascension", "Ascension Day", easter + Duration::days(39)),
        RawHoliday::national("whit-monday", "Whit Monday", easter + Duration::days(50)),
        RawHoliday::national(
            "corpus-christi",
            "Corpus Christi",
            easter + Duration::days(60),
        ),
        fixed(year, 8, 15, "assumption", "Assumption Day"),
        fixed(year, 10, 26, "national-day", "National Day"),
        fixed(year, 11, 1, "all-saints", "All Saints' Day"),
        fixed(year, 12, 8, "immaculate", "Immaculate Conception"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "st-stephen", "St Stephen's Day"),
    ]
}

// ---------------------------------------------------------------------------
// Switzerland: only the four federal holidays. The cantons set the
// rest, and cantonal regions are not built yet (see Limitations).
// ---------------------------------------------------------------------------

fn ch(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        RawHoliday::national("ascension", "Ascension Day", easter + Duration::days(39)),
        fixed(year, 8, 1, "national-day", "Swiss National Day"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
    ]
}

// ---------------------------------------------------------------------------
// Sweden
// ---------------------------------------------------------------------------

fn se(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        fixed(year, 1, 6, "epiphany", "Epiphany"),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        RawHoliday::national("easter-sunday", "Easter Sunday", easter),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        fixed(year, 5, 1, "labour", "Labour Day"),
        RawHoliday::national("ascension", "Ascension Day", easter + Duration::days(39)),
        fixed(year, 6, 6, "national-day", "National Day"),
        RawHoliday::national(
            "midsummer",
            "Midsummer Day",
            saturday_in_week(NaiveDate::from_ymd_opt(year, 6, 20).unwrap()),
        ),
        RawHoliday::national(
            "all-saints",
            "All Saints' Day",
            saturday_in_week(NaiveDate::from_ymd_opt(year, 10, 31).unwrap()),
        ),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "boxing", "Boxing Day"),
    ]
}

// ---------------------------------------------------------------------------
// Norway: no holiday ever moves when it falls on a weekend.
// ---------------------------------------------------------------------------

fn no(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        RawHoliday::national(
            "maundy-thursday",
            "Maundy Thursday",
            easter - Duration::days(3),
        ),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        RawHoliday::national("easter-sunday", "Easter Sunday", easter),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        fixed(year, 5, 1, "labour", "Labour Day"),
        fixed(year, 5, 17, "constitution", "Constitution Day"),
        RawHoliday::national("ascension", "Ascension Day", easter + Duration::days(39)),
        RawHoliday::national("whit-sunday", "Whit Sunday", easter + Duration::days(49)),
        RawHoliday::national("whit-monday", "Whit Monday", easter + Duration::days(50)),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "boxing", "Boxing Day"),
    ]
}

// ---------------------------------------------------------------------------
// Denmark: Great Prayer Day was abolished from 2024.
// ---------------------------------------------------------------------------

fn dk(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    let mut h = vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        RawHoliday::national(
            "maundy-thursday",
            "Maundy Thursday",
            easter - Duration::days(3),
        ),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        RawHoliday::national("easter-sunday", "Easter Sunday", easter),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        RawHoliday::national("ascension", "Ascension Day", easter + Duration::days(39)),
        RawHoliday::national("whit-sunday", "Whit Sunday", easter + Duration::days(49)),
        RawHoliday::national("whit-monday", "Whit Monday", easter + Duration::days(50)),
        fixed(year, 12, 24, "christmas-eve", "Christmas Eve"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "boxing", "Boxing Day"),
    ];
    if year < 2024 {
        h.push(RawHoliday::national(
            "great-prayer",
            "Great Prayer Day",
            easter + Duration::days(26),
        ));
    }
    h
}

// ---------------------------------------------------------------------------
// Finland
// ---------------------------------------------------------------------------

fn fi(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        fixed(year, 1, 6, "epiphany", "Epiphany"),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        RawHoliday::national("easter-sunday", "Easter Sunday", easter),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        fixed(year, 5, 1, "labour", "Labour Day"),
        RawHoliday::national("ascension", "Ascension Day", easter + Duration::days(39)),
        RawHoliday::national(
            "midsummer",
            "Midsummer Day",
            saturday_in_week(NaiveDate::from_ymd_opt(year, 6, 20).unwrap()),
        ),
        RawHoliday::national(
            "all-saints",
            "All Saints' Day",
            saturday_in_week(NaiveDate::from_ymd_opt(year, 10, 31).unwrap()),
        ),
        fixed(year, 12, 6, "independence", "Independence Day"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "boxing", "Boxing Day"),
    ]
}

// ---------------------------------------------------------------------------
// Portugal (national holidays only; the 308 municipalities are regions
// upstream and are not built yet)
// ---------------------------------------------------------------------------

fn pt(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        RawHoliday::national("easter-sunday", "Easter Sunday", easter),
        fixed(year, 4, 25, "liberty", "Liberty Day"),
        fixed(year, 5, 1, "labour", "Labour Day"),
        RawHoliday::national(
            "corpus-christi",
            "Corpus Christi",
            easter + Duration::days(60),
        ),
        fixed(year, 6, 10, "portugal-day", "Portugal Day"),
        fixed(year, 8, 15, "assumption", "Assumption Day"),
        fixed(year, 10, 5, "republic", "Republic Day"),
        fixed(year, 11, 1, "all-saints", "All Saints' Day"),
        fixed(
            year,
            12,
            1,
            "restoration",
            "Restoration of Independence Day",
        ),
        fixed(year, 12, 8, "immaculate", "Immaculate Conception"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
    ]
}

// ---------------------------------------------------------------------------
// Poland
// ---------------------------------------------------------------------------

fn pl(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        fixed(year, 1, 6, "epiphany", "Epiphany"),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        fixed(year, 5, 1, "labour", "Labour Day"),
        fixed(year, 5, 3, "constitution", "Constitution Day"),
        RawHoliday::national(
            "corpus-christi",
            "Corpus Christi",
            easter + Duration::days(60),
        ),
        fixed(year, 8, 15, "assumption", "Assumption Day"),
        fixed(year, 11, 1, "all-saints", "All Saints' Day"),
        fixed(year, 11, 11, "independence", "Independence Day"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "boxing", "Boxing Day"),
    ]
}

// ---------------------------------------------------------------------------
// Czechia
// ---------------------------------------------------------------------------

fn cz(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        fixed(year, 5, 1, "labour", "Labour Day"),
        fixed(year, 5, 8, "liberation", "Liberation Day"),
        fixed(
            year,
            7,
            5,
            "cyril-methodius",
            "Saints Cyril and Methodius Day",
        ),
        fixed(year, 7, 6, "jan-hus", "Jan Hus Day"),
        fixed(year, 9, 28, "wenceslas", "St Wenceslas Day"),
        fixed(
            year,
            10,
            28,
            "independent-state",
            "Independent Czechoslovak State Day",
        ),
        fixed(
            year,
            11,
            17,
            "freedom-democracy",
            "Struggle for Freedom and Democracy Day",
        ),
        fixed(year, 12, 24, "christmas-eve", "Christmas Eve"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "boxing", "Boxing Day"),
    ]
}

// ---------------------------------------------------------------------------
// Greece: Orthodox Easter and its own Labour Day move rule.
// ---------------------------------------------------------------------------

fn gr(year: i32) -> Vec<RawHoliday> {
    let easter = orthodox(year);
    let holy = [
        easter - Duration::days(4), // Holy Wednesday
        easter - Duration::days(3), // Holy Thursday
        easter - Duration::days(2), // Good Friday
        easter - Duration::days(1), // Holy Saturday
        easter,
        easter + Duration::days(1), // Easter Monday
    ];
    let mut labour = NaiveDate::from_ymd_opt(year, 5, 1).unwrap();
    if holy.contains(&labour) {
        labour = easter + Duration::days(2);
    }
    if labour.weekday() == Weekday::Sun {
        labour += Duration::days(1);
    }
    vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        fixed(year, 1, 6, "epiphany", "Epiphany"),
        RawHoliday::national("clean-monday", "Clean Monday", easter - Duration::days(48)),
        fixed(year, 3, 25, "independence", "Independence Day"),
        RawHoliday::national("labour", "Labour Day", labour),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        RawHoliday::national("easter-sunday", "Easter Sunday", easter),
        RawHoliday::national("easter-monday", "Easter Monday", easter + Duration::days(1)),
        RawHoliday::national("whit-monday", "Whit Monday", easter + Duration::days(50)),
        fixed(year, 8, 15, "assumption", "Assumption Day"),
        fixed(year, 10, 28, "ohi", "Ohi Day"),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
        fixed(year, 12, 26, "boxing", "Boxing Day"),
    ]
}

// ---------------------------------------------------------------------------
// New Zealand: Mondayisation rules and the Matariki table (Te Papa,
// 2022-2052). Outside the table there is no Matariki holiday.
// ---------------------------------------------------------------------------

fn matariki(year: i32) -> Option<NaiveDate> {
    let s = match year {
        2022 => "2022-06-24",
        2023 => "2023-07-14",
        2024 => "2024-06-28",
        2025 => "2025-06-20",
        2026 => "2026-07-10",
        2027 => "2027-06-25",
        2028 => "2028-07-14",
        2029 => "2029-07-06",
        2030 => "2030-06-21",
        2031 => "2031-07-11",
        2032 => "2032-07-02",
        2033 => "2033-06-24",
        2034 => "2034-07-07",
        2035 => "2035-06-29",
        2036 => "2036-07-18",
        2037 => "2037-07-10",
        2038 => "2038-06-25",
        2039 => "2039-07-15",
        2040 => "2040-07-06",
        2041 => "2041-07-19",
        2042 => "2042-07-11",
        2043 => "2043-07-03",
        2044 => "2044-06-24",
        2045 => "2045-07-07",
        2046 => "2046-06-29",
        2047 => "2047-07-19",
        2048 => "2048-07-03",
        2049 => "2049-06-25",
        2050 => "2050-07-15",
        2051 => "2051-06-30",
        2052 => "2052-06-21",
        _ => return None,
    };
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

fn nz(year: i32) -> Vec<RawHoliday> {
    use Weekday::*;
    let easter = easter(year);
    let mut h = Vec::new();
    // Mondayised fixed holidays. The observed name carries the
    // "(Mondayisation)" suffix, as upstream does.
    let mondayised = |key: &'static str, name: &'static str, date: NaiveDate, rule: &str| {
        let shifted = match rule {
            "christmas" => observed_christmas(date),
            "boxing" => observed_boxing(date),
            "jan2" => second_of_january(year),
            _ => weekend_to_next_monday(date),
        };
        match shifted {
            Some(d) => RawHoliday::national(key, &format!("{name} (Mondayisation)"), d),
            None => RawHoliday::national(key, name, date),
        }
    };
    h.push(mondayised(
        "new-year",
        "New Year's Day",
        NaiveDate::from_ymd_opt(year, 1, 1).unwrap(),
        "monday",
    ));
    h.push(mondayised(
        "day-after-new-year",
        "Day after New Year's Day",
        NaiveDate::from_ymd_opt(year, 1, 2).unwrap(),
        "jan2",
    ));
    h.push(mondayised(
        "waitangi",
        "Waitangi Day",
        NaiveDate::from_ymd_opt(year, 2, 6).unwrap(),
        "monday",
    ));
    h.push(mondayised(
        "anzac",
        "ANZAC Day",
        NaiveDate::from_ymd_opt(year, 4, 25).unwrap(),
        "monday",
    ));
    h.push(mondayised(
        "christmas",
        "Christmas Day",
        NaiveDate::from_ymd_opt(year, 12, 25).unwrap(),
        "christmas",
    ));
    h.push(mondayised(
        "boxing",
        "Boxing Day",
        NaiveDate::from_ymd_opt(year, 12, 26).unwrap(),
        "boxing",
    ));
    h.push(RawHoliday::national(
        "good-friday",
        "Good Friday",
        easter - Duration::days(2),
    ));
    h.push(RawHoliday::national(
        "easter-monday",
        "Easter Monday",
        easter + Duration::days(1),
    ));
    let sovereign = if year >= 2023 {
        "King's Birthday"
    } else {
        "Queen's Birthday"
    };
    h.push(RawHoliday::national(
        "sovereign",
        sovereign,
        nth_weekday(year, 6, Mon, 1),
    ));
    h.push(RawHoliday::national(
        "labour",
        "Labour Day",
        nth_weekday(year, 10, Mon, 4),
    ));
    if let Some(d) = matariki(year) {
        h.push(RawHoliday::national("matariki", "Matariki", d));
    }
    h
}

// ---------------------------------------------------------------------------
// South Africa: a fixed holiday on a Sunday is also observed the
// following Monday, as a separate "<name> Observed" holiday.
// ---------------------------------------------------------------------------

fn za(year: i32) -> Vec<RawHoliday> {
    let easter = easter(year);
    let fixed_list = [
        (1, 1, "new-year", "New Year's Day"),
        (3, 21, "human-rights", "Human Rights Day"),
        (4, 27, "freedom", "Freedom Day"),
        (5, 1, "workers", "Workers' Day"),
        (6, 16, "youth", "Youth Day"),
        (8, 9, "womens", "National Women's Day"),
        (9, 24, "heritage", "Heritage Day"),
        (12, 16, "reconciliation", "Day of Reconciliation"),
        (12, 25, "christmas", "Christmas Day"),
        (12, 26, "goodwill", "Day of Goodwill"),
    ];
    let mut h = Vec::new();
    for (month, day, key, name) in fixed_list {
        let date = NaiveDate::from_ymd_opt(year, month, day).unwrap();
        h.push(RawHoliday::national(key, name, date));
        if date.weekday() == Weekday::Sun {
            h.push(RawHoliday::national(
                key,
                &format!("{name} Observed"),
                date + Duration::days(1),
            ));
        }
    }
    h.push(RawHoliday::national(
        "good-friday",
        "Good Friday",
        easter - Duration::days(2),
    ));
    h.push(RawHoliday::national(
        "family-day",
        "Family Day",
        easter + Duration::days(1),
    ));
    h
}

// ---------------------------------------------------------------------------
// Brazil (national holidays; the 27 states add their own)
// ---------------------------------------------------------------------------

fn br(year: i32, region: Option<&str>) -> Vec<RawHoliday> {
    let easter = easter(year);
    let mut h = vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        RawHoliday::national("carnival", "Carnival", easter - Duration::days(47)),
        RawHoliday::national("good-friday", "Good Friday", easter - Duration::days(2)),
        fixed(year, 4, 21, "tiradentes", "Tiradentes Day"),
        fixed(year, 5, 1, "labour", "Labour Day"),
        RawHoliday::national(
            "corpus-christi",
            "Corpus Christi",
            easter + Duration::days(60),
        ),
        fixed(year, 9, 7, "independence", "Independence Day"),
        fixed(year, 10, 12, "aparecida", "Our Lady of Aparecida"),
        fixed(year, 11, 2, "all-souls", "All Souls' Day"),
        fixed(year, 11, 15, "republic", "Proclamation of the Republic"),
        fixed(
            year,
            11,
            20,
            "black-consciousness",
            "Black Consciousness Day",
        ),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
    ];
    if let Some(r) = region {
        h.extend(br_region(year, r, easter));
    }
    h
}

fn br_region(year: i32, region: &str, easter: NaiveDate) -> Vec<RawHoliday> {
    let reg = |key: &'static str, name: &'static str, date: NaiveDate| {
        RawHoliday::regional(key, name, date, region)
    };
    let f = |month: u32, day: u32, key: &'static str, name: &'static str| {
        reg(
            key,
            name,
            NaiveDate::from_ymd_opt(year, month, day).unwrap(),
        )
    };
    match region {
        "BR-AC" => vec![
            f(1, 23, "evangelical", "Evangelical Day"),
            f(6, 15, "acre", "Acre Anniversary"),
            f(9, 5, "amazonia", "Amazonia Day"),
            f(11, 17, "petropolis", "Treaty of Petrópolis"),
        ],
        "BR-AL" => vec![
            f(6, 24, "sao-joao", "São João"),
            f(6, 29, "sao-pedro", "São Pedro"),
            f(9, 16, "alagoas", "Political Emancipation of Alagoas"),
        ],
        "BR-AP" => vec![
            f(3, 19, "sao-jose", "São José"),
            f(7, 25, "sao-tiago", "São Tiago"),
            f(10, 5, "amapa", "Creation of the State of Amapá"),
        ],
        "BR-AM" => vec![
            f(9, 5, "amazonas", "Elevation of Amazonas to Province"),
            f(12, 8, "conceicao", "Our Lady of Conception"),
        ],
        "BR-BA" => vec![f(7, 2, "bahia", "Independence of Bahia")],
        "BR-CE" => vec![
            f(3, 19, "sao-jose", "São José"),
            f(3, 25, "ceara-abolition", "Abolition of Slavery in Ceará"),
        ],
        // 21 April (Foundation of Brasília) coincides with national
        // Tiradentes, so it is omitted to avoid a duplicate date.
        "BR-DF" => vec![f(11, 30, "evangelical", "Evangelical Day")],
        "BR-ES" => vec![reg(
            "penha",
            "Our Lady of Penha",
            easter + Duration::days(8),
        )],
        "BR-GO" => vec![
            f(5, 24, "auxiliadora", "Our Lady Auxiliadora"),
            f(7, 26, "santana", "Our Lady of Sant'Ana"),
            f(10, 24, "goiania", "Foundation Stone of Goiânia"),
        ],
        "BR-MA" => vec![
            f(7, 28, "maranhao", "Adhesion of Maranhão to Independence"),
            f(12, 8, "conceicao", "Our Lady of Conception"),
        ],
        "BR-MS" => vec![f(
            10,
            11,
            "ms-creation",
            "Creation of the State of Mato Grosso do Sul",
        )],
        "BR-PA" => vec![
            f(8, 15, "grao-para", "Adhesion of Grão-Pará to Independence"),
            f(12, 8, "conceicao", "Our Lady of Conception"),
        ],
        "BR-PB" => vec![f(8, 5, "neves", "Our Lady of the Snows")],
        "BR-PE" => vec![
            f(3, 6, "pernambuco", "Pernambuco Revolution"),
            f(6, 24, "sao-joao", "São João"),
        ],
        "BR-PI" => vec![
            f(3, 13, "jenipapo", "Battle of Jenipapo Day"),
            f(10, 19, "piaui", "Piauí Day"),
        ],
        "BR-PR" => vec![f(12, 19, "parana", "Political Emancipation of Paraná")],
        "BR-RJ" => vec![f(4, 23, "sao-jorge", "São Jorge")],
        "BR-RN" => vec![
            f(8, 7, "rn-day", "Rio Grande do Norte Day"),
            f(10, 3, "martyrs", "Martyrs of Cunhaú and Uruaçu"),
        ],
        "BR-RO" => vec![
            f(1, 4, "rondonia", "Creation of the State of Rondônia"),
            f(6, 18, "evangelical", "Evangelical Day"),
        ],
        "BR-RR" => vec![f(10, 5, "roraima", "Creation of the State of Roraima")],
        "BR-RS" => vec![f(9, 20, "farroupilha", "Farroupilha Revolution")],
        "BR-SC" => vec![
            f(
                8,
                11,
                "captaincy",
                "Creation of the Captaincy of Santa Catarina",
            ),
            f(11, 25, "catarina", "Santa Catarina de Alexandria"),
        ],
        "BR-SE" => vec![f(7, 8, "sergipe", "Political Emancipation of Sergipe")],
        "BR-SP" => vec![f(
            7,
            9,
            "constitutionalist",
            "Constitutionalist Revolution of 1932",
        )],
        "BR-TO" => vec![
            f(9, 8, "natividade", "Our Lady of Natividade"),
            f(10, 5, "tocantins", "Creation of the State of Tocantins"),
        ],
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Mexico
// ---------------------------------------------------------------------------

fn mx(year: i32) -> Vec<RawHoliday> {
    use Weekday::*;
    let mut h = vec![
        fixed(year, 1, 1, "new-year", "New Year's Day"),
        RawHoliday::national(
            "constitution",
            "Constitution Day",
            nth_weekday(year, 2, Mon, 1),
        ),
        RawHoliday::national(
            "juarez",
            "Benito Juárez's Birthday",
            nth_weekday(year, 3, Mon, 3),
        ),
        fixed(year, 5, 1, "labour", "Labour Day"),
        fixed(year, 9, 16, "independence", "Independence Day"),
        RawHoliday::national(
            "revolution",
            "Revolution Day",
            nth_weekday(year, 11, Mon, 3),
        ),
        fixed(year, 12, 25, "christmas", "Christmas Day"),
    ];
    // Change of government, every six years from 1946.
    if (year - 1946) % 6 == 0 {
        h.push(fixed(
            year,
            10,
            1,
            "government-change",
            "Change of Government",
        ));
    }
    h
}
