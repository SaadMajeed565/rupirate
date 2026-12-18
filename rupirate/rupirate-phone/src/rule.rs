//! The phone number as a framework validation rule.

use laravel::validation::{Field, RuleError, ValidationRule};

use crate::config::PhoneConfig;
use crate::country::Country;
use crate::error::PhoneError;
use crate::number::{NumberType, PhoneNumber};

/// A validation rule that requires a field to be a real phone
/// number, optionally from named countries or of named types.
///
/// Attach it in a validated request:
///
/// ```ignore
/// use laravel::validation::Validate;
/// use rupirate::phone::{Country, PhoneRule};
///
/// #[derive(serde::Deserialize, Validate)]
/// #[validate(anyone)]
/// struct Signup {
///     #[validate(required, PhoneRule::new())]
///     phone: String,
///     #[validate(required, PhoneRule::new().country(Country::from_code("PK").unwrap()).mobile())]
///     mobile: String,
/// }
/// ```
///
/// The country constraint reads the country detected from the
/// number's own digits. A submitted value cannot claim a country
/// its digits do not support, and a national number is read in the
/// rule's country (or `PHONE_DEFAULT_COUNTRY`) before detection, so
/// `0300 1234567` under a `PK` rule is a Pakistani number and the
/// same digits under a `US` rule are not smuggled through as one.
///
/// A value that is not text (a number, a list, an object, a file)
/// is rejected: a phone number submitted as a JSON number has
/// already lost its `+` and any leading zero, and accepting it
/// would store a different number from the one the user typed.
#[derive(Debug, Clone, Default)]
pub struct PhoneRule {
    countries: Vec<Country>,
    types: Vec<NumberType>,
    lenient: bool,
}

impl PhoneRule {
    /// A rule that accepts any valid phone number from anywhere.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Also require the number to belong to `country`. Call it
    /// more than once to allow several countries. The first named
    /// country is also the country national numbers are read in.
    #[must_use]
    pub fn country(mut self, country: Country) -> Self {
        if !self.countries.contains(&country) {
            self.countries.push(country);
        }
        self
    }

    /// Also require the number to belong to one of `countries`.
    #[must_use]
    pub fn countries(mut self, countries: impl IntoIterator<Item = Country>) -> Self {
        for country in countries {
            self = self.country(country);
        }
        self
    }

    /// Also require the number to be one of `types`. Call it more
    /// than once to allow several types.
    #[must_use]
    pub fn types(mut self, types: impl IntoIterator<Item = NumberType>) -> Self {
        for kind in types {
            if !self.types.contains(&kind) {
                self.types.push(kind);
            }
        }
        self
    }

    /// Require a mobile number. Numbers the metadata cannot tell
    /// apart from fixed lines are rejected, not guessed at.
    #[must_use]
    pub fn mobile(self) -> Self {
        self.types([NumberType::Mobile])
    }

    /// Require a fixed-line (landline) number.
    #[must_use]
    pub fn fixed_line(self) -> Self {
        self.types([NumberType::FixedLine])
    }

    /// Accept numbers that are possible but not valid, as
    /// [`PhoneNumber::is_possible`] checks. Country and type
    /// constraints still apply. Use this only when storing a
    /// doubtful number beats rejecting a real one.
    #[must_use]
    pub fn lenient(mut self) -> Self {
        self.lenient = true;
        self
    }

    /// Check one submitted value against the rule, without the
    /// framework. `default_country` is where national numbers are
    /// read from when the rule names no country; the validation
    /// pipeline passes `PHONE_DEFAULT_COUNTRY` here.
    ///
    /// # Errors
    ///
    /// [`PhoneError`] naming why the value was rejected.
    pub fn check(
        &self,
        value: &str,
        default_country: Option<Country>,
    ) -> Result<PhoneNumber, PhoneError> {
        let read_in = self.countries.first().copied().or(default_country);
        let number = PhoneNumber::parse(value, read_in)?;
        if self.lenient {
            if !number.is_possible() {
                return Err(PhoneError::NotValid);
            }
        } else {
            number.validate()?;
        }
        if !self.countries.is_empty() {
            match number.country() {
                Some(country) if self.countries.contains(&country) => {}
                _ => return Err(PhoneError::CountryNotAllowed),
            }
        }
        if !self.types.is_empty() && !self.types.contains(&number.number_type()) {
            return Err(PhoneError::TypeNotAllowed);
        }
        Ok(number)
    }
}

impl ValidationRule for PhoneRule {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let Some(value) = field.value.and_then(|value| value.as_str()) else {
            return Err(field.reject("The :attribute field must be a valid phone number."));
        };
        let default_country = laravel::resolve::<PhoneConfig>()
            .await
            .ok()
            .and_then(|config| config.country().ok().flatten());
        match self.check(value, default_country) {
            Ok(_) => Ok(()),
            Err(_) => Err(field.reject("The :attribute field must be a valid phone number.")),
        }
    }
}
