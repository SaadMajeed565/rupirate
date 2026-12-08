//! Holiday calendars: country and year to holiday dates.
//!
//! [`Holidays::for_country`] builds a calendar for a supported country
//! code and year. Fixed-date holidays come from built-in tables;
//! moveable feasts (Easter and its dependents, Orthodox Easter for
//! Greece, the Japanese equinoxes) are computed, so no external data
//! or network is needed.
//!
//! ```rust
//! use rupirate_holidays::Holidays;
//!
//! let us_2026 = Holidays::for_country("US", 2026)?.get()?;
//! assert!(us_2026.iter().any(|h| h.name == "Christmas"));
//!
//! let christmas = us_2026.iter().find(|h| h.name == "Christmas").unwrap();
//! assert_eq!(christmas.date.to_string(), "2026-12-25");
//! # Ok::<(), rupirate_holidays::HolidaysError>(())
//! ```
//!
//! Supported countries: see [`Holidays::countries`]. Unknown codes and
//! out-of-range years are errors, never panics and never silent
//! substitutes: [`Holidays::for_country`] returns a
//! [`HolidaysError`].

mod countries;
mod i18n;

use std::collections::HashSet;

use chrono::{Datelike, Duration, Local, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors that can occur while working with holiday calendars.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum HolidaysError {
    /// The country code is not supported.
    #[error("unsupported country: {0}")]
    UnsupportedCountry(String),
    /// The region code is not supported for this country.
    #[error("unsupported region: {0}")]
    UnsupportedRegion(String),
    /// The year is out of the supported range (1..=9999).
    #[error("unsupported year: {0}")]
    UnsupportedYear(i32),
    /// A date string could not be parsed.
    #[error("invalid date: {0}")]
    InvalidDate(String),
}

/// What kind of holiday this is. The variants match upstream
/// `HolidayType`; this crate's tables use `National`, `Regional`, and
/// `Observed` (Japan's extra days). `Religious` and `Bank` exist for
/// filtering and for data added later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HolidayType {
    National,
    Regional,
    Observed,
    Religious,
    Bank,
}

/// A single holiday.
///
/// Serializes to the upstream shape:
/// `{"name":"New Year's Day","date":"2026-01-01","type":"national","region":null}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holiday {
    /// The holiday's name (translated when a locale is set; see
    /// [`Holidays::locale`]).
    pub name: String,
    /// The date it falls on.
    pub date: NaiveDate,
    /// What kind of holiday this is.
    #[serde(rename = "type")]
    pub holiday_type: HolidayType,
    /// The region code this holiday applies to, if it is regional.
    #[serde(default)]
    pub region: Option<String>,
}

impl Holiday {
    fn from_raw(raw: &countries::RawHoliday, name: String) -> Self {
        Self {
            name,
            date: raw.date,
            holiday_type: raw.holiday_type,
            region: raw.region.clone(),
        }
    }
}

/// A run of holidays close enough together to form a long weekend.
/// See [`Holidays::get_long_weekends`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LongWeekend {
    /// First holiday date in the group.
    pub start_date: NaiveDate,
    /// Last holiday date in the group.
    pub end_date: NaiveDate,
    /// Inclusive span in days, `end_date - start_date + 1`.
    pub day_count: u32,
    /// The holidays in the group, in date order.
    pub holidays: Vec<Holiday>,
}

/// Easter Sunday for a Gregorian year (Anonymous Gregorian algorithm).
/// Returns `None` for years outside 1..=9999.
pub fn easter_sunday(year: i32) -> Option<NaiveDate> {
    if !(1..=9999).contains(&year) {
        return None;
    }
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = ((h + l - 7 * m + 114) % 31) + 1;
    NaiveDate::from_ymd_opt(year, month as u32, day as u32)
}

/// Orthodox Easter Sunday for a year (Meeus Julian-calendar
/// algorithm, converted to the Gregorian calendar). Returns `None`
/// for years outside 1..=9999.
pub fn orthodox_easter(year: i32) -> Option<NaiveDate> {
    if !(1..=9999).contains(&year) {
        return None;
    }
    let a = year % 4;
    let b = year % 7;
    let c = year % 19;
    let d = (19 * c + 15) % 30;
    let e = (2 * a + 4 * b - d + 34) % 7;
    let month = (d + e + 114) / 31;
    let day = ((d + e + 114) % 31) + 1;
    let julian = NaiveDate::from_ymd_opt(year, month as u32, day as u32)?;
    // Julian-to-Gregorian offset: floor(y/100) - floor(y/400) - 2.
    let offset = year / 100 - year / 400 - 2;
    julian.checked_add_signed(Duration::days(offset as i64))
}

