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

mod calendar;
mod countries;
mod easter;
mod holiday;
mod i18n;

pub use calendar::Holidays;
pub use easter::{easter_sunday, orthodox_easter};
pub use holiday::{Holiday, HolidayType, HolidaysError, LongWeekend};

/// Country codes with a built-in holiday table.
pub fn supported_countries() -> &'static [&'static str] {
    countries::COUNTRIES
}
