//! Configuration: which driver answers, and the cache and fallback
//! policy around it.

use std::sync::Arc;
use std::time::Duration;

use laravel::config::Section;

use crate::drivers::GeoIpDriver;
use crate::error::GeoIpError;
#[cfg(any(feature = "ip-api", feature = "ipinfo", feature = "ipapi"))]
use crate::secret::ApiKey;

/// Configuration for the geoip package, read from the environment.
///
/// Set `GEOIP_DRIVER` to `maxmind`, `ip-api`, `ipinfo`, or `ipapi`.
/// With no driver set the application boots and lookups fail closed
/// (the fail-open `locate` still answers the fallback). A named
/// driver with a missing database path, an unreadable database, or
/// a malformed key fails the boot, because that is a mistake, not a
/// mode.
///
/// There is deliberately no endpoint setting. Provider URLs are
/// fixed in the drivers, so configuration cannot point lookups, or
/// the API key, at an internal address.
#[derive(Clone, Section)]
pub struct GeoIpConfig {
    /// The provider driver: `maxmind`, `ip-api`, `ipinfo`, or
    /// `ipapi`. Empty disables lookups.
    #[env("GEOIP_DRIVER", default = "")]
    pub driver: String,

    /// The provider API key. Required for the IP-API pro endpoint,
    /// optional for IPinfo and ipapi.co (keyless tiers are rate
    /// limited). Never logged.
    #[env("GEOIP_API_KEY", default = "")]
    pub api_key: String,

    /// Path to the MaxMind `.mmdb` database file, for the
    /// `maxmind` driver and the updater command.
    #[env("GEOIP_MAXMIND_PATH", default = "")]
    pub maxmind_path: String,

    /// MaxMind license key for the `geoip:update` command. Never
    /// logged.
    #[env("GEOIP_MAXMIND_LICENSE_KEY", default = "")]
    pub maxmind_license_key: String,

    /// MaxMind edition the updater downloads: `GeoLite2-City`,
    /// `GeoLite2-Country`, `GeoIP2-City`, or `GeoIP2-Country`.
    #[env("GEOIP_MAXMIND_EDITION", default = "GeoLite2-City")]
    pub maxmind_edition: String,

    /// How long a found location stays cached, in seconds.
    #[env("GEOIP_CACHE_TTL_SECONDS", default = 86400)]
    pub cache_ttl_seconds: u64,

    /// How long a not-found answer stays cached, in seconds.
    #[env("GEOIP_NEGATIVE_CACHE_TTL_SECONDS", default = 300)]
    pub negative_cache_ttl_seconds: u64,

    /// Most entries the in-memory cache holds. Zero disables it.
    #[env("GEOIP_CACHE_CAPACITY", default = 10000)]
    pub cache_capacity: usize,

    /// Seconds to wait for an API provider before giving up.
    #[env("GEOIP_TIMEOUT_SECONDS", default = 5)]
    pub timeout_seconds: u64,

    /// Ask the driver about private and reserved addresses too.
    /// Off by default: they have no geography, and sending them to
    /// an API provider only leaks internal addressing. Turn it on
    /// only for a local database that covers internal ranges.
    #[env("GEOIP_LOOKUP_NON_PUBLIC", default = false)]
    pub lookup_non_public: bool,

    /// Fallback country code for the fail-open `locate` API, such
    /// as `PK`. Empty means no fallback country.
    #[env("GEOIP_FALLBACK_COUNTRY_CODE", default = "")]
    pub fallback_country_code: String,

    /// Fallback country name for `locate`.
    #[env("GEOIP_FALLBACK_COUNTRY", default = "")]
    pub fallback_country: String,

    /// Fallback city for `locate`.
    #[env("GEOIP_FALLBACK_CITY", default = "")]
    pub fallback_city: String,

    /// Fallback IANA time zone for `locate`, such as `Asia/Karachi`.
    #[env("GEOIP_FALLBACK_TIMEZONE", default = "")]
    pub fallback_timezone: String,
}

