//! A parsed phone number: validation, formatting, and detection.

use std::fmt;
use std::str::FromStr;

use phonenumber::metadata::DATABASE;
use phonenumber::Mode;

use crate::country::Country;
use crate::error::PhoneError;

/// The longest input [`PhoneNumber::parse`] accepts, in bytes. A
/// real number is at most 15 digits plus a calling code, formatting,
/// and an extension; 64 bytes leaves generous room for all three
/// while keeping oversized input away from the metadata patterns.
pub const MAX_INPUT_BYTES: usize = 64;

/// How a [`PhoneNumber`] is written out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhoneFormat {
    /// E.164: `+14155550132`. No spaces, no decoration. This is
    /// the form to store in a database and to hand to an SMS
    /// provider.
    E164,
    /// International: `+1 415-555-0132`. Calling code plus the
    /// country's own grouping. For display to a reader abroad.
    International,
    /// National: `(415) 555-0132`. The form dialled inside the
    /// number's own country, trunk prefix included where the
    /// country uses one.
    National,
    /// RFC 3966 `tel:` URI form: `tel:+1-415-555-0132`, with
    /// `;ext=` for an extension. For links.
    Rfc3966,
}

/// What kind of line a number is, as far as the metadata can tell.
///
/// Some countries cannot distinguish mobile from fixed line by the
/// digits alone (the United States is the usual example); those
/// numbers report [`NumberType::FixedLineOrMobile`], and a rule that
/// allows only mobiles rejects them rather than guessing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NumberType {
    /// A fixed (landline) number.
    FixedLine,
    /// A mobile number.
    Mobile,
    /// Fixed line or mobile; the digits do not say which.
    FixedLineOrMobile,
    /// A freephone number.
    TollFree,
    /// A premium-rate number, charged above the normal rate.
    PremiumRate,
    /// A shared-cost number.
    SharedCost,
    /// A voice-over-IP number.
    Voip,
    /// A personal number routed to a person, not a place.
    PersonalNumber,
    /// A pager.
    Pager,
    /// A universal access number.
    Uan,
    /// A voicemail access number.
    Voicemail,
    /// An emergency number, such as 112 or 911.
    Emergency,
    /// A short code, dialled in fewer digits than a full number.
    ShortCode,
    /// A standard-rate number.
    StandardRate,
    /// A carrier selection code.
    Carrier,
    /// A number that cannot be dialled internationally.
    NoInternational,
    /// The metadata cannot classify the number.
    Unknown,
}

impl NumberType {
    fn from_backend(kind: phonenumber::Type) -> Self {
        use phonenumber::Type as Backend;
        match kind {
            Backend::FixedLine => Self::FixedLine,
            Backend::Mobile => Self::Mobile,
            Backend::FixedLineOrMobile => Self::FixedLineOrMobile,
            Backend::TollFree => Self::TollFree,
            Backend::PremiumRate => Self::PremiumRate,
            Backend::SharedCost => Self::SharedCost,
            Backend::Voip => Self::Voip,
            Backend::PersonalNumber => Self::PersonalNumber,
            Backend::Pager => Self::Pager,
            Backend::Uan => Self::Uan,
            Backend::Voicemail => Self::Voicemail,
            Backend::Emergency => Self::Emergency,
            Backend::ShortCode => Self::ShortCode,
            Backend::StandardRate => Self::StandardRate,
            Backend::Carrier => Self::Carrier,
            Backend::NoInternational => Self::NoInternational,
            Backend::Unknown => Self::Unknown,
        }
    }
}

/// A phone number, parsed against the libphonenumber metadata.
///
/// Parsing and validity are separate, as they are upstream:
/// [`parse`](Self::parse) accepts anything shaped like a number for
/// its country, and [`is_valid`](Self::is_valid) then asks the
/// metadata whether the number can actually exist. Use
/// [`parse_valid`](Self::parse_valid) when you want both in one
/// step, which is most of the time.
///
/// The framework's own `laravel::sms::PhoneNumber` only checks that
/// a recipient looks sendable. This type is the full layer above
/// it: country detection, number type, and national and
/// international formatting. Convert with
/// [`to_sms_recipient`](Self::to_sms_recipient) when you send.
#[derive(Debug, Clone)]
pub struct PhoneNumber {
    inner: phonenumber::PhoneNumber,
}

