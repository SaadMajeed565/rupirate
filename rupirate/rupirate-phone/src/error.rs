//! Why a phone number was rejected.

use std::fmt;

/// Why parsing or validating a phone number failed.
///
/// The variants separate "this is not a phone number at all" from
/// "this parses, but the metadata says it cannot exist", because a
/// form usually wants to report the second differently from the
/// first. Error messages never echo the submitted value back, so a
/// hostile value cannot inject itself into a log line or a page
/// through an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhoneError {
    /// The input was empty or only whitespace.
    Empty,
    /// The input was longer than any real phone number with an
    /// extension can be. Rejected before parsing, so oversized
    /// input never reaches the metadata patterns.
    TooLong,
    /// The input contained control characters or other characters
    /// that never appear in a phone number.
    InvalidCharacters,
    /// The input could not be parsed as a phone number. Without a
    /// leading `+` or `00`, a default country is required.
    Unparseable,
    /// The number parses, but no country uses its calling code.
    InvalidCountryCode,
    /// The number parses, but it is not a valid number for its
    /// country: wrong length, or a prefix the country never assigns.
    NotValid,
    /// The number is valid, but its detected country is not one of
    /// the countries the caller allowed.
    CountryNotAllowed,
    /// The number is valid, but its type (mobile, fixed line, and
    /// so on) is not one of the types the caller allowed.
    TypeNotAllowed,
}

impl fmt::Display for PhoneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::Empty => "the phone number is empty",
            Self::TooLong => "the phone number is too long",
            Self::InvalidCharacters => "the phone number contains invalid characters",
            Self::Unparseable => "the value is not a phone number",
            Self::InvalidCountryCode => "the phone number has an unknown country calling code",
            Self::NotValid => "the phone number is not valid for its country",
            Self::CountryNotAllowed => "the phone number is not from an allowed country",
            Self::TypeNotAllowed => "the phone number is not an allowed type of number",
        };
        f.write_str(message)
    }
}

impl std::error::Error for PhoneError {}
