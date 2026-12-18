//! The entry point: classification, cache, driver, and fallback,
//! in that order, behind one lookup API.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use laravel::http::Request;

use crate::cache::{CacheStats, LocationCache};
use crate::config::GeoIpConfig;
use crate::drivers::GeoIpDriver;
use crate::error::GeoIpError;
use crate::ip::{classify, normalize, parse_ip};
use crate::location::{Location, LocationSource};

/// IP geolocation for one application.
///
/// Resolve it from the container after registering
/// [`GeoIpServiceProvider`](crate::GeoIpServiceProvider). Two
/// lookup flavours, and the choice is the fail-open decision:
///
/// - [`lookup`](GeoIp::lookup) fails closed. It returns an error
///   when the provider cannot answer, for code that must know.
/// - [`locate`](GeoIp::locate) fails open. It always returns a
///   location, filling the configured fallback when the lookup
///   fails, for display code that must never break a page.
///
/// Private, loopback, and reserved addresses are answered locally
/// with an empty location and their class, never sent to a
/// provider, unless configuration says otherwise.
#[derive(Clone)]
pub struct GeoIp {
    driver: Option<Arc<dyn GeoIpDriver>>,
    cache: Arc<LocationCache>,
    config: GeoIpConfig,
}

impl GeoIp {
    /// Build from configuration. With no driver set, lookups fail
    /// closed and `locate` answers the fallback.
    ///
    /// # Errors
    ///
    /// See [`GeoIpConfig::build_driver`].
    pub fn from_config(config: &GeoIpConfig) -> Result<Self, GeoIpError> {
        let driver = config.build_driver()?;
        Ok(Self::with_driver(driver, config.clone()))
    }

    /// Build around a driver of your own, with the cache and
    /// fallback policy from `config`.
    #[must_use]
    pub fn with_driver(driver: Option<Arc<dyn GeoIpDriver>>, config: GeoIpConfig) -> Self {
        let cache = LocationCache::new(
            config.cache_capacity,
            Duration::from_secs(config.cache_ttl_seconds),
            Duration::from_secs(config.negative_cache_ttl_seconds),
        );
        Self {
            driver,
            cache: Arc::new(cache),
            config,
        }
    }

    /// The configured driver name, when one is set.
    #[must_use]
    pub fn driver_name(&self) -> Option<&'static str> {
        self.driver.as_ref().map(|driver| driver.name())
    }

    /// Look up one address, failing closed.
    ///
    /// A non-public address returns an empty location with its
    /// class and `LocationSource::NonPublic`, without asking the
    /// driver, unless `GEOIP_LOOKUP_NON_PUBLIC` is on.
    ///
    /// # Errors
    ///
    /// [`GeoIpError::NotConfigured`] with no driver,
    /// [`GeoIpError::NotFound`] when the provider has no location,
    /// and the provider errors for key, rate-limit, and outage
    /// failures.
    pub async fn lookup(&self, ip: IpAddr) -> Result<Location, GeoIpError> {
        let ip = normalize(ip);
        if !classify(ip).is_public() && !self.config.lookup_non_public {
            return Ok(self.non_public_location(ip));
        }
        let driver = self.driver.as_ref().ok_or(GeoIpError::NotConfigured)?;
        if let Some(cached) = self.cache.get(ip) {
            return match cached {
                Some(location) => Ok(location),
                None => Err(GeoIpError::NotFound { ip }),
            };
        }
        match driver.lookup(ip).await {
            Ok(location) => {
                let location = location.sanitized();
                self.cache.put(ip, location.clone());
                Ok(location)
            }
            Err(error @ GeoIpError::NotFound { .. }) => {
                self.cache.put_not_found(ip);
                Err(error)
            }
            Err(error) => Err(error),
        }
    }

    /// Look up an address written as text.
    ///
    /// # Errors
    ///
    /// [`GeoIpError::InvalidIp`] for text that is not one IP
    /// address, plus the [`lookup`](GeoIp::lookup) errors.
    pub async fn lookup_str(&self, text: &str) -> Result<Location, GeoIpError> {
        self.lookup(parse_ip(text)?).await
    }

    /// Look up the client address of a request. The framework
    /// resolves trusted proxies, so this is the real client behind
    /// your proxy setup, not a header anyone can spoof.
    ///
    /// # Errors
    ///
    /// The [`lookup`](GeoIp::lookup) errors.
    pub async fn lookup_request(&self, request: &Request) -> Result<Location, GeoIpError> {
        self.lookup(request.ip()).await
    }

    /// Locate one address, failing open: any lookup failure, and
    /// any non-public address, answers the configured fallback
    /// instead of an error. For display and defaults, never for
    /// access decisions.
    pub async fn locate(&self, ip: IpAddr) -> Location {
        let ip = normalize(ip);
        match self.lookup(ip).await {
            Ok(location) => location,
            Err(_) => self.fallback_location(ip),
        }
    }

    /// Locate the client address of a request, failing open.
    pub async fn locate_request(&self, request: &Request) -> Location {
        self.locate(request.ip()).await
    }

    /// Cache counters.
    #[must_use]
    pub fn cache_stats(&self) -> CacheStats {
        self.cache.stats()
    }

    /// Drop every cached answer, such as after a database update.
    pub fn clear_cache(&self) {
        self.cache.clear();
    }

    fn non_public_location(&self, ip: IpAddr) -> Location {
        let mut location = Location::empty(
            ip,
            self.driver_name().unwrap_or("none"),
            LocationSource::NonPublic,
        );
        self.fill_fallback(&mut location);
        location
    }

    fn fallback_location(&self, ip: IpAddr) -> Location {
        let mut location = Location::empty(
            ip,
            self.driver_name().unwrap_or("none"),
            LocationSource::Fallback,
        );
        self.fill_fallback(&mut location);
        location
    }

    fn fill_fallback(&self, location: &mut Location) {
        let code = self.config.fallback_country_code.trim();
        if !code.is_empty() {
            location.country_code = Some(code.to_ascii_uppercase());
        }
        for (field, value) in [
            (&mut location.country, &self.config.fallback_country),
            (&mut location.city, &self.config.fallback_city),
            (&mut location.timezone, &self.config.fallback_timezone),
        ] {
            let value = value.trim();
            if !value.is_empty() {
                *field = Some(value.to_owned());
            }
        }
    }
}
