//! The ipapi.co driver.

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;

use crate::drivers::{f64_field, parse_json, text_field, ApiCore, GeoIpDriver};
use crate::error::GeoIpError;
use crate::location::{clean_message, Location, LocationSource};
use crate::secret::ApiKey;
use crate::transport::GeoIpTransport;

/// ipapi.co lookups over HTTPS. A key raises the rate limits; the
/// keyless tier answers a limited number of lookups per day.
pub struct IpapiCo {
    key: Option<ApiKey>,
    core: ApiCore,
}

impl IpapiCo {
    #[must_use]
    pub fn new(key: Option<ApiKey>) -> Self {
        Self {
            key,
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

impl GeoIpDriver for IpapiCo {
    fn name(&self) -> &'static str {
        "ipapi"
    }

    fn lookup(
        &self,
        ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = Result<Location, GeoIpError>> + Send + '_>> {
        Box::pin(async move {
            let url = match &self.key {
                Some(key) => format!("https://ipapi.co/{ip}/json/?key={}", key.expose_encoded()),
                None => format!("https://ipapi.co/{ip}/json/"),
            };
            let answer = self.core.get(url, Vec::new()).await?;
            let value = parse_json(&answer)?;
            if value.get("error").and_then(serde_json::Value::as_bool) == Some(true) {
                let reason = text_field(&value, "reason").unwrap_or_default();
                return Err(match reason.as_str() {
                    "Invalid IP Address" | "Reserved IP Address" => GeoIpError::NotFound { ip },
                    "RateLimited" => GeoIpError::RateLimited {
                        retry_after_seconds: answer.retry_after_seconds,
                    },
                    _ => GeoIpError::Provider {
                        message: clean_message(&reason),
                    },
                });
            }
            if answer.status == 404 {
                return Err(GeoIpError::NotFound { ip });
            }
            let mut location = Location::empty(ip, self.name(), LocationSource::Driver);
            location.country_code = text_field(&value, "country_code");
            location.country = text_field(&value, "country_name");
            location.continent_code = text_field(&value, "continent_code");
            location.is_eu = value.get("in_eu").and_then(serde_json::Value::as_bool);
            location.region = text_field(&value, "region");
            location.region_code = text_field(&value, "region_code");
            location.city = text_field(&value, "city");
            location.postal_code = text_field(&value, "postal");
            location.latitude = f64_field(&value, "latitude");
            location.longitude = f64_field(&value, "longitude");
            location.timezone = text_field(&value, "timezone");
            location.organization = text_field(&value, "org");
            location.asn = text_field(&value, "asn")
                .and_then(|text| text.strip_prefix("AS").unwrap_or(&text).parse().ok());
            Ok(location.sanitized())
        })
    }
}