impl PhoneNumber {
    /// Parse a number. A number written with a leading `+` or `00`
    /// carries its own country; a national number such as
    /// `0300 1234567` needs `default_country` to say where it is
    /// dialled from, and fails without one.
    ///
    /// Input is checked before it reaches the parser: empty,
    /// oversized, or control-character-bearing values are rejected
    /// outright, so a formatted number can never carry a newline or
    /// other injected character into a header, a log, or a page.
    ///
    /// # Errors
    ///
    /// Returns [`PhoneError`] when the input is empty, too long,
    /// contains invalid characters, or cannot be parsed.
    pub fn parse(input: &str, default_country: Option<Country>) -> Result<Self, PhoneError> {
        let input = checked_input(input)?;
        let normalized = normalize_international_prefix(&normalize_parenthesized_plus(input));
        let inner = phonenumber::parse(default_country.map(|country| country.id()), &normalized)
            .map_err(|_| parse_error(&normalized))?;
        Ok(Self { inner })
    }

    /// Parse a number and require it to be valid for its country:
    /// right length, and a prefix the country actually assigns.
    ///
    /// # Errors
    ///
    /// As [`parse`](Self::parse), plus [`PhoneError::NotValid`] or
    /// [`PhoneError::InvalidCountryCode`] when the metadata rejects
    /// the number.
    pub fn parse_valid(input: &str, default_country: Option<Country>) -> Result<Self, PhoneError> {
        let number = Self::parse(input, default_country)?;
        number.validate()?;
        Ok(number)
    }

    /// Whether the metadata says this number can exist: a known
    /// calling code, the right length, and an assigned prefix.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        phonenumber::is_valid(&self.inner)
    }

    /// Whether the number could exist, without checking that its
    /// prefix is assigned: a known calling code and region, and a
    /// national length inside the E.164 bounds. This is the lenient
    /// check behind [`PhoneRule::lenient`](crate::PhoneRule::lenient):
    /// it accepts numbers that are possible but not valid, for
    /// forms that would rather store a doubtful number than reject
    /// a real one the metadata has not caught up with.
    #[must_use]
    pub fn is_possible(&self) -> bool {
        let national_len = self.national_number().len();
        self.inner.metadata(&DATABASE).is_some() && (4..=15).contains(&national_len)
    }

    /// Require the number to be valid, as [`is_valid`](Self::is_valid)
    /// checks, naming the failure when it is not.
    ///
    /// # Errors
    ///
    /// [`PhoneError::InvalidCountryCode`] when no country uses the
    /// calling code, [`PhoneError::NotValid`] otherwise.
    pub fn validate(&self) -> Result<(), PhoneError> {
        if self.is_valid() {
            return Ok(());
        }
        if self.inner.metadata(&DATABASE).is_none() {
            return Err(PhoneError::InvalidCountryCode);
        }
        Err(PhoneError::NotValid)
    }

    /// The country the number's digits place it in, or `None` when
    /// the metadata cannot place it. Detected from the digits,
    /// never from anything the caller claimed.
    #[must_use]
    pub fn country(&self) -> Option<Country> {
        self.inner.country().id().map(Country::from_id)
    }

    /// The country calling code: `1` for the United States, `92`
    /// for Pakistan. Several countries can share one code.
    #[must_use]
    pub fn calling_code(&self) -> u16 {
        self.inner.country().code()
    }

    /// The national significant number: the digits after the
    /// calling code, without a trunk prefix, as a string so leading
    /// zeros a country keeps (Italy is the usual example) survive.
    #[must_use]
    pub fn national_number(&self) -> String {
        let e164 = self.format(PhoneFormat::E164);
        let digits = e164.trim_start_matches('+');
        let code = self.calling_code().to_string();
        digits.strip_prefix(&code).unwrap_or(digits).to_owned()
    }

    /// The extension, when the input carried one (`ext. 123`,
    /// `x123`), as digits.
    #[must_use]
    pub fn extension(&self) -> Option<String> {
        self.inner
            .extension()
            .map(|extension| extension.to_string())
    }

    /// What kind of line the number is, as far as the metadata can
    /// tell. See [`NumberType`].
    #[must_use]
    pub fn number_type(&self) -> NumberType {
        NumberType::from_backend(self.inner.number_type(&DATABASE))
    }

    /// Whether the number is a mobile. A
    /// [`NumberType::FixedLineOrMobile`] number is not counted as
    /// mobile: the digits do not prove it.
    #[must_use]
    pub fn is_mobile(&self) -> bool {
        self.number_type() == NumberType::Mobile
    }

    /// Write the number in one of the [`PhoneFormat`] forms. The
    /// output is built from the parsed digits, so it contains only
    /// the characters that form allows, whatever the input held.
    #[must_use]
    pub fn format(&self, format: PhoneFormat) -> String {
        let mode = match format {
            PhoneFormat::E164 => Mode::E164,
            PhoneFormat::International => Mode::International,
            PhoneFormat::National => Mode::National,
            PhoneFormat::Rfc3966 => Mode::Rfc3966,
        };
        self.inner.format().mode(mode).to_string()
    }

    /// The E.164 form, `+14155550132`: the form to store and to
    /// compare. Two inputs for the same number produce the same
    /// E.164 string however they were written.
    #[must_use]
    pub fn to_e164(&self) -> String {
        self.format(PhoneFormat::E164)
    }

    /// The framework's SMS recipient type, carrying the E.164 form,
    /// ready for `laravel::sms::to(...)`. The framework checks the
    /// recipient again at send time; an E.164 number from here
    /// passes that check by construction.
    #[must_use]
    pub fn to_sms_recipient(&self) -> laravel::sms::PhoneNumber {
        laravel::sms::PhoneNumber::new(self.to_e164())
    }
}

