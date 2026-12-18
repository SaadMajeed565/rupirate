//! Date periods and intervals: overlap, contains, boundaries.
//!
//! A [`Period`] is an interval over [`chrono::DateTime<Utc>`] with a
//! [`Precision`] (year, month, day, hour, minute, second) and a
//! [`Boundaries`] style (which endpoints are included). [`Period::new`]
//! builds the usual half-open interval `[start, end)` at second
//! precision; [`Period::make`] builds any precision and boundary style,
//! rounding endpoints down first, as in Spatie's `spatie/period`.
//!
//! [`PeriodCollection`] groups periods and offers set operations over
//! the whole group: overlap all, subtract, gaps, union, outer
//! boundaries. [`visualize`] renders labeled periods as text bars.
//!
//! ```rust
//! use chrono::{TimeZone, Utc};
//! use rupirate_period::Period;
//!
//! let jan = Period::new(
//!     Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
//!     Utc.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap(),
//! ).unwrap();
//! let mid_jan = Period::new(
//!     Utc.with_ymd_and_hms(2026, 1, 15, 0, 0, 0).unwrap(),
//!     Utc.with_ymd_and_hms(2026, 1, 20, 0, 0, 0).unwrap(),
//! ).unwrap();
//! assert!(jan.contains_period(&mid_jan));
//! assert!(jan.overlaps(&mid_jan));
//!
//! // Day precision with both endpoints included, as in
//! // Spatie's `Period::make('2026-01-01', '2026-01-31')`.
//! let month = Period::from_date_strs("2026-01-01", "2026-01-31").unwrap();
//! assert_eq!(month.length(), 31);
//! assert_eq!(month.iter().count(), 31);
//! ```

mod boundaries;
mod collection;
mod duration;
mod error;
mod iter;
mod period;
mod precision;
mod visualizer;

pub use boundaries::Boundaries;
pub use collection::PeriodCollection;
pub use duration::PeriodDuration;
pub use error::PeriodError;
pub use iter::PeriodIter;
pub use period::Period;
pub use precision::Precision;
pub use visualizer::visualize;
