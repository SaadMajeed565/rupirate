//! Tests that mirror the code examples in DOCUMENTATION.md, so the
//! examples stay compilable and correct as the API changes.
use chrono::NaiveDate;
use rupirate_holidays::{HolidayType, Holidays, HolidaysError};

#[test]
fn doc_checking_a_date() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("US", 2026)?;
    let christmas = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
    assert!(calendar.is_holiday(christmas)?);
    assert_eq!(calendar.get_name(christmas)?.as_deref(), Some("Christmas"));
    assert!(!calendar.is_holiday(christmas - chrono::Duration::days(1))?);
    assert_eq!(
        calendar.get_name(christmas - chrono::Duration::days(1))?,
        None
    );
    Ok(())
}

#[test]
fn doc_germany_1990() -> Result<(), HolidaysError> {
    let de_1990 = Holidays::for_country("DE", 1990)?.locale("en").get()?;
    assert!(de_1990
        .iter()
        .any(|h| h.name == "German Unity Day" && h.date.to_string() == "1990-06-17"));
    Ok(())
}

#[test]
fn doc_australia_wa() -> Result<(), HolidaysError> {
    let wa = Holidays::for_country("AU", 2026)?.region("wa")?;
    let holidays = wa.get()?;
    assert!(holidays
        .iter()
        .any(|h| h.name == "King's Birthday" && h.date.to_string() == "2026-09-28"));
    Ok(())
}

#[test]
fn doc_serializing() -> Result<(), HolidaysError> {
    let holidays = Holidays::for_country("US", 2026)?.get()?;
    let christmas = holidays.iter().find(|h| h.name == "Christmas").unwrap();
    let json = serde_json::to_string(christmas).unwrap();
    assert_eq!(
        json,
        r#"{"name":"Christmas","date":"2026-12-25","type":"national","region":null}"#
    );
    let back: rupirate_holidays::Holiday = serde_json::from_str(&json).unwrap();
    assert_eq!(&back, christmas);
    Ok(())
}

#[test]
fn doc_business_days() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("US", 2026)?;
    let eve = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
    assert!(calendar.is_business_day(eve)?);
    assert_eq!(calendar.next_business_day(eve)?.to_string(), "2026-12-28");
    assert_eq!(
        calendar.add_business_days(eve, 1)?.to_string(),
        "2026-12-28"
    );
    assert_eq!(
        calendar.business_days_between(eve, NaiveDate::from_ymd_opt(2026, 12, 29).unwrap())?,
        2
    );
    Ok(())
}

#[test]
fn doc_types_and_regions() -> Result<(), HolidaysError> {
    let calendar = Holidays::for_country("DE", 2026)?.region("DE-BW")?;
    let regional = calendar.get_by_type(HolidayType::Regional)?;
    assert_eq!(regional.len(), 3);
    let national = calendar.get_by_type(HolidayType::National)?;
    assert_eq!(national.len(), 9);
    assert!(Holidays::for_country("DE", 2026)?.region("DE-XX").is_err());
    assert!(Holidays::for_country("AU", 2026)?.region("ACT").is_err());
    let us = Holidays::for_country("US", 2026)?.region("US-CA")?;
    assert_eq!(us.get()?.len(), 11);
    Ok(())
}
