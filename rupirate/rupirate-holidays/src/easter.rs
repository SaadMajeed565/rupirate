//! Easter computation (Gregorian and Orthodox).

use chrono::{Duration, NaiveDate};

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
