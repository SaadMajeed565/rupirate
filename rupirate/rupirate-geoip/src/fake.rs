//! A fake driver for application tests.

use std::collections::HashMap;
use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Mutex;

use crate::drivers::GeoIpDriver;
use crate::error::GeoIpError;
use crate::ip::normalize;
use crate::location::{Location, LocationSource};

/// A driver that answers from a table you fill, for tests. An
/// address with no entry answers not-found. Pair it with
/// [`GeoIp::with_driver`](crate::GeoIp::with_driver) to test your
/// handlers, cache, and fallback without a provider.
#[derive(Default)]
pub struct FakeDriver {
    answers: Mutex<HashMap<IpAddr, Result<Location, GeoIpError>>>,
    asked: Mutex<Vec<IpAddr>>,
}

impl FakeDriver {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Answer `location` for its address.
    pub fn insert(&self, location: Location) -> &Self {
        if let Ok(mut answers) = self.answers.lock() {
            answers.insert(normalize(location.ip), Ok(location));
        }
        self
    }

    /// Answer a country for one address, the common test case.
    pub fn insert_country(&self, ip: IpAddr, country_code: &str, country: &str) -> &Self {
        let mut location = Location::empty(normalize(ip), "fake", LocationSource::Driver);
        location.country_code = Some(country_code.to_owned());
        location.country = Some(country.to_owned());
        self.insert(location)
    }

    /// Make one address fail with `error`, to test fallback paths.
    pub fn insert_error(&self, ip: IpAddr, error: GeoIpError) -> &Self {
        if let Ok(mut answers) = self.answers.lock() {
            answers.insert(normalize(ip), Err(error));
        }
        self
    }

    /// Every address the driver was asked about, in order. Assert
    /// on this to prove private addresses never reach a provider.
    #[must_use]
    pub fn asked(&self) -> Vec<IpAddr> {
        self.asked
            .lock()
            .map(|asked| asked.clone())
            .unwrap_or_default()
    }
}

impl GeoIpDriver for FakeDriver {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn lookup(
        &self,
        ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = Result<Location, GeoIpError>> + Send + '_>> {
        if let Ok(mut asked) = self.asked.lock() {
            asked.push(ip);
        }
        let answer = self
            .answers
            .lock()
            .ok()
            .and_then(|answers| answers.get(&ip).cloned())
            .unwrap_or(Err(GeoIpError::NotFound { ip }));
        Box::pin(std::future::ready(answer))
    }
}
