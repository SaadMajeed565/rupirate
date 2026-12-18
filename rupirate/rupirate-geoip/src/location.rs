//! The answer: one location shape above every driver, with the
//! fields providers agree on and honest `None`s where they do not.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::ip::{classify, IpClass};

/// Where a location answer came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LocationSource {
    /// A driver answered just now.
    Driver,
    /// The bounded in-memory cache answered.
    Cache,
    /// The address is not public, so no driver was asked. The
    /// fields are empty unless a fallback filled them.
    NonPublic,
    /// The configured fallback, because the lookup failed and the
    /// caller chose the fail-open `locate` API.
    Fallback,
}

/// The location of one IP address.
///
/// Every field except `ip`, `class`, and `source` is optional,
/// because providers genuinely differ: a country database has no
/// city, IPinfo has no continent, and a private address has no
/// geography at all. Nothing is invented to fill a gap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Location {
    /// The address looked up, normalized.
    pub ip: IpAddr,
    /// What kind of address it is.
    pub class: IpClass,
    /// Where this answer came from.
    pub source: LocationSource,
    /// The driver that produced the answer, such as `maxmind`.
    pub provider: String,
    /// ISO 3166-1 alpha-2 country code, uppercase, such as `PK`.
    pub country_code: Option<String>,
    /// Country name in English.
    pub country: Option<String>,
    /// Continent code, such as `AS`, when the driver provides it.
    pub continent_code: Option<String>,
    /// Whether the country is in the European Union, when known.
    pub is_eu: Option<bool>,
    /// State, province, or region name.
    pub region: Option<String>,
    /// Region code, such as a US state abbreviation, when known.
    pub region_code: Option<String>,
    /// City name.
    pub city: Option<String>,
    /// Postal or ZIP code.
    pub postal_code: Option<String>,
    /// Latitude in degrees, -90 to 90.
    pub latitude: Option<f64>,
    /// Longitude in degrees, -180 to 180.
    pub longitude: Option<f64>,
    /// Accuracy radius in kilometres, when the driver provides it.
    pub accuracy_radius_km: Option<u32>,
    /// IANA time zone name, such as `Asia/Karachi`.
    pub timezone: Option<String>,
    /// Internet service provider name, when known.
    pub isp: Option<String>,
    /// Organization name, when known.
    pub organization: Option<String>,
    /// Autonomous system number, when known.
    pub asn: Option<u32>,
}

impl Location {
    /// An empty location for an address, before a driver fills it.
    #[must_use]
    pub fn empty(ip: IpAddr, provider: &str, source: LocationSource) -> Self {
        Self {
            ip,
            class: classify(ip),
            source,
            provider: provider.to_owned(),
            country_code: None,
            country: None,
            continent_code: None,
            is_eu: None,
            region: None,
            region_code: None,
            city: None,
            postal_code: None,
            latitude: None,
            longitude: None,
            accuracy_radius_km: None,
            timezone: None,
            isp: None,
            organization: None,
            asn: None,
        }
    }

    /// Whether the address is public and a geography is meaningful.
    #[must_use]
    pub fn is_public(&self) -> bool {
        self.class.is_public()
    }

    /// Whether any geography field is present.
    #[must_use]
    pub fn is_located(&self) -> bool {
        self.country_code.is_some() || self.country.is_some() || self.city.is_some()
    }

    /// Drop or repair fields a provider should never have sent:
    /// overlong or control-character text, a malformed country
    /// code, out-of-range coordinates, a malformed time zone. A
    /// hostile or broken provider answer degrades to missing
    /// fields, never to stored garbage.
    pub(crate) fn sanitized(mut self) -> Self {
        self.country_code = self.country_code.and_then(|code| {
            let code = code.trim().to_ascii_uppercase();
            (code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())).then_some(code)
        });
        self.continent_code = self.continent_code.and_then(|code| {
            let code = code.trim().to_ascii_uppercase();
            (code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())).then_some(code)
        });
        self.country = clean_text(self.country);
        self.region = clean_text(self.region);
        self.region_code = clean_text(self.region_code);
        self.city = clean_text(self.city);
        self.postal_code = clean_text(self.postal_code);
        self.isp = clean_text(self.isp);
        self.organization = clean_text(self.organization);
        self.timezone = self.timezone.and_then(|zone| {
            let zone = zone.trim().to_owned();
            (!zone.is_empty()
                && zone.len() <= 64
                && zone
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'+' | b'-')))
            .then_some(zone)
        });
        self.latitude = self
            .latitude
            .filter(|value| value.is_finite() && (-90.0..=90.0).contains(value));
        self.longitude = self
            .longitude
            .filter(|value| value.is_finite() && (-180.0..=180.0).contains(value));
        self
    }
}

fn clean_text(value: Option<String>) -> Option<String> {
    value.and_then(|text| {
        let text = text.trim().to_owned();
        (!text.is_empty() && text.len() <= 256 && !text.chars().any(char::is_control))
            .then_some(text)
    })
}

/// Sanitize a provider error message before it reaches an error
/// value or a log line.
#[cfg(any(feature = "ip-api", feature = "ipinfo", feature = "ipapi"))]
pub(crate) fn clean_message(message: &str) -> String {
    let cleaned: String = message
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    let cleaned = cleaned.trim().to_owned();
    if cleaned.is_empty() {
        "provider reported an error".to_owned()
    } else {
        cleaned
    }
}