/// Country codes with a built-in holiday table.
pub fn supported_countries() -> &'static [&'static str] {
    countries::COUNTRIES
}

/// Holiday calendars.
///
/// A calendar is built with [`Holidays::for_country`] (or
/// [`Holidays::for_current_year`]) and then configured with the
/// consuming builders [`Holidays::region`], [`Holidays::locale`], and
/// [`Holidays::with_custom_holiday`]. Keep the returned value or
/// chain the calls: every builder consumes `self`.
#[derive(Debug, Clone)]
pub struct Holidays {
    country: &'static str,
    year: i32,
    region: Option<String>,
    locale: String,
    custom: Vec<(String, NaiveDate)>,
}

impl Holidays {
    /// Build a calendar for `country` (ISO 3166-1 alpha-2,
    /// case-insensitive; `EL` is accepted for Greece and `UK` for
    /// Great Britain) and `year` (1..=9999).
    pub fn for_country(country: &str, year: i32) -> Result<Self, HolidaysError> {
        if !(1..=9999).contains(&year) {
            return Err(HolidaysError::UnsupportedYear(year));
        }
        let canonical = countries::normalize_country(country)
            .ok_or_else(|| HolidaysError::UnsupportedCountry(country.trim().to_string()))?;
        let locale = i18n::default_locale(canonical).to_string();
        Ok(Self {
            country: canonical,
            year,
            region: None,
            locale,
            custom: Vec::new(),
        })
    }

    /// Build a calendar for `country` and the current year, using the
    /// system's local timezone.
    pub fn for_current_year(country: &str) -> Result<Self, HolidaysError> {
        Self::for_country(country, Local::now().year())
    }

    /// Is `country` supported? Accepts the same codes as
    /// [`Holidays::for_country`], including the `EL` and `UK` aliases.
    pub fn has(country: &str) -> bool {
        countries::normalize_country(country).is_some()
    }

