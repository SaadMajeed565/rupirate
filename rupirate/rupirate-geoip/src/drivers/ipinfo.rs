//! The IPinfo driver (ipinfo.io).

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;

use crate::drivers::{parse_json, text_field, ApiCore, GeoIpDriver};
use crate::error::GeoIpError;
use crate::location::{clean_message, Location, LocationSource};
use crate::secret::ApiKey;
use crate::transport::GeoIpTransport;

/// IPinfo lookups over HTTPS. The token travels in an
/// `Authorization` header, never in the URL, so it cannot land in
/// a log line. Without a token the free unauthenticated tier
/// answers with strict rate limits.
pub struct Ipinfo {
    token: Option<ApiKey>,
    core: ApiCore,
}

impl Ipinfo {
    #[must_use]
    pub fn new(token: Option<ApiKey>) -> Self {
        Self {
            token,
            core: ApiCore::new(),
        }
    }

    /// Use a transport of your own, such as [`GeoIpFake`](crate::GeoIpFake) in tests.
    #[must_use]
    pub fn with_transport(mut self, transport: Arc<dyn GeoIpTransport>) -> Self {
        self.core.transport = transport;
        self
    }

    /// Override the provider timeout.
    #[must_use]
    pub fn with_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.core.timeout = timeout;
        self
    }
}

impl GeoIpDriver for Ipinfo {
    fn name(&self) -> &'static str {
        "ipinfo"
    }

    fn lookup(
        &self,
        ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = Result<Location, GeoIpError>> + Send + '_>> {
        Box::pin(async move {
            let headers = match &self.token {
                Some(token) => vec![(
                    "Authorization".to_owned(),
                    format!("Bearer {}", token.expose()),
                )],
                None => Vec::new(),
            };
            let answer = self
                .core
                .get(format!("https://ipinfo.io/{ip}/json"), headers)
                .await?;
            let value = parse_json(&answer)?;
            if value.get("bogon").and_then(serde_json::Value::as_bool) == Some(true) {
                return Err(GeoIpError::NotFound { ip });
            }
            if let Some(error) = value.get("error") {
                let message = error
                    .get("message")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("provider reported an error");
                return Err(if answer.status == 404 {
                    GeoIpError::NotFound { ip }
                } else {
                    GeoIpError::Provider {
                        message: clean_message(message),
                    }
                });
            }
            if answer.status == 404 {
                return Err(GeoIpError::NotFound { ip });
            }
            let mut location = Location::empty(ip, self.name(), LocationSource::Driver);
            location.country_code = text_field(&value, "country");
            location.region = text_field(&value, "region");
            location.city = text_field(&value, "city");
            location.postal_code = text_field(&value, "postal");
            location.timezone = text_field(&value, "timezone");
            if let Some(loc) = text_field(&value, "loc") {
                if let Some((lat, lon)) = loc.split_once(',') {
                    location.latitude = lat.trim().parse().ok();
                    location.longitude = lon.trim().parse().ok();
                }
            }
            if let Some(org) = text_field(&value, "org") {
                // "AS13335 Cloudflare, Inc."
                let mut parts = org.splitn(2, ' ');
                if let Some(first) = parts.next() {
                    if let Some(number) = first.strip_prefix("AS") {
                        location.asn = number.parse().ok();
                        location.organization = parts.next().map(str::trim).map(str::to_owned);
                    }
                }
                if location.organization.is_none() {
                    location.organization = Some(org);
                }
            }
            Ok(location.sanitized())
        })
    }
}
