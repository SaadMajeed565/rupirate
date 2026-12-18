//! Countries: the ISO region a number belongs to.

use std::fmt;
use std::str::FromStr;

use phonenumber::country::Id;

use crate::number::PhoneNumber;

/// A country (region) a phone number can belong to, identified by
/// its two-letter ISO code, such as `US` or `PK`.
///
/// A `Country` is only ever constructed from a code the phone
/// metadata knows, so holding one means the region exists. The
/// calling code (`1` for the US, `92` for Pakistan) is a different
/// thing: several countries share one calling code, and a number's
/// country is detected from its full digits, never from the calling
/// code alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Country(Id);

impl Country {
    /// The country for a two-letter ISO code, case-insensitively:
    /// `Country::from_code("pk")` and `Country::from_code("PK")`
    /// are the same country. Anything that is not exactly two
    /// letters naming a known region returns `None`, so a value
    /// like `PK; DROP` or `USA` never becomes a country.
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        let code = code.trim();
        if code.len() != 2 || !code.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            return None;
        }
        let upper = code.to_ascii_uppercase();
        upper.parse::<Id>().ok().map(Self)
    }

    /// The two-letter ISO code, uppercase, such as `"PK"`.
    #[must_use]
    pub fn code(&self) -> &str {
        self.0.as_ref()
    }

    pub(crate) fn id(&self) -> Id {
        self.0
    }

    pub(crate) fn from_id(id: Id) -> Self {
        Self(id)
    }
}

impl fmt::Display for Country {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl FromStr for Country {
    type Err = crate::error::PhoneError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_code(s).ok_or(crate::error::PhoneError::InvalidCountryCode)
    }
}

impl serde::Serialize for Country {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.code())
    }
}

impl<'de> serde::Deserialize<'de> for Country {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = String::deserialize(deserializer)?;
        Self::from_code(&code).ok_or_else(|| serde::de::Error::custom("unknown country code"))
    }
}

/// Lookups over the countries the phone metadata knows.
pub struct Countries;

impl Countries {
    /// The country for a two-letter ISO code, as
    /// [`Country::from_code`].
    #[must_use]
    pub fn by_code(code: &str) -> Option<Country> {
        Country::from_code(code)
    }

    /// The country a parsed number was detected to belong to, or
    /// `None` when the metadata cannot place it (an unknown calling
    /// code, or a shared calling code with no matching region).
    ///
    /// Detection reads the number's digits. A caller cannot claim a
    /// country the digits do not support, which is what makes the
    /// country constraint in [`PhoneRule`](crate::PhoneRule) safe to
    /// enforce against user input.
    #[must_use]
    pub fn for_number(number: &PhoneNumber) -> Option<Country> {
        number.country()
    }

    /// Every country the metadata knows, sorted by ISO code. For
    /// a country picker: pair each code with your own display
    /// names, which this package does not carry.
    #[must_use]
    pub fn all() -> Vec<Country> {
        let mut countries: Vec<Country> = phonenumber::metadata::DATABASE
            .iter()
            .filter_map(|metadata| Country::from_code(metadata.id()))
            .collect();
        countries.sort_by_key(|country| country.code().to_owned());
        countries.dedup();
        countries
    }

    /// Whether a two-letter code names a known country.
    #[must_use]
    pub fn exists(code: &str) -> bool {
        Country::from_code(code).is_some()
    }
}