impl GeoIpConfig {
    /// Check the numeric and fallback settings.
    ///
    /// # Errors
    ///
    /// Returns [`GeoIpError::InvalidConfiguration`] naming the
    /// first unsafe setting.
    pub fn validate(&self) -> Result<(), GeoIpError> {
        let bad = |message: &str| Err(GeoIpError::InvalidConfiguration(message.to_owned()));
        if self.cache_ttl_seconds > 30 * 86_400 {
            return bad("GEOIP_CACHE_TTL_SECONDS must be at most 2592000");
        }
        if self.negative_cache_ttl_seconds > 86_400 {
            return bad("GEOIP_NEGATIVE_CACHE_TTL_SECONDS must be at most 86400");
        }
        if self.cache_capacity > 1_000_000 {
            return bad("GEOIP_CACHE_CAPACITY must be at most 1000000");
        }
        if !(1..=60).contains(&self.timeout_seconds) {
            return bad("GEOIP_TIMEOUT_SECONDS must be between 1 and 60");
        }
        let code = self.fallback_country_code.trim();
        if !code.is_empty() && !(code.len() == 2 && code.bytes().all(|b| b.is_ascii_alphabetic())) {
            return bad("GEOIP_FALLBACK_COUNTRY_CODE must be a two-letter country code");
        }
        let zone = self.fallback_timezone.trim();
        if !zone.is_empty()
            && !zone
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'+' | b'-'))
        {
            return bad("GEOIP_FALLBACK_TIMEZONE must be an IANA time zone name");
        }
        for (name, value) in [
            ("GEOIP_FALLBACK_COUNTRY", &self.fallback_country),
            ("GEOIP_FALLBACK_CITY", &self.fallback_city),
            ("GEOIP_FALLBACK_TIMEZONE", &self.fallback_timezone),
        ] {
            if value.len() > 128 || value.chars().any(char::is_control) {
                return Err(GeoIpError::InvalidConfiguration(format!(
                    "{name} must be at most 128 bytes with no control characters"
                )));
            }
        }
        Ok(())
    }

    #[cfg(any(feature = "ip-api", feature = "ipinfo", feature = "ipapi"))]
    fn api_key(&self) -> Result<Option<ApiKey>, GeoIpError> {
        if self.api_key.trim().is_empty() {
            Ok(None)
        } else {
            ApiKey::new(&self.api_key).map(Some)
        }
    }

    /// Build the configured driver, or `None` when no driver is set.
    ///
    /// # Errors
    ///
    /// [`GeoIpError::InvalidConfiguration`] for an unknown driver, a
    /// driver whose feature is not enabled, a missing database
    /// path, or a malformed key; [`GeoIpError::Database`] when the
    /// MaxMind file cannot be opened.
    // With no driver features enabled every arm is compiled out
    // and only the error arms remain, which rustc flags.
    #[allow(unreachable_code)]
    pub fn build_driver(&self) -> Result<Option<Arc<dyn GeoIpDriver>>, GeoIpError> {
        self.validate()?;
        let name = self.driver.trim().to_ascii_lowercase();
        if name.is_empty() {
            return Ok(None);
        }
        let timeout = Duration::from_secs(self.timeout_seconds);
        let _ = timeout; // Used by the API drivers when enabled.
        let driver: Arc<dyn GeoIpDriver> = match name.as_str() {
            #[cfg(feature = "maxmind")]
            "maxmind" => {
                if self.maxmind_path.trim().is_empty() {
                    return Err(GeoIpError::InvalidConfiguration(
                        "GEOIP_MAXMIND_PATH is required when GEOIP_DRIVER is maxmind".to_owned(),
                    ));
                }
                Arc::new(crate::drivers::MaxMind::open(self.maxmind_path.trim())?)
            }
            #[cfg(feature = "ip-api")]
            "ip-api" => {
                let driver = match self.api_key()? {
                    Some(key) => crate::drivers::IpApi::pro(key),
                    None => crate::drivers::IpApi::free(),
                };
                Arc::new(driver.with_timeout(timeout))
            }
            #[cfg(feature = "ipinfo")]
            "ipinfo" => {
                Arc::new(crate::drivers::Ipinfo::new(self.api_key()?).with_timeout(timeout))
            }
            #[cfg(feature = "ipapi")]
            "ipapi" => {
                Arc::new(crate::drivers::IpapiCo::new(self.api_key()?).with_timeout(timeout))
            }
            #[allow(unreachable_patterns, unreachable_code)]
            "maxmind" | "ip-api" | "ipinfo" | "ipapi" => {
                return Err(GeoIpError::InvalidConfiguration(format!(
                    "geoip driver {name} is not enabled; enable its Cargo feature"
                )));
            }
            _ => {
                return Err(GeoIpError::InvalidConfiguration(format!(
                    "unknown GEOIP_DRIVER {name:?}; use maxmind, ip-api, ipinfo, or ipapi"
                )));
            }
        };
        Ok(Some(driver))
    }
}
