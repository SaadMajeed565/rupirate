//! Storing a phone number.
//!
//! Laravel Rust models hold typed columns, so the cast here is
//! the type itself: [`PhoneNumber`] serializes as its E.164 string and
//! deserializes by parsing and validating, which makes it safe to
//! use in a JSON column, a validated request, or any serde
//! boundary. For a plain text column, store
//! [`PhoneNumber::to_e164`] and read it back with
//! [`PhoneCast::from_storage`].

use crate::error::PhoneError;
use crate::number::PhoneNumber;

/// The storage side of the cast: E.164 text in, validated number
/// out. Kept as its own concept so the rule "what we store" has one
/// home, separate from parsing user input in whatever form they
/// typed it.
pub struct PhoneCast;

impl PhoneCast {
    /// The value to store for a number: its E.164 form. Storing
    /// one canonical form is what makes equality, uniqueness, and
    /// lookup by number work.
    #[must_use]
    pub fn to_storage(number: &PhoneNumber) -> String {
        // Extension is part of identity (Eq/Hash), so storage must
        // carry it or a round-trip silently changes the number.
        match number.extension() {
            Some(extension) => format!("{};ext={extension}", number.to_e164()),
            None => number.to_e164(),
        }
    }

    /// Read a stored value back. The stored form must be a valid
    /// international number; anything else means the column was
    /// written outside this package, and it is rejected rather
    /// than silently trusted.
    ///
    /// # Errors
    ///
    /// [`PhoneError`] when the stored value is not a valid
    /// international number.
    pub fn from_storage(stored: &str) -> Result<PhoneNumber, PhoneError> {
        match stored.split_once(";ext=") {
            Some((base, extension)) => {
                if extension.is_empty()
                    || extension.len() > 20
                    || !extension.bytes().all(|b| b.is_ascii_digit())
                {
                    return Err(PhoneError::Unparseable);
                }
                PhoneNumber::parse_valid(&format!("{base} ext. {extension}"), None)
            }
            None => PhoneNumber::parse_valid(stored, None),
        }
    }
}

impl serde::Serialize for PhoneNumber {
    /// Serializes as the E.164 string, such as `"+14155550132"`,
    /// with `;ext=` appended when an extension is present.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&PhoneCast::to_storage(self))
    }
}

impl<'de> serde::Deserialize<'de> for PhoneNumber {
    /// Deserializes by parsing and validating an international
    /// number. A value that is not a valid number fails the whole
    /// deserialization instead of producing a doubtful object.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        PhoneCast::from_storage(&value).map_err(serde::de::Error::custom)
    }
}
