//! Integration tests for rupirate-holidays: every country, the
//! builder API, regions, locales, business days, and serde.
//!
//! All dates are for 2026 unless a test says otherwise. English names
//! are asserted with `.locale("en")` for the countries whose default
//! locale is not English (DE, FR, NL, BE, JP, GR).

use chrono::NaiveDate;
use rupirate_holidays::{HolidayType, Holidays, HolidaysError};

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn en(country: &str, year: i32) -> Vec<rupirate_holidays::Holiday> {
    Holidays::for_country(country, year)
        .unwrap()
        .locale("en")
        .get()
        .unwrap()
}

fn has(list: &[rupirate_holidays::Holiday], name: &str, date: &str) -> bool {
    list.iter().any(|h| h.name == name && h.date == d(date))
}

fn count(list: &[rupirate_holidays::Holiday]) -> usize {
    list.len()
}

// ---------------------------------------------------------------------------
// All 26 countries, 2026 spot checks
// ---------------------------------------------------------------------------

#[test]
fn all_countries_have_2026_holidays() {
    let expectations: &[(&str, &str, &str)] = &[
        ("US", "Christmas", "2026-12-25"),
        ("GB", "Boxing Day (substitute day)", "2026-12-28"),
        ("DE", "Ascension Day", "2026-05-14"),
        ("FR", "Bastille Day", "2026-07-14"),
        ("NL", "King's Day", "2026-04-27"),
        ("CA", "Victoria Day", "2026-05-18"),
        ("AU", "Australia Day", "2026-01-26"),
        ("JP", "Vernal Equinox Day", "2026-03-20"),
        ("BE", "Belgian National Day", "2026-07-21"),
        ("ES", "Epiphany", "2026-01-06"),
        ("IT", "Republic Day", "2026-06-02"),
        ("IE", "St Patrick's Day", "2026-03-17"),
        ("AT", "National Day", "2026-10-26"),
        ("CH", "Swiss National Day", "2026-08-01"),
        ("SE", "Midsummer Day", "2026-06-20"),
        ("NO", "Constitution Day", "2026-05-17"),
        ("DK", "Christmas Eve", "2026-12-24"),
        ("FI", "Independence Day", "2026-12-06"),
        ("PT", "Portugal Day", "2026-06-10"),
        ("PL", "Constitution Day", "2026-05-03"),
        ("CZ", "St Wenceslas Day", "2026-09-28"),
        ("GR", "Clean Monday", "2026-02-23"),
        ("NZ", "Matariki", "2026-07-10"),
        ("ZA", "Freedom Day", "2026-04-27"),
        ("BR", "Carnival", "2026-02-17"),
        ("MX", "Independence Day", "2026-09-16"),
    ];
    for (country, name, date) in expectations {
        let list = en(country, 2026);
        assert!(
            has(&list, name, date),
            "{country} 2026 should have {name} on {date}, got: {:?}",
            list.iter()
                .map(|h| (h.name.clone(), h.date.to_string()))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn country_holiday_counts_2026() {
    assert_eq!(count(&en("US", 2026)), 11);
    assert_eq!(count(&en("GB", 2026)), 8);
    assert_eq!(count(&en("DE", 2026)), 9);
    assert_eq!(count(&en("CH", 2026)), 4);
    assert_eq!(count(&en("JP", 2026)), 18);
    assert_eq!(count(&en("NZ", 2026)), 11);
    assert_eq!(count(&en("ZA", 2026)), 13);
    assert_eq!(count(&en("MX", 2026)), 7);
}

#[test]
fn japan_citizens_holiday_2026() {
    // 22 September 2026 sits between Respect for the Aged Day and
    // the Autumnal Equinox, so it is a citizen's holiday.
    let jp = en("JP", 2026);
    assert!(has(&jp, "Citizen's Holiday", "2026-09-22"));
}

#[test]
fn greece_uses_orthodox_easter() {
    let gr = en("GR", 2026);
    assert!(has(&gr, "Good Friday", "2026-04-10"));
    assert!(has(&gr, "Easter Sunday", "2026-04-12"));
    assert!(has(&gr, "Easter Monday", "2026-04-13"));
    assert!(has(&gr, "Whit Monday", "2026-06-01"));
    assert!(has(&gr, "Labour Day", "2026-05-01"));
}

#[test]
fn norway_never_moves_a_holiday() {
    // Constitution Day falls on a Sunday in 2026 and stays there.
    let no = en("NO", 2026);
    assert!(has(&no, "Constitution Day", "2026-05-17"));
    assert!(has(&no, "Easter Sunday", "2026-04-05"));
    assert!(has(&no, "Whit Sunday", "2026-05-24"));
}

#[test]
fn denmark_great_prayer_day_abolished_2024() {
    assert!(has(&en("DK", 2023), "Great Prayer Day", "2023-05-05"));
    assert!(!en("DK", 2024).iter().any(|h| h.name == "Great Prayer Day"));
    assert!(!en("DK", 2026).iter().any(|h| h.name == "Great Prayer Day"));
}

#[test]
fn south_africa_sunday_observed_monday() {
    let za = en("ZA", 2026);
    // 9 August 2026 is a Sunday, so an extra observed holiday lands
    // on Monday 10 August.
    assert!(has(&za, "National Women's Day", "2026-08-09"));
    assert!(has(&za, "National Women's Day Observed", "2026-08-10"));
    // 21 March 2026 is a Saturday: no observed day is added.
    assert!(!za.iter().any(|h| h.name == "Human Rights Day Observed"));
}

#[test]
fn new_zealand_mondayisation_2026() {
    let nz = en("NZ", 2026);
    assert!(has(&nz, "ANZAC Day (Mondayisation)", "2026-04-27"));
    assert!(has(&nz, "Boxing Day (Mondayisation)", "2026-12-28"));
    assert!(has(&nz, "King's Birthday", "2026-06-01"));
    assert!(has(&nz, "Labour Day", "2026-10-26"));
}

#[test]
fn mexico_government_change_every_six_years() {
    assert!(has(&en("MX", 2024), "Change of Government", "2024-10-01"));
    assert!(!en("MX", 2026)
        .iter()
        .any(|h| h.name == "Change of Government"));
    assert!(has(&en("MX", 2026), "Constitution Day", "2026-02-02"));
    assert!(has(&en("MX", 2026), "Revolution Day", "2026-11-16"));
}

#[test]
fn canada_federal_holidays() {
    let ca = en("CA", 2026);
    assert!(has(&ca, "Civic Holiday", "2026-08-03"));
    assert!(has(
        &ca,
        "National Day for Truth and Reconciliation",
        "2026-09-30"
    ));
    assert!(has(&ca, "Easter Monday", "2026-04-06"));
    assert!(has(&ca, "Canada Day", "2026-07-01"));
}

#[test]
fn germany_unity_day_history() {
    // 17 June from 1954 to 1990, 3 October since.
    assert!(has(&en("DE", 1990), "German Unity Day", "1990-06-17"));
    assert!(has(&en("DE", 1991), "German Unity Day", "1991-10-03"));
    assert!(has(&en("DE", 2017), "Reformation Day", "2017-10-31"));
    assert!(!en("DE", 2018).iter().any(|h| h.name == "Reformation Day"));
}

#[test]
fn japan_olympic_moves_2020() {
    let jp = en("JP", 2020);
    assert!(has(&jp, "Marine Day", "2020-07-23"));
    assert!(has(&jp, "Sports Day", "2020-07-24"));
    assert!(has(&jp, "Mountain Day", "2020-08-10"));
    assert!(has(&en("JP", 2019), "Health and Sports Day", "2019-10-14"));
}

// ---------------------------------------------------------------------------
// Regions
// ---------------------------------------------------------------------------

#[test]
fn german_regions() {
    let bw = Holidays::for_country("DE", 2026)
        .unwrap()
        .locale("en")
        .region("DE-BW")
        .unwrap()
        .get()
        .unwrap();
    assert_eq!(count(&bw), 12);
    assert!(has(&bw, "Epiphany", "2026-01-06"));
    assert!(has(&bw, "Corpus Christi", "2026-06-04"));
    assert!(has(&bw, "All Saints' Day", "2026-11-01"));
    assert!(bw
        .iter()
        .filter(|h| h.holiday_type == HolidayType::Regional)
        .all(|h| h.region.as_deref() == Some("DE-BW")));

    let th = Holidays::for_country("DE", 2026)
        .unwrap()
        .locale("en")
        .region("DE-TH")
        .unwrap()
        .get()
        .unwrap();
    assert!(has(&th, "World Children's Day", "2026-09-20"));

    let regions = Holidays::for_country("DE", 2026).unwrap().regions();
    assert_eq!(regions.len(), 16);
    assert!(regions.contains(&"DE-BY"));
}

#[test]
fn australian_regions() {
    let vic = Holidays::for_country("AU", 2026)
        .unwrap()
        .region("vic")
        .unwrap()
        .get()
        .unwrap();
    assert_eq!(count(&vic), 13);
    assert!(has(&vic, "Melbourne Cup", "2026-11-03"));
    assert!(has(&vic, "Friday before AFL Grand Final", "2026-09-25"));

    let wa = Holidays::for_country("AU", 2026)
        .unwrap()
        .region("wa")
        .unwrap()
        .get()
        .unwrap();
    assert!(has(&wa, "King's Birthday", "2026-09-28"));
    assert!(has(&wa, "Western Australia Day", "2026-06-01"));

    let act = Holidays::for_country("AU", 2026)
        .unwrap()
        .region("act")
        .unwrap()
        .get()
        .unwrap();
    assert!(has(&act, "Reconciliation Day", "2026-06-01"));
    assert!(has(&act, "Canberra Day", "2026-03-09"));
}

#[test]
fn french_regions() {
    let alsace = Holidays::for_country("FR", 2026)
        .unwrap()
        .locale("en")
        .region("FR-67")
        .unwrap()
        .get()
        .unwrap();
    assert_eq!(count(&alsace), 13);
    assert!(has(&alsace, "Good Friday", "2026-04-03"));
    assert!(has(&alsace, "St Stephen's Day", "2026-12-26"));

    let guadeloupe = Holidays::for_country("FR", 2026)
        .unwrap()
        .locale("en")
        .region("FR-971")
        .unwrap()
        .get()
        .unwrap();
    assert!(has(&guadeloupe, "Abolition of Slavery", "2026-05-27"));
}

#[test]
fn brazilian_regions() {
    let sp = Holidays::for_country("BR", 2026)
        .unwrap()
        .locale("en")
        .region("BR-SP")
        .unwrap()
        .get()
        .unwrap();
    assert_eq!(count(&sp), 13);
    assert!(has(
        &sp,
        "Constitutionalist Revolution of 1932",
        "2026-07-09"
    ));
    let regions = Holidays::for_country("BR", 2026).unwrap().regions();
    assert_eq!(regions.len(), 27);
}

#[test]
fn british_nations_as_regions() {
    let sct = Holidays::for_country("GB", 2026)
        .unwrap()
        .region("GB-SCT")
        .unwrap()
        .get()
        .unwrap();
    assert_eq!(count(&sct), 9);
    assert!(has(&sct, "2nd January", "2026-01-02"));
    assert!(has(&sct, "St Andrew's Day", "2026-11-30"));
    assert!(has(&sct, "Summer bank holiday", "2026-08-03"));
    assert!(!sct.iter().any(|h| h.name == "Easter Monday"));

    let nir = Holidays::for_country("GB", 2026)
        .unwrap()
        .region("GB-NIR")
        .unwrap()
        .get()
        .unwrap();
    assert_eq!(count(&nir), 10);
    assert!(has(&nir, "St Patrick's Day", "2026-03-17"));
    assert!(has(
        &nir,
        "Battle of the Boyne (Orangemen's Day) (substitute day)",
        "2026-07-13"
    ));
}

#[test]
fn region_errors_and_ignored_regions() {
    assert_eq!(
        Holidays::for_country("DE", 2026)
            .unwrap()
            .region("DE-XX")
            .unwrap_err(),
        HolidaysError::UnsupportedRegion("DE-XX".to_string())
    );
    // Region codes are case-sensitive: Australia uses lowercase.
    assert!(Holidays::for_country("AU", 2026)
        .unwrap()
        .region("ACT")
        .is_err());
    assert!(Holidays::for_country("AU", 2026)
        .unwrap()
        .region("act")
        .is_ok());
    // A country without regions ignores the region.
    let us = Holidays::for_country("US", 2026)
        .unwrap()
        .region("US-CA")
        .unwrap()
        .get()
        .unwrap();
    assert_eq!(count(&us), 11);
}

// ---------------------------------------------------------------------------
// Locales
// ---------------------------------------------------------------------------

#[test]
fn default_locales_and_fallback() {
    let fr = Holidays::for_country("FR", 2026).unwrap().get().unwrap();
    assert!(fr.iter().any(|h| h.name == "Jour de l'An"));
    assert!(fr.iter().any(|h| h.name == "Noël"));

    let be = Holidays::for_country("BE", 2026).unwrap().get().unwrap();
    assert!(be.iter().any(|h| h.name == "Nieuwjaar"));

    let gr = Holidays::for_country("GR", 2026).unwrap().get().unwrap();
    assert!(gr.iter().any(|h| h.name == "Πρωτοχρονιά"));
    assert!(gr.iter().any(|h| h.name == "Καθαρά Δευτέρα"));

    let jp = Holidays::for_country("JP", 2026).unwrap().get().unwrap();
    assert!(jp.iter().any(|h| h.name == "元日"));

    // A locale with no table for the country falls back to English.
    let de_fr = Holidays::for_country("DE", 2026)
        .unwrap()
        .locale("fr")
        .get()
        .unwrap();
    assert!(de_fr.iter().any(|h| h.name == "New Year's Day"));
}

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

#[test]
fn range_queries() {
    let cal = Holidays::for_country("US", 2026).unwrap();
    let summer = cal.get_in_range(d("2026-06-01"), d("2026-07-31")).unwrap();
    assert_eq!(count(&summer), 2);
    assert!(has(
        &summer,
        "Juneteenth National Independence Day",
        "2026-06-19"
    ));
    assert!(has(&summer, "Independence Day", "2026-07-03"));

    // Endpoints are swappable.
    let swapped = cal.get_in_range(d("2026-07-31"), d("2026-06-01")).unwrap();
    assert_eq!(summer, swapped);

    // Ranges cross years independently of the configured year.
    let cross = cal.get_in_range(d("2026-12-20"), d("2027-01-05")).unwrap();
    assert_eq!(count(&cross), 2);
    assert!(has(&cross, "Christmas", "2026-12-25"));
    assert!(has(&cross, "New Year's Day", "2027-01-01"));

    // String endpoints: year, year-month, full date.
    assert_eq!(count(&cal.get_in_range_str("2026", "2026").unwrap()), 11);
    assert_eq!(
        count(&cal.get_in_range_str("2026-06", "2026-06").unwrap()),
        1
    );
    // December 9999 parses: the last day of the last supported month.
    assert_eq!(
        count(&cal.get_in_range_str("9999-12", "9999-12").unwrap()),
        1
    );
    assert_eq!(
        count(&cal.get_in_range_str("2026-12-25", "2026-12-25").unwrap()),
        1
    );
}

#[test]
fn upcoming_and_names() {
    let cal = Holidays::for_country("US", 2026).unwrap();
    let next = cal.get_upcoming_from(d("2026-12-20"), 3).unwrap();
    assert_eq!(count(&next), 3);
    assert_eq!(next[0].date, d("2026-12-25"));
    assert_eq!(next[1].date, d("2027-01-01"));
    assert_eq!(next[2].date, d("2027-01-18"));
    assert!(cal
        .get_upcoming_from(d("2026-12-20"), 0)
        .unwrap()
        .is_empty());

    assert_eq!(
        cal.get_name(d("2026-12-25")).unwrap().as_deref(),
        Some("Christmas")
    );
    assert_eq!(cal.get_name(d("2026-12-24")).unwrap(), None);
    assert!(cal.is_holiday(d("2026-12-25")).unwrap());
    assert!(!cal.is_holiday(d("2026-12-24")).unwrap());
    // The date's own year is used, not the configured year.
    assert!(cal.is_holiday(d("2027-01-01")).unwrap());
}

#[test]
fn long_weekends() {
    let de = Holidays::for_country("DE", 2026).unwrap();
    let four = de.get_long_weekends(4).unwrap();
    assert_eq!(four.len(), 1);
    assert_eq!(four[0].start_date, d("2026-04-03"));
    assert_eq!(four[0].end_date, d("2026-04-06"));
    assert_eq!(four[0].day_count, 4);
    // Japan 2026 has two runs: Golden Week (29 April-6 May, span 8)
    // and Respect/Autumnal (21-23 September, span 3).
    let jp = Holidays::for_country("JP", 2026).unwrap();
    let jp_four = jp.get_long_weekends(4).unwrap();
    assert_eq!(jp_four.len(), 1);
    assert_eq!(jp_four[0].start_date, d("2026-04-29"));
    assert_eq!(jp_four[0].end_date, d("2026-05-06"));
    assert_eq!(jp_four[0].day_count, 8);
    let jp_two = jp.get_long_weekends(2).unwrap();
    assert_eq!(jp_two.len(), 2);
    assert_eq!(jp_two[1].start_date, d("2026-09-21"));
    assert_eq!(jp_two[1].end_date, d("2026-09-23"));
}

#[test]
fn get_by_type_filters() {
    let bw = Holidays::for_country("DE", 2026)
        .unwrap()
        .locale("en")
        .region("DE-BW")
        .unwrap();
    assert_eq!(bw.get_by_type(HolidayType::Regional).unwrap().len(), 3);
    assert_eq!(bw.get_by_type(HolidayType::National).unwrap().len(), 9);
    let jp = Holidays::for_country("JP", 2026).unwrap();
    assert_eq!(jp.get_by_type(HolidayType::Observed).unwrap().len(), 2);
}

// ---------------------------------------------------------------------------
// Business days
// ---------------------------------------------------------------------------

#[test]
fn business_days_us_christmas_week_2026() {
    let us = Holidays::for_country("US", 2026).unwrap();
    assert!(!us.is_business_day(d("2026-12-25")).unwrap()); // holiday
    assert!(us.is_business_day(d("2026-12-24")).unwrap());
    assert!(!us.is_business_day(d("2026-12-26")).unwrap()); // Saturday
    assert!(!us.is_business_day(d("2026-12-27")).unwrap()); // Sunday
    assert_eq!(
        us.next_business_day(d("2026-12-24")).unwrap(),
        d("2026-12-28")
    );
    assert_eq!(
        us.add_business_days(d("2026-12-24"), 1).unwrap(),
        d("2026-12-28")
    );
    assert_eq!(
        us.add_business_days(d("2026-12-28"), -1).unwrap(),
        d("2026-12-24")
    );
    assert_eq!(
        us.add_business_days(d("2026-12-24"), 0).unwrap(),
        d("2026-12-24")
    );
    assert_eq!(
        us.business_days_between(d("2026-12-24"), d("2026-12-29"))
            .unwrap(),
        2
    );
    assert_eq!(
        us.business_days_between(d("2026-12-29"), d("2026-12-24"))
            .unwrap(),
        -2
    );
    assert_eq!(
        us.business_days_between(d("2026-12-24"), d("2026-12-24"))
            .unwrap(),
        0
    );
}

// ---------------------------------------------------------------------------
// Custom holidays and serde
// ---------------------------------------------------------------------------

#[test]
fn custom_holidays_merge_in() {
    let cal = Holidays::for_country("US", 2026)
        .unwrap()
        .with_custom_holiday("Company Day", d("2026-12-24"));
    assert!(cal.is_holiday(d("2026-12-24")).unwrap());
    assert_eq!(
        cal.get_name(d("2026-12-24")).unwrap().as_deref(),
        Some("Company Day")
    );
    assert!(!cal.is_business_day(d("2026-12-24")).unwrap());
    // Same date, different name is kept alongside the national holiday.
    let both = Holidays::for_country("US", 2026)
        .unwrap()
        .with_custom_holiday("Office Party", d("2026-12-25"))
        .get()
        .unwrap();
    assert_eq!(both.iter().filter(|h| h.date == d("2026-12-25")).count(), 2);
    // Same date and name is dropped.
    let dup = Holidays::for_country("US", 2026)
        .unwrap()
        .with_custom_holiday("Christmas", d("2026-12-25"))
        .get()
        .unwrap();
    assert_eq!(dup.iter().filter(|h| h.date == d("2026-12-25")).count(), 1);
}

#[test]
fn holiday_json_matches_upstream_shape() {
    let us = en("US", 2026);
    let christmas = us.iter().find(|h| h.name == "Christmas").unwrap();
    let json = serde_json::to_string(christmas).unwrap();
    assert_eq!(
        json,
        r#"{"name":"Christmas","date":"2026-12-25","type":"national","region":null}"#
    );
    let back: rupirate_holidays::Holiday = serde_json::from_str(&json).unwrap();
    assert_eq!(&back, christmas);

    let bw = Holidays::for_country("DE", 2026)
        .unwrap()
        .locale("en")
        .region("DE-BW")
        .unwrap()
        .get()
        .unwrap();
    let epiphany = bw.iter().find(|h| h.name == "Epiphany").unwrap();
    let json = serde_json::to_string(epiphany).unwrap();
    assert!(json.contains(r#""type":"regional""#));
    assert!(json.contains(r#""region":"DE-BW""#));
    let back: rupirate_holidays::Holiday = serde_json::from_str(&json).unwrap();
    assert_eq!(&back, epiphany);
}

#[test]
fn static_list_and_has() {
    assert_eq!(Holidays::list("US", 2026).len(), 11);
    assert!(Holidays::list("ZZ", 2026).is_empty());
    assert!(Holidays::list("US", 0).is_empty());
    assert!(Holidays::has("be"));
    assert!(Holidays::has("EL"));
    assert_eq!(Holidays::countries().len(), 26);
}