/// Two numbers are equal when they are the same number: same E.164
/// form and same extension, however each was written. The backend
/// also remembers how the calling code was supplied, and that must
/// not make `0300 1234567` in Pakistan a different number from
/// `+92 300 1234567`.
impl PartialEq for PhoneNumber {
    fn eq(&self, other: &Self) -> bool {
        self.to_e164() == other.to_e164() && self.extension() == other.extension()
    }
}

impl Eq for PhoneNumber {}

impl std::hash::Hash for PhoneNumber {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.to_e164().hash(state);
        self.extension().hash(state);
    }
}

/// `( +92 ) 300 1234567` is a common written form the backend
/// parser rejects. Rewrite a leading parenthesized `+` to a plain
/// one; anything else is left for the parser to judge.
fn normalize_parenthesized_plus(input: &str) -> String {
    let trimmed = input.trim_start();
    if let Some(rest) = trimmed.strip_prefix('(') {
        let rest = rest.trim_start();
        if let Some(after_plus) = rest.strip_prefix('+') {
            if let Some(close) = after_plus.find(')') {
                let (code, tail) = after_plus.split_at(close);
                if code.trim().bytes().all(|byte| byte.is_ascii_digit()) {
                    return format!("+{} {}", code.trim(), tail[1..].trim_start());
                }
            }
        }
    }
    input.to_owned()
}

/// `00` is the international call prefix in most of the world,
/// and people write it in place of `+`. The backend only knows a
/// number's own region prefix, so without a default country it
/// cannot read `0092 ...`. Rewrite a leading `00` to `+`.
fn normalize_international_prefix(input: &str) -> String {
    let trimmed = input.trim_start();
    if let Some(rest) = trimmed.strip_prefix("00") {
        if rest.trim_start().starts_with(|c: char| c.is_ascii_digit()) {
            return format!("+{}", rest.trim_start());
        }
    }
    input.to_owned()
}

/// Name a parse failure. An international number whose calling
/// code no country uses is `InvalidCountryCode`, not merely
/// unparseable, so a form can say what is actually wrong.
fn parse_error(input: &str) -> PhoneError {
    let digits: String = input
        .trim_start()
        .strip_prefix('+')
        .or_else(|| input.trim_start().strip_prefix("00"))
        .map(|rest| {
            rest.chars()
                .take_while(|c| c.is_ascii_digit() || *c == ' ')
                .filter(|c| c.is_ascii_digit())
                .collect()
        })
        .unwrap_or_default();
    if digits.len() >= 4 {
        let known = (1..=3).any(|len| {
            digits[..len]
                .parse::<u16>()
                .is_ok_and(|code| DATABASE.by_code(&code).is_some())
        });
        if !known {
            return PhoneError::InvalidCountryCode;
        }
    }
    PhoneError::Unparseable
}

/// Reject input that must never reach the parser, and return the
/// trimmed value. Control characters are the header- and
/// log-injection vector; the length cap keeps hostile input away
/// from the metadata patterns.
fn checked_input(input: &str) -> Result<&str, PhoneError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(PhoneError::Empty);
    }
    if input.len() > MAX_INPUT_BYTES {
        return Err(PhoneError::TooLong);
    }
    if input.chars().any(|c| c.is_control()) {
        return Err(PhoneError::InvalidCharacters);
    }
    Ok(input)
}

impl fmt::Display for PhoneNumber {
    /// The E.164 form.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_e164())
    }
}

impl FromStr for PhoneNumber {
    type Err = PhoneError;

    /// Parse an international number (leading `+` or `00`) and
    /// require it to be valid. A national number needs
    /// [`PhoneNumber::parse_valid`] with its country.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_valid(s, None)
    }
}
