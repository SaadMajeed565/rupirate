//! Why a lookup did not produce a location.

use std::fmt;
use std::net::IpAddr;

/// Why a lookup did not produce a location.
///
/// Messages never carry the API key, the provider URL, or the raw
/// provider body. A provider message, when one is included, is
/// length-capped and stripped of control characters first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeoIpError {
    /// No driver is configured (`GEOIP_DRIVER` is unset), so
    /// lookups fail closed. `locate` still answers the fallback.
    NotConfigured,
    /// The configuration is unsafe or inconsistent. The message
    /// names the setting, never a secret.
    InvalidConfiguration(String),
    /// The text was not one IP address.
    InvalidIp(String),
    /// The provider has no location for this address.
    NotFound {
        /// The address that was looked up.
        ip: IpAddr,
    },
    /// The provider rejected the API key. Check `GEOIP_API_KEY`.
    InvalidApiKey,
    /// The provider rate-limited the lookup.
    RateLimited {
        /// Seconds to wait, when the provider said.
        retry_after_seconds: Option<u64>,
    },
    /// The provider could not be reached or answered with a server
    /// error. Retrying later may work.
    Unavailable,
    /// The provider answered with something this package cannot
    /// trust: oversized, non-JSON, or missing the fields a location
    /// needs.
    MalformedResponse,
    /// The provider reported an error of its own.
    Provider {
        /// The provider's message, sanitized and capped.
        message: String,
    },
    /// The local MaxMind database could not be opened, read, or
    /// updated. The message names the problem, not the file bytes.
    Database(String),
}

impl GeoIpError {
    /// Whether retrying later could succeed.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        matches!(self, Self::Unavailable | Self::RateLimited { .. })
    }
}

impl fmt::Display for GeoIpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConfigured => write!(f, "geoip is not configured (set GEOIP_DRIVER)"),
            Self::InvalidConfiguration(message) => {
                write!(f, "invalid geoip configuration: {message}")
            }
            Self::InvalidIp(text) => write!(f, "not an IP address: {text:?}"),
            Self::NotFound { ip } => write!(f, "no location found for {ip}"),
            Self::InvalidApiKey => write!(f, "the geoip provider rejected the API key"),
            Self::RateLimited {
                retry_after_seconds,
            } => match retry_after_seconds {
                Some(seconds) => write!(f, "geoip provider rate limit; retry after {seconds}s"),
                None => write!(f, "geoip provider rate limit"),
            },
            Self::Unavailable => write!(f, "the geoip provider is unavailable"),
            Self::MalformedResponse => write!(f, "the geoip provider sent a malformed response"),
            Self::Provider { message } => write!(f, "geoip provider error: {message}"),
            Self::Database(message) => write!(f, "geoip database error: {message}"),
        }
    }
}

impl std::error::Error for GeoIpError {}
