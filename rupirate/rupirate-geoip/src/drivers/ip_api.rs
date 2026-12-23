//! The IP-API driver (ip-api.com).

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;

use crate::drivers::{f64_field, parse_json, text_field, ApiCore, GeoIpDriver};
use crate::error::GeoIpError;
use crate::location::{clean_message, Location, LocationSource};
use crate::secret::ApiKey;
use crate::transport::GeoIpTransport;

/// IP-API lookups.
///
/// Without a key this uses the free endpoint over plain HTTP, which
/// is all the free tier offers: the looked-up address crosses the
/// network unencrypted. With a key it uses the pro endpoint over
/// HTTPS. Set `GEOIP_API_KEY` in production, or use a driver that
/// is HTTPS-only.
pub struct IpApi {
    key: Option<ApiKey>,
    core: ApiCore,
}

impl IpApi {
    /// The free, keyless, HTTP endpoint.
    #[must_use]
    pub fn free() -> Self {
        Self {
            key: None,
            core: ApiCore::new(),
        }
    }

    /// The pro HTTPS endpoint with an API key.
    #[must_use]
    pub fn pro(key: ApiKey) -> Self {
        Self {
            key: Some(key),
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

impl GeoIpDriver for IpApi {
    fn name(&self) -> &'static str {
        "ip-api"
    }

    fn lookup(
        &self,
        ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = Result<Location, GeoIpError>> + Send + '_>> {
        Box::pin(async move {
            let fields = "status,message,country,countryCode,region,regionName,city,zip,lat,lon,timezone,isp,org,as";
            let url = match &self.key {
                Some(key) => format!(
                    "https://pro.ip-api.com/json/{ip}?fields={fields}&key={}",
                    key.expose_encoded()
                ),
                None => format!("http://ip-api.com/json/{ip}?fields={fields}"),
            };
            let answer = self.core.get(url, Vec::new()).await?;
            let value = parse_json(&answer)?;
            match text_field(&value, "status").as_deref() {
                Some("success") => {}
                Some("fail") => {
                    let message = text_field(&value, "message").unwrap_or_default();
                    return Err(match message.as_str() {
                        "private range" | "reserved range" | "invalid query" => {
                            GeoIpError::NotFound { ip }
                        }
                        _ => GeoIpError::Provider {
                            message: clean_message(&message),
                        },
                    });
                }
                _ => return Err(GeoIpError::MalformedResponse),
            }
            let mut location = Location::empty(ip, self.name(), LocationSource::Driver);
            location.country_code = text_field(&value, "countryCode");
            location.country = text_field(&value, "country");
            location.region = text_field(&value, "regionName");
            location.region_code = text_field(&value, "region");
            location.city = text_field(&value, "city");
            location.postal_code = text_field(&value, "zip");
            location.latitude = f64_field(&value, "lat");
            location.longitude = f64_field(&value, "lon");
            location.timezone = text_field(&value, "timezone");
            location.isp = text_field(&value, "isp");
            location.organization = text_field(&value, "org");
            location.asn = text_field(&value, "as").and_then(|text| {
                text.split_whitespace()
                    .next()
                    .and_then(|first| first.strip_prefix("AS"))
                    .and_then(|number| number.parse().ok())
            });
            Ok(location.sanitized())
        })
    }
}