    /// All supported country codes, sorted.
    pub fn countries() -> Vec<&'static str> {
        countries::COUNTRIES.to_vec()
    }

    /// The country this calendar is for (canonical code).
    pub fn country(&self) -> &'static str {
        self.country
    }

    /// The year this calendar is for.
    pub fn year(&self) -> i32 {
        self.year
    }

    /// The region this calendar is restricted to, if any.
    pub fn region_code(&self) -> Option<&str> {
        self.region.as_deref()
    }

    /// Restrict the calendar to a region, such as `DE-BW` for
    /// Baden-Württemberg or `act` for the Australian Capital
    /// Territory. Region codes are case-sensitive; see
    /// [`Holidays::regions`] for the codes a country supports.
    ///
    /// Countries without regional calendars ignore a supplied
    /// region. An unknown region for a country that has regions is
    /// an error.
    pub fn region(mut self, region: &str) -> Result<Self, HolidaysError> {
        let supported = countries::regions_for(self.country);
        if supported.is_empty() {
            return Ok(self);
        }
        if supported.contains(&region) {
            self.region = Some(region.to_string());
            Ok(self)
        } else {
            Err(HolidaysError::UnsupportedRegion(region.to_string()))
        }
    }

    /// The region codes this country supports (empty when it has no
    /// regional calendar).
    pub fn regions(&self) -> Vec<&'static str> {
        countries::regions_for(self.country).to_vec()
    }

    /// Holiday names in `locale` (a lowercase language code such as
    /// `de`, `fr`, `nl`, `ja`, or `el`). Only the locales with a
    /// verified translation table change names; any other locale
    /// falls back to English. The default locale is the country's
    /// own when one exists, otherwise English.
    pub fn locale(mut self, locale: &str) -> Self {
        self.locale = locale.trim().to_ascii_lowercase();
        self
    }

    /// Add a custom holiday (a company day, for example). Custom
    /// holidays are merged into every query, are never translated,
    /// and are always typed `National`. A custom holiday with the
    /// same date and name as an existing holiday is dropped; the
    /// same date under a different name is kept.
    pub fn with_custom_holiday(mut self, name: &str, date: NaiveDate) -> Self {
        self.custom.push((name.to_string(), date));
        self
    }

    /// All holidays for the configured country and year, sorted by date.
    pub fn get(&self) -> Result<Vec<Holiday>, HolidaysError> {
        self.holidays_for_year(self.year)
    }

    /// All holidays of one type for the configured country and year.
    pub fn get_by_type(&self, holiday_type: HolidayType) -> Result<Vec<Holiday>, HolidaysError> {
        Ok(self
            .get()?
            .into_iter()
            .filter(|h| h.holiday_type == holiday_type)
            .collect())
    }

    /// All holidays between `from` and `to`, inclusive. The dates
    /// are swappable; a range can cross years, independently of the
    /// year the calendar was built for.
    pub fn get_in_range(
        &self,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<Holiday>, HolidaysError> {
        let (start, end) = if from <= to { (from, to) } else { (to, from) };
        let mut out = Vec::new();
        for year in start.year()..=end.year() {
            out.extend(
                self.holidays_for_year(year)?
                    .into_iter()
                    .filter(|h| h.date >= start && h.date <= end),
            );
        }
        out.sort_by_key(|h| h.date);
        Ok(out)
    }

    /// Like [`Holidays::get_in_range`], but the endpoints are ISO
    /// strings: a year (`2024`), a year-month (`2024-06`), or a full
    /// date (`2024-06-15`). A partial start expands to the first
    /// day; a partial end expands to the last day, before reversed
    /// endpoints are swapped.
    pub fn get_in_range_str(&self, from: &str, to: &str) -> Result<Vec<Holiday>, HolidaysError> {
        let start = parse_partial_date(from, true)?;
        let end = parse_partial_date(to, false)?;
        self.get_in_range(start, end)
    }

    /// Is `date` a holiday in this calendar's country (and region)?
    /// The date's own year is used, independently of the configured year.
    pub fn is_holiday(&self, date: NaiveDate) -> Result<bool, HolidaysError> {
        Ok(self
            .holidays_for_year(date.year())?
            .iter()
            .any(|h| h.date == date))
    }

    /// Is today a holiday? Today uses the system's local timezone.
    pub fn is_today_holiday(&self) -> Result<bool, HolidaysError> {
        self.is_holiday(Local::now().date_naive())
    }

    /// The name of the holiday falling on `date`, if any. The date's
    /// own year is used. An ordinary non-holiday returns `None`,
    /// not an error.
    pub fn get_name(&self, date: NaiveDate) -> Result<Option<String>, HolidaysError> {
        Ok(self
            .holidays_for_year(date.year())?
            .into_iter()
            .find(|h| h.date == date)
            .map(|h| h.name))
    }

    /// The next `count` holidays from today, including today if it
    /// is a holiday. A count of zero returns an empty vector.
    /// Returns an error if year 9999 is reached without collecting
    /// enough holidays.
    pub fn get_upcoming(&self, count: usize) -> Result<Vec<Holiday>, HolidaysError> {
        self.get_upcoming_from(Local::now().date_naive(), count)
    }

    /// The next `count` holidays from `date`, including `date` if it
    /// is a holiday. Can cross years.
    pub fn get_upcoming_from(
        &self,
        date: NaiveDate,
        count: usize,
    ) -> Result<Vec<Holiday>, HolidaysError> {
        let mut out = Vec::new();
        if count == 0 {
            return Ok(out);
        }
        let mut year = date.year();
        while out.len() < count {
            if year > 9999 {
                return Err(HolidaysError::UnsupportedYear(year));
            }
            out.extend(
                self.holidays_for_year(year)?
                    .into_iter()
                    .filter(|h| h.date >= date),
            );
            out.sort_by_key(|h| h.date);
            out.truncate(count);
            year += 1;
        }
        Ok(out)
    }

    /// Groups of at least two holidays in the configured year that
    /// sit close enough together to form a long weekend: successive
    /// holidays separated by no more than `min_days` days are
    /// grouped, and only groups whose inclusive span is at least
    /// `min_days` days are kept. This does not calculate which
    /// weekends or working days require time off.
    pub fn get_long_weekends(&self, min_days: u32) -> Result<Vec<LongWeekend>, HolidaysError> {
        let holidays = self.get()?;
        let mut weekends = Vec::new();
        let mut group: Vec<Holiday> = Vec::new();
        for h in holidays {
            match group.last() {
                Some(prev) if (h.date - prev.date).num_days() <= min_days as i64 => {
                    group.push(h);
                }
                _ => {
                    push_long_weekend(&mut weekends, &group, min_days);
                    group = vec![h];
                }
            }
        }
        push_long_weekend(&mut weekends, &group, min_days);
        Ok(weekends)
    }

    /// Is `date` a business day: a Monday to Friday that is not a
    /// holiday in this calendar's country (and region)?
    pub fn is_business_day(&self, date: NaiveDate) -> Result<bool, HolidaysError> {
        let weekday = date.weekday();
        if weekday == Weekday::Sat || weekday == Weekday::Sun {
            return Ok(false);
        }
        Ok(!self.is_holiday(date)?)
    }

    /// The next business day strictly after `date`.
    pub fn next_business_day(&self, date: NaiveDate) -> Result<NaiveDate, HolidaysError> {
        let mut d = date;
        loop {
            d = d
                .checked_add_signed(Duration::days(1))
                .ok_or(HolidaysError::UnsupportedYear(10000))?;
            if self.is_business_day(d)? {
                return Ok(d);
            }
        }
    }

    /// Add `days` business days to `date` (negative counts go
    /// backwards). The start date itself is never counted; adding
    /// zero returns `date` unchanged, even on a holiday.
    pub fn add_business_days(
        &self,
        date: NaiveDate,
        days: i32,
    ) -> Result<NaiveDate, HolidaysError> {
        if days == 0 {
            return Ok(date);
        }
        let step: i64 = if days > 0 { 1 } else { -1 };
        // i64 so i32::MIN does not overflow on abs().
        let mut remaining: i64 = (days as i64).abs();
        let mut d = date;
        while remaining > 0 {
            d = d
                .checked_add_signed(Duration::days(step))
                .ok_or(HolidaysError::UnsupportedYear(10000))?;
            if self.is_business_day(d)? {
                remaining -= 1;
            }
        }
        Ok(d)
    }

    /// The number of business days in the half-open interval
    /// `[from, to)` when `from <= to`; the negated count when the
    /// interval is reversed. Zero when the dates are equal.
    pub fn business_days_between(
        &self,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<i64, HolidaysError> {
        if from == to {
            return Ok(0);
        }
        let (start, end, sign) = if from < to {
            (from, to, 1i64)
        } else {
            (to, from, -1i64)
        };
        let mut count: i64 = 0;
        for year in start.year()..=end.year() {
            let year_holidays: HashSet<NaiveDate> = self
                .holidays_for_year(year)?
                .iter()
                .map(|h| h.date)
                .collect();
            let seg_start = if year == start.year() {
                start
            } else {
                NaiveDate::from_ymd_opt(year, 1, 1).unwrap()
            };
            let seg_end = if year == end.year() {
                end
            } else {
                NaiveDate::from_ymd_opt(year, 12, 31).unwrap() + Duration::days(1)
            };
            let mut d = seg_start;
            while d < seg_end {
                let wd = d.weekday();
                if wd != Weekday::Sat && wd != Weekday::Sun && !year_holidays.contains(&d) {
                    count += 1;
                }
                d += Duration::days(1);
            }
        }
        Ok(count * sign)
    }

    /// All holidays for `country` and `year`, with no errors:
    /// unknown codes and out-of-range years return an empty list.
    /// English names, no region, no custom holidays.
    pub fn list(country: &str, year: i32) -> Vec<Holiday> {
        Self::for_country(country, year)
            .and_then(|cal| cal.get())
            .unwrap_or_default()
    }

    /// Holidays for one year: raw table plus custom holidays,
    /// sorted, de-duplicated by (date, name), names translated.
    fn holidays_for_year(&self, year: i32) -> Result<Vec<Holiday>, HolidaysError> {
        if !(1..=9999).contains(&year) {
            return Err(HolidaysError::UnsupportedYear(year));
        }
        let mut raw = countries::holidays_for(self.country, year, self.region.as_deref());
        for (name, date) in &self.custom {
            if date.year() == year {
                raw.push(countries::RawHoliday {
                    key: "",
                    name: name.clone(),
                    date: *date,
                    holiday_type: HolidayType::National,
                    region: None,
                });
            }
        }
        raw.sort_by_key(|h| h.date);
        let mut out: Vec<Holiday> = Vec::new();
        for r in raw {
            let name = match i18n::translate(self.country, r.key, &self.locale) {
                Some(t) => t.to_string(),
                None => r.name.clone(),
            };
            if out
                .iter()
                .any(|h: &Holiday| h.date == r.date && h.name == name)
            {
                continue;
            }
            out.push(Holiday::from_raw(&r, name));
        }
        Ok(out)
    }
}

/// Parse a `get_in_range_str` endpoint. `is_start` decides the
/// expansion of a partial input (year or year-month): a partial start
/// expands to the first day, a partial end to the last day.
fn parse_partial_date(input: &str, is_start: bool) -> Result<NaiveDate, HolidaysError> {
    let invalid = || HolidaysError::InvalidDate(input.to_string());
    let parts: Vec<&str> = input.split('-').collect();
    // Strict ISO shapes: YYYY, YYYY-MM, YYYY-MM-DD.
    let shape_ok = match parts.len() {
        1 => parts[0].len() == 4 && parts[0].bytes().all(|b| b.is_ascii_digit()),
        2 => {
            parts[0].len() == 4
                && parts[0].bytes().all(|b| b.is_ascii_digit())
                && parts[1].len() == 2
                && parts[1].bytes().all(|b| b.is_ascii_digit())
        }
        3 => {
            parts[0].len() == 4
                && parts[0].bytes().all(|b| b.is_ascii_digit())
                && parts[1].len() == 2
                && parts[1].bytes().all(|b| b.is_ascii_digit())
                && parts[2].len() == 2
                && parts[2].bytes().all(|b| b.is_ascii_digit())
        }
        _ => false,
    };
    if !shape_ok {
        return Err(invalid());
    }
    let parse = |s: &str| s.parse::<i32>().map_err(|_| invalid());
    match parts.len() {
        1 => {
            let year = parse(parts[0])?;
            if !(1..=9999).contains(&year) {
                return Err(invalid());
            }
            if is_start {
                NaiveDate::from_ymd_opt(year, 1, 1).ok_or_else(invalid)
            } else {
                NaiveDate::from_ymd_opt(year, 12, 31).ok_or_else(invalid)
            }
        }
        2 => {
            let year = parse(parts[0])?;
            let month = parse(parts[1])?;
            if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
                return Err(invalid());
            }
            if is_start {
                NaiveDate::from_ymd_opt(year, month as u32, 1).ok_or_else(invalid)
            } else {
                last_day_of_month(year, month as u32).ok_or_else(invalid)
            }
        }
        3 => {
            let year = parse(parts[0])?;
            let month = parse(parts[1])?;
            let day = parse(parts[2])?;
            NaiveDate::from_ymd_opt(year, month as u32, day as u32).ok_or_else(invalid)
        }
        _ => Err(invalid()),
    }
}

