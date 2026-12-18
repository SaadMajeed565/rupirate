//! The provider drivers: one class per provider, one lookup API
//! above them.
//!
//! Each driver owns exactly what differs between providers: the
//! fixed endpoint or database file, how the key is presented, and
//! the response shape. Everything else (classification, caching,
//! fallback, field sanitization) is shared above the trait, so a
//! driver cannot accidentally be the lenient one.

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
#[cfg(any(feature = "ip-api", feature = "ipinfo", feature = "ipapi"))]
use std::sync::Arc;
use std::time::Duration;

use crate::error::GeoIpError;
use crate::location::Location;
#[cfg(any(feature = "ip-api", feature = "ipinfo", feature = "ipapi"))]
use crate::transport::{
    FrameworkTransport, GeoIpTransport, ProviderAnswer, ProviderCall, MAX_RESPONSE_BYTES,
};

#[cfg(feature = "ip-api")]
pub mod ip_api;
#[cfg(feature = "ipapi")]
pub mod ipapi;
#[cfg(feature = "ipinfo")]
pub mod ipinfo;
#[cfg(feature = "maxmind")]
pub mod maxmind;

#[cfg(feature = "ip-api")]
pub use ip_api::IpApi;
#[cfg(feature = "ipapi")]
pub use ipapi::IpapiCo;
#[cfg(feature = "ipinfo")]
pub use ipinfo::Ipinfo;
#[cfg(feature = "maxmind")]
pub use maxmind::{DatabaseInfo, MaxMind};

/// The default provider timeout. A provider that has not answered
/// in five seconds is unavailable, and the caller gets the fallback
/// or an error instead of a held-open request.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);

/// What every provider driver provides. Application code usually
/// holds the configured [`GeoIp`](crate::GeoIp) instead of a driver
/// directly; the trait is public so a custom provider can join the
/// same API, cache, and fallback.
pub trait GeoIpDriver: Send + Sync {
    /// The driver name: `maxmind`, `ip-api`, `ipinfo`, or `ipapi`.
    fn name(&self) -> &'static str;

    /// Look up one public address. Classification and caching
    /// happen above this trait; a driver may assume the address is
    /// public and normalized. Fail closed on every error path.
    fn lookup(
        &self,
        ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = Result<Location, GeoIpError>> + Send + '_>>;
}

/// The shared API-driver state: transport and timeout.
#[cfg(any(feature = "ip-api", feature = "ipinfo", feature = "ipapi"))]
pub(crate) struct ApiCore {
    pub transport: Arc<dyn GeoIpTransport>,
    pub timeout: Duration,
}

#[cfg(any(feature = "ip-api", feature = "ipinfo", feature = "ipapi"))]
impl ApiCore {
    pub fn new() -> Self {
        Self {
            transport: Arc::new(FrameworkTransport::new()),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Run one provider call and map the HTTP status before the
    /// driver parses the body: authentication, rate limit, and
    /// server errors mean the same thing for every provider.
    pub async fn get(
        &self,
        url: String,
        headers: Vec<(String, String)>,
    ) -> Result<ProviderAnswer, GeoIpError> {
        let answer = self
            .transport
            .send(ProviderCall {
                url,
                headers,
                timeout: self.timeout,
                max_response_bytes: MAX_RESPONSE_BYTES,
            })
            .await?;
        if answer.body.len() > MAX_RESPONSE_BYTES {
            return Err(GeoIpError::MalformedResponse);
        }
        match answer.status {
            200..=299 => Ok(answer),
            401 | 403 => Err(GeoIpError::InvalidApiKey),
            429 => Err(GeoIpError::RateLimited {
                retry_after_seconds: answer.retry_after_seconds,
            }),
            404 => Ok(answer), // Drivers map their own not-found shape.
            500..=599 => Err(GeoIpError::Unavailable),
            _ => Err(GeoIpError::Unavailable),
        }
    }
}

/// Parse a provider JSON body strictly: an object, or malformed.
#[cfg(any(feature = "ip-api", feature = "ipinfo", feature = "ipapi"))]
pub(crate) fn parse_json(answer: &ProviderAnswer) -> Result<serde_json::Value, GeoIpError> {
    let value: serde_json::Value =
        serde_json::from_slice(&answer.body).map_err(|_| GeoIpError::MalformedResponse)?;
    if value.is_object() {
        Ok(value)
    } else {
        Err(GeoIpError::MalformedResponse)
    }
}

#[cfg(any(feature = "ip-api", feature = "ipinfo", feature = "ipapi"))]
pub(crate) fn text_field(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

#[cfg(any(feature = "ip-api", feature = "ipinfo", feature = "ipapi"))]
pub(crate) fn f64_field(value: &serde_json::Value, key: &str) -> Option<f64> {
    value.get(key).and_then(serde_json::Value::as_f64)
}
