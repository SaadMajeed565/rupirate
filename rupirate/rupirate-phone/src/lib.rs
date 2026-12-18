//! Phone — libphonenumber-grade phone numbers for Laravel Rust.
//!
//! The framework's `laravel::sms::PhoneNumber` only checks that an
//! SMS recipient looks sendable. This package is the layer above
//! it, in the shape of `propaganistas/laravel-phone` rebuilt
//! natively: parse a number in whatever form a user typed it,
//! validate it against the libphonenumber metadata, detect its
//! country and line type from its digits, and write it back as
//! E.164, national, international, or an RFC 3966 `tel:` URI.
//!
//! One concept per type: [`PhoneNumber`] parses, validates, and
//! formats; [`Country`] and [`Countries`] name and detect regions;
//! [`PhoneRule`] is the framework validation rule, with country and
//! type constraints; [`PhoneCast`] is the storage side, E.164 text
//! in and out. Store the E.164 form and every lookup, uniqueness
//! check, and SMS send agrees on what the number is.

pub mod cast;
pub mod config;
pub mod country;
pub mod error;
pub mod number;
pub mod provider;
pub mod rule;

pub use cast::PhoneCast;
pub use config::PhoneConfig;
pub use country::{Countries, Country};
pub use error::PhoneError;
pub use number::{NumberType, PhoneFormat, PhoneNumber, MAX_INPUT_BYTES};
pub use provider::PhoneServiceProvider;
pub use rule::PhoneRule;