fn last_day_of_month(year: i32, month: u32) -> Option<NaiveDate> {
    if month == 12 {
        return NaiveDate::from_ymd_opt(year, 12, 31);
    }
    let first_next = NaiveDate::from_ymd_opt(year, month + 1, 1)?;
    first_next.checked_sub_signed(Duration::days(1))
}

fn push_long_weekend(weekends: &mut Vec<LongWeekend>, group: &[Holiday], min_days: u32) {
    if group.len() < 2 {
        return;
    }
    let start = group.first().unwrap().date;
    let end = group.last().unwrap().date;
    let span = (end - start).num_days() + 1;
    if span >= min_days as i64 {
        weekends.push(LongWeekend {
            start_date: start,
            end_date: end,
            day_count: span as u32,
            holidays: group.to_vec(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(list: &'a [Holiday], name: &str) -> &'a Holiday {
        list.iter().find(|h| h.name == name).unwrap()
    }

    #[test]
    fn easter_dates_are_correct() {
        assert_eq!(easter_sunday(2026).unwrap().to_string(), "2026-04-05");
        assert_eq!(easter_sunday(2025).unwrap().to_string(), "2025-04-20");
        assert_eq!(easter_sunday(2024).unwrap().to_string(), "2024-03-31");
        assert_eq!(easter_sunday(2000).unwrap().to_string(), "2000-04-23");
        assert_eq!(easter_sunday(0), None);
        assert_eq!(easter_sunday(10000), None);
    }

    #[test]
    fn orthodox_easter_dates_are_correct() {
        assert_eq!(orthodox_easter(2026).unwrap().to_string(), "2026-04-12");
        assert_eq!(orthodox_easter(2025).unwrap().to_string(), "2025-04-20");
        assert_eq!(orthodox_easter(2024).unwrap().to_string(), "2024-05-05");
        assert_eq!(orthodox_easter(2023).unwrap().to_string(), "2023-04-16");
        assert_eq!(orthodox_easter(0), None);
    }

    #[test]
    fn out_of_range_years_are_errors_not_panics() {
        assert_eq!(
            Holidays::for_country("US", 0).unwrap_err(),
            HolidaysError::UnsupportedYear(0)
        );
        assert_eq!(
            Holidays::for_country("US", 10000).unwrap_err(),
            HolidaysError::UnsupportedYear(10000)
        );
        assert_eq!(
            Holidays::for_country("US", -5).unwrap_err(),
            HolidaysError::UnsupportedYear(-5)
        );
        assert!(Holidays::list("US", 0).is_empty());
        assert!(Holidays::list("US", 10000).is_empty());
    }

    #[test]
    fn unknown_country_is_an_error() {
        assert_eq!(
            Holidays::for_country("ZZ", 2026).unwrap_err(),
            HolidaysError::UnsupportedCountry("ZZ".to_string())
        );
        assert!(Holidays::list("ZZ", 2026).is_empty());
        assert!(!Holidays::has("ZZ"));
        assert!(Holidays::has("us"));
        assert!(Holidays::has("EL")); // Greece alias
        assert!(Holidays::has("UK")); // Great Britain alias
        assert_eq!(Holidays::countries().len(), 26);
    }

    #[test]
    fn us_fixed_and_moveable_holidays() {
        let us = Holidays::for_country("US", 2026).unwrap().get().unwrap();
        assert_eq!(find(&us, "Christmas").date.to_string(), "2026-12-25");
        assert_eq!(find(&us, "Independence Day").date.to_string(), "2026-07-03");
        assert_eq!(find(&us, "Thanksgiving").date.to_string(), "2026-11-26");
        assert_eq!(find(&us, "Memorial Day").date.to_string(), "2026-05-25");
        assert_eq!(
            find(&us, "Martin Luther King Day").date.to_string(),
            "2026-01-19"
        );
        assert_eq!(
            find(&us, "Juneteenth National Independence Day")
                .date
                .to_string(),
            "2026-06-19"
        );
        // Good Friday is not a federal holiday and is not listed.
        assert!(!us.iter().any(|h| h.name == "Good Friday"));
        // Juneteenth did not exist before 2021.
        let us2020 = Holidays::for_country("US", 2020).unwrap().get().unwrap();
        assert!(!us2020
            .iter()
            .any(|h| h.name == "Juneteenth National Independence Day"));
    }

    #[test]
    fn gb_bank_holidays_and_substitute_collision() {
        let gb = Holidays::for_country("GB", 2026).unwrap().get().unwrap();
        assert_eq!(find(&gb, "Easter Monday").date.to_string(), "2026-04-06");
        assert_eq!(
            find(&gb, "Early May bank holiday").date.to_string(),
            "2026-05-04"
        );
        assert_eq!(
            find(&gb, "Spring bank holiday").date.to_string(),
            "2026-05-25"
        );
        assert_eq!(
            find(&gb, "Boxing Day (substitute day)").date.to_string(),
            "2026-12-28"
        );
        // 2022: Christmas Day fell on a Sunday, so its substitute is
        // Tuesday 27th and Boxing Day stays on Monday 26th: no two
        // holidays share a date.
        let gb2022 = Holidays::for_country("GB", 2022).unwrap().get().unwrap();
        assert_eq!(
            find(&gb2022, "Christmas Day (substitute day)")
                .date
                .to_string(),
            "2022-12-27"
        );
        assert_eq!(find(&gb2022, "Boxing Day").date.to_string(), "2022-12-26");
        let mut dates: Vec<_> = gb2022.iter().map(|h| h.date).collect();
        dates.sort();
        dates.dedup();
        assert_eq!(dates.len(), gb2022.len());
        // 2021: Christmas Saturday -> Monday 27th, Boxing Sunday -> Tuesday 28th.
        let gb2021 = Holidays::for_country("GB", 2021).unwrap().get().unwrap();
        assert_eq!(
            find(&gb2021, "Christmas Day (substitute day)")
                .date
                .to_string(),
            "2021-12-27"
        );
        assert_eq!(
            find(&gb2021, "Boxing Day (substitute day)")
                .date
                .to_string(),
            "2021-12-28"
        );
    }

    #[test]
    fn de_has_ascension_and_whit_monday() {
        let de = Holidays::for_country("DE", 2026)
            .unwrap()
            .locale("en")
            .get()
            .unwrap();
        assert_eq!(find(&de, "Ascension Day").date.to_string(), "2026-05-14");
        assert_eq!(find(&de, "Whit Monday").date.to_string(), "2026-05-25");
        assert_eq!(find(&de, "Easter Monday").date.to_string(), "2026-04-06");
    }

    #[test]
    fn au_kings_birthday_name() {
        let nsw = Holidays::for_country("AU", 2026)
            .unwrap()
            .region("nsw")
            .unwrap()
            .get()
            .unwrap();
        assert_eq!(find(&nsw, "King's Birthday").date.to_string(), "2026-06-08");
        assert!(!nsw.iter().any(|h| h.name == "Queen's Birthday"));
        let nsw2022 = Holidays::for_country("AU", 2022)
            .unwrap()
            .region("nsw")
            .unwrap()
            .get()
            .unwrap();
        assert!(nsw2022.iter().any(|h| h.name == "Queen's Birthday"));
    }

    #[test]
    fn nl_kings_day_and_liberation_day() {
        // 27 April 2025 is a Sunday, so King's Day moves to Saturday 26th.
        let nl2025 = Holidays::for_country("NL", 2025)
            .unwrap()
            .locale("en")
            .get()
            .unwrap();
        assert_eq!(find(&nl2025, "King's Day").date.to_string(), "2025-04-26");
        assert!(nl2025.iter().any(|h| h.name == "Liberation Day"));
        let nl2026 = Holidays::for_country("NL", 2026)
            .unwrap()
            .locale("en")
            .get()
            .unwrap();
        assert_eq!(find(&nl2026, "King's Day").date.to_string(), "2026-04-27");
        assert!(!nl2026.iter().any(|h| h.name == "Liberation Day"));
    }

    #[test]
    fn jp_equinox_and_substitute_holiday() {
        let jp = Holidays::for_country("JP", 2026)
            .unwrap()
            .locale("en")
            .get()
            .unwrap();
        assert_eq!(
            find(&jp, "Vernal Equinox Day").date.to_string(),
            "2026-03-20"
        );
        assert_eq!(
            find(&jp, "Autumnal Equinox Day").date.to_string(),
            "2026-09-23"
        );
        // Constitution Memorial Day falls on a Sunday in 2026; the
        // next two days are holidays already, so the substitute is
        // Wednesday 6 May.
        assert_eq!(
            find(&jp, "Substitute Holiday").date.to_string(),
            "2026-05-06"
        );
        assert_eq!(find(&jp, "Mountain Day").date.to_string(), "2026-08-11");
        assert_eq!(
            find(&jp, "Emperor's Birthday").date.to_string(),
            "2026-02-23"
        );
    }

    #[test]
    fn default_locale_translates_names() {
        let de = Holidays::for_country("DE", 2026).unwrap().get().unwrap();
        assert!(de.iter().any(|h| h.name == "Neujahr"));
        assert!(de.iter().any(|h| h.name == "Ostermontag"));
        let de_en = Holidays::for_country("DE", 2026)
            .unwrap()
            .locale("en")
            .get()
            .unwrap();
        assert!(de_en.iter().any(|h| h.name == "New Year's Day"));
        // Unknown locale falls back to English.
        let de_xx = Holidays::for_country("DE", 2026)
            .unwrap()
            .locale("xx")
            .get()
            .unwrap();
        assert!(de_xx.iter().any(|h| h.name == "New Year's Day"));
    }

    #[test]
    fn holidays_are_sorted_by_date() {
        for country in Holidays::countries() {
            let list = Holidays::for_country(country, 2026).unwrap().get().unwrap();
            assert!(!list.is_empty(), "{country} should have holidays");
            let mut sorted = list.clone();
            sorted.sort_by_key(|h| h.date);
            assert_eq!(list, sorted);
        }
    }
}
