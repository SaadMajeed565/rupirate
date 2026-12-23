//! The [`Holidays`] calendar: queries over a country's table.

use std::collections::HashSet;

use chrono::{Datelike, Duration, Local, NaiveDate, Weekday};

use crate::countries;
use crate::holiday::{Holiday, HolidayType, HolidaysError, LongWeekend};
use crate::i18n;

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
    custom: Vec<(String, NaiveDate, HolidayType)>,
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
        // Accept full tags (`de-DE`, `en_US`) and keep the primary
        // language subtag the translation tables are keyed by.
        let primary = locale
            .trim()
            .split(['-', '_'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        self.locale = primary;
        self
    }

    /// The locale currently set (primary language subtag).
    pub fn locale_code(&self) -> &str {
        &self.locale
    }

    /// Add a custom holiday (a company day, for example). Custom
    /// holidays are merged into every query, are never translated,
    /// and are always typed `National`. A custom holiday with the
    /// same date and name as an existing holiday is dropped; the
    /// same date under a different name is kept.
    pub fn with_custom_holiday(self, name: &str, date: NaiveDate) -> Self {
        self.with_custom_holiday_typed(name, date, HolidayType::National)
    }

    /// Add a custom holiday with an explicit type, for example a
    /// company-wide `Bank` holiday that `get_by_type` can filter.
    pub fn with_custom_holiday_typed(
        mut self,
        name: &str,
        date: NaiveDate,
        holiday_type: HolidayType,
    ) -> Self {
        if self.custom.len() < 10_000 {
            self.custom
                .push((name.chars().take(256).collect(), date, holiday_type));
        }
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
        // Cap the span before collecting: year 1..=9999 materializes
        // ~100k holidays per query.
        if end.year() - start.year() > 200 {
            return Err(HolidaysError::RangeTooLarge(format!(
                "{} to {} spans more than 200 years",
                start.year(),
                end.year()
            )));
        }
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

    /// The names of every holiday falling on `date` (a date can
    /// carry more than one), in calendar order.
    pub fn get_names(&self, date: NaiveDate) -> Result<Vec<String>, HolidaysError> {
        Ok(self
            .holidays_for_year(date.year())?
            .into_iter()
            .filter(|h| h.date == date)
            .map(|h| h.name)
            .collect())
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
        if count > 10_000 {
            return Err(HolidaysError::RangeTooLarge(format!(
                "count {count} exceeds 10000"
            )));
        }
        let mut out = Vec::new();
        if count == 0 {
            return Ok(out);
        }
        let mut year = date.year();
        while out.len() < count {
            if year > 9999 {
                return Err(HolidaysError::UnsupportedYear(year));
            }
            // Years ascend and each year's holidays are sorted,
            // so the concatenation is already in date order.
            out.extend(
                self.holidays_for_year(year)?
                    .into_iter()
                    .filter(|h| h.date >= date),
            );
            year += 1;
        }
        out.truncate(count);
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

    /// The previous business day strictly before `date`.
    pub fn previous_business_day(&self, date: NaiveDate) -> Result<NaiveDate, HolidaysError> {
        self.add_business_days(date, -1)
    }

    /// Add `days` business days to `date` (negative counts go
    /// backwards). The start date itself is never counted; adding
    /// zero returns `date` unchanged, even on a holiday.
    ///
    /// Whole weeks are jumped at once and each year's holiday set
    /// is built once, so even very large counts stay fast; a count
    /// that would leave the supported year range is an error.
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
        let mut cached_year: Option<(i32, HashSet<NaiveDate>)> = None;
        let is_business = |cal: &Self,
                           cached: &mut Option<(i32, HashSet<NaiveDate>)>,
                           day: NaiveDate|
         -> Result<bool, HolidaysError> {
            if matches!(day.weekday(), Weekday::Sat | Weekday::Sun) {
                return Ok(false);
            }
            if cached.as_ref().map(|(y, _)| *y) != Some(day.year()) {
                let set = cal
                    .holidays_for_year(day.year())?
                    .iter()
                    .map(|h| h.date)
                    .collect();
                *cached = Some((day.year(), set));
            }
            Ok(!cached.as_ref().unwrap().1.contains(&day))
        };
        while remaining > 0 {
            // Jump whole weeks when far from the target: a jumped
            // span of `weeks` weeks contains `5 * weeks` weekdays,
            // minus any weekday holidays inside it. Keeping one
            // business day in hand guarantees no overshoot.
            if remaining > 10 {
                let weeks = (remaining - 1) / 5;
                let span_days = weeks * 7 * step;
                let target = d
                    .checked_add_signed(Duration::days(span_days))
                    .ok_or(HolidaysError::UnsupportedYear(10000))?;
                // Count weekday holidays strictly inside the span
                // (the far endpoint is not counted yet).
                let (lo, hi) = if step > 0 { (d, target) } else { (target, d) };
                let mut weekday_holidays: i64 = 0;
                for year in lo.year()..=hi.year() {
                    for h in self.holidays_for_year(year)? {
                        let inside = if step > 0 {
                            h.date > lo && h.date <= hi
                        } else {
                            h.date >= lo && h.date < hi
                        };
                        if inside && !matches!(h.date.weekday(), Weekday::Sat | Weekday::Sun) {
                            weekday_holidays += 1;
                        }
                    }
                }
                let business_in_span = 5 * weeks - weekday_holidays;
                if business_in_span > 0 && business_in_span < remaining {
                    remaining -= business_in_span;
                    d = target;
                    continue;
                }
            }
            d = d
                .checked_add_signed(Duration::days(step))
                .ok_or(HolidaysError::UnsupportedYear(10000))?;
            if is_business(self, &mut cached_year, d)? {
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
        // Weekdays in [start, end) by arithmetic: whole weeks
        // contribute five each, the remainder is walked day by day
        // (at most six steps).
        let total_days = (end - start).num_days();
        let mut count: i64 = (total_days / 7) * 5;
        let mut d = start + Duration::days((total_days / 7) * 7);
        while d < end {
            if !matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
                count += 1;
            }
            d += Duration::days(1);
        }
        // Subtract weekday holidays inside the interval. A date
        // with two holidays is still one non-business day, hence
        // the set.
        let mut holiday_dates: HashSet<NaiveDate> = HashSet::new();
        for year in start.year()..=end.year() {
            for h in self.holidays_for_year(year)? {
                if h.date >= start
                    && h.date < end
                    && !matches!(h.date.weekday(), Weekday::Sat | Weekday::Sun)
                {
                    holiday_dates.insert(h.date);
                }
            }
        }
        count -= holiday_dates.len() as i64;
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
        // Observed/substitute days can fall in the neighbouring
        // calendar year (US New Year's Day 2022, a Saturday, was
        // observed on Friday 31 December 2021). Generate the
        // adjacent years too and keep only the dates that actually
        // fall in `year`, so every date belongs to exactly one
        // year's list and `is_holiday` agrees with `get`.
        let mut raw = Vec::new();
        for table_year in [year - 1, year, year + 1] {
            if (1..=9999).contains(&table_year) {
                raw.extend(
                    countries::holidays_for(self.country, table_year, self.region.as_deref())
                        .into_iter()
                        .filter(|h| h.date.year() == year),
                );
            }
        }
        for (name, date, holiday_type) in &self.custom {
            if date.year() == year {
                raw.push(countries::RawHoliday {
                    key: "",
                    name: name.clone(),
                    date: *date,
                    holiday_type: *holiday_type,
                    region: None,
                });
            }
        }
        raw.sort_by_key(|h| h.date);
        let mut out: Vec<Holiday> = Vec::new();
        let mut seen: HashSet<(NaiveDate, String)> = HashSet::new();
        for r in raw {
            let name = match i18n::translate(self.country, r.key, &self.locale) {
                Some(t) => t.to_string(),
                None => r.name.clone(),
            };
            if !seen.insert((r.date, name.clone())) {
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
    use crate::{easter_sunday, orthodox_easter};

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
