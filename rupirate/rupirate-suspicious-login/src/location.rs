//! Where a login came from: a `Locator` turns an IP into a place.
//!
//! The default locator is `NullLocator`: no lookups, no network calls,
//! and country checks simply do not run. Apps that want real
//! geolocation implement `Locator` (for example against ipinfo or a
//! local MaxMind database) and hand it to the monitor. Logins from
//! behind Cloudflare get their location from the headers the proxy
//! already sets; see `Location::from_cloudflare_headers`.

use std::net::IpAddr;
use std::pin::Pin;

use laravel::http::Request;
use std::future::Future;

/// A place, as far as a locator could pin it down. Every field is
/// optional: a locator that only knows the country leaves the rest
/// empty, and unknown stays unknown instead of guessing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Location {
    /// ISO 3166-1 alpha-2 country code, uppercased, e.g. `BE`.
    pub country_code: Option<String>,
    /// City name, when the locator knows it.
    pub city: Option<String>,
    /// Latitude in degrees, when the locator knows it.
    pub latitude: Option<f64>,
    /// Longitude in degrees, when the locator knows it.
    pub longitude: Option<f64>,
}

impl Location {
    /// Build from the Cloudflare headers (`CF-IPCountry`,
    /// `CF-IPCity`, `CF-IPLatitude`, `CF-IPLongitude`). Returns `None`
    /// when the request carries no usable Cloudflare location: `XX`
    /// means unknown, and a missing country with no city and no
    /// coordinates is not a location.
    ///
    /// Only call this when the request really came through Cloudflare:
    /// anyone can send these headers directly, so behind any other
    /// proxy they are untrusted input.
    pub fn from_cloudflare_headers(request: &Request) -> Option<Self> {
        let country = request
            .header("cf-ipcountry")
            .map(str::trim)
            .filter(|code| {
                code.len() == 2
                    && code.chars().all(|c| c.is_ascii_alphanumeric())
                    && !code.eq_ignore_ascii_case("XX")
            })
            .map(|code| code.to_ascii_uppercase());
        let city = request
            .header("cf-ipcity")
            .map(|city| crate::attempt::sanitize_text(city, 120))
            .filter(|city| !city.is_empty());
        let latitude = request
            .header("cf-iplatitude")
            .and_then(|value| value.trim().parse::<f64>().ok())
            .filter(|lat| (-90.0..=90.0).contains(lat));
        let longitude = request
            .header("cf-iplongitude")
            .and_then(|value| value.trim().parse::<f64>().ok())
            .filter(|lon| (-180.0..=180.0).contains(lon));
        let location = Location {
            country_code: country,
            city,
            latitude,
            longitude,
        };
        if location.country_code.is_none()
            && location.city.is_none()
            && location.latitude.is_none()
            && location.longitude.is_none()
        {
            return None;
        }
        Some(location)
    }

    /// Whether this location has coordinates to measure travel with.
    pub fn has_coordinates(&self) -> bool {
        self.latitude.is_some() && self.longitude.is_some()
    }
}

/// Turns an IP address into a `Location`.
///
/// Private and reserved addresses never reach a backend: the monitor
/// only calls a locator for public IPs, and a locator that receives
/// one anyway should return `Ok(None)`.
pub trait Locator: Send + Sync {
    /// Look the IP up. `Ok(None)` means unknown, which is not a
    /// signal: checks treat it as "no information", never as a flag.
    /// A lookup failure is an error, so a broken backend fails loudly
    /// instead of silently scoring every login as safe.
    fn locate<'a>(
        &'a self,
        ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Option<Location>>> + Send + 'a>>;
}

/// No geolocation. Every lookup returns unknown, so country and
/// impossible-travel checks never fire.
#[derive(Clone, Debug, Default)]
pub struct NullLocator;

impl Locator for NullLocator {
    fn locate<'a>(
        &'a self,
        _ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Option<Location>>> + Send + 'a>> {
        Box::pin(async move { Ok(None) })
    }
}

/// A locator that answers from a fixed table: exact IP matches first,
/// then /24 (IPv4) / /64 (IPv6) network matches. For tests, and for
/// applications with a small static mapping of their own networks.
#[derive(Clone, Debug, Default)]
pub struct StaticLocator {
    by_ip: Vec<(IpAddr, Location)>,
    by_network: Vec<(String, Location)>,
}

impl StaticLocator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Answer this exact IP with this location.
    pub fn with_ip(mut self, ip: IpAddr, location: Location) -> Self {
        self.by_ip.push((ip, location));
        self
    }

    /// Answer this network (as `network_of` formats it) with this
    /// location.
    pub fn with_network(mut self, network: impl Into<String>, location: Location) -> Self {
        self.by_network.push((network.into(), location));
        self
    }
}

impl Locator for StaticLocator {
    fn locate<'a>(
        &'a self,
        ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Option<Location>>> + Send + 'a>> {
        let found = self
            .by_ip
            .iter()
            .find(|(addr, _)| *addr == ip)
            .map(|(_, location)| location.clone())
            .or_else(|| {
                let network = crate::suspicious_login::network_of(&ip);
                self.by_network
                    .iter()
                    .find(|(net, _)| *net == network)
                    .map(|(_, location)| location.clone())
            });
        Box::pin(async move { Ok(found) })
    }
}

/// Whether an address is public enough to send to a geolocation
/// backend. Private, loopback, link-local, unspecified, and reserved
/// addresses return false.
pub fn is_public_ip(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                // CGNAT 100.64.0.0/10.
                || (octets[0] == 100 && (64..=127).contains(&octets[1]))
                // Benchmarking 198.18.0.0/15.
                || (octets[0] == 198 && (18..=19).contains(&octets[1]))
                // 0.0.0.0/8 and 192.0.0.0/24 special registries.
                || octets[0] == 0
                || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
                || v4.is_multicast()
                // Reserved 240.0.0.0/4.
                || octets[0] >= 240)
        }
        IpAddr::V6(v6) => {
            let seg = v6.segments();
            // Transition forms embed an IPv4 address; judge that.
            let embedded = if seg[..6] == [0x0064, 0xff9b, 0, 0, 0, 0] || seg[..6] == [0; 6] {
                Some((seg[6], seg[7]))
            } else if seg[0] == 0x2002 {
                Some((seg[1], seg[2]))
            } else {
                None
            };
            let embedded_private = embedded.is_some_and(|(hi, lo)| {
                !is_public_ip(&IpAddr::V4(std::net::Ipv4Addr::new(
                    (hi >> 8) as u8,
                    hi as u8,
                    (lo >> 8) as u8,
                    lo as u8,
                )))
            });
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_multicast()
                || matches!(seg[0] & 0xffc0, 0xfe80)
                || (seg[0] == 0x2001 && seg[1] == 0x0db8)
                || embedded_private
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| !is_public_ip(&IpAddr::V4(v4))))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location() -> Location {
        Location {
            country_code: Some("BE".to_string()),
            city: Some("Antwerp".to_string()),
            latitude: Some(51.2194),
            longitude: Some(4.4025),
        }
    }

    #[test]
    fn public_ip_classification() {
        assert!(is_public_ip(&"8.8.8.8".parse().unwrap()));
        assert!(is_public_ip(&"1.1.1.1".parse().unwrap()));
        // Documentation ranges (TEST-NET) are not public: they never
        // reach a geolocation backend.
        assert!(!is_public_ip(&"203.0.113.10".parse().unwrap()));
        assert!(!is_public_ip(&"198.51.100.7".parse().unwrap()));
        assert!(!is_public_ip(&"192.0.2.1".parse().unwrap()));
        assert!(!is_public_ip(&"10.0.0.1".parse().unwrap()));
        assert!(!is_public_ip(&"192.168.1.1".parse().unwrap()));
        assert!(!is_public_ip(&"127.0.0.1".parse().unwrap()));
        assert!(!is_public_ip(&"0.0.0.0".parse().unwrap()));
        assert!(!is_public_ip(&"100.64.0.1".parse().unwrap()));
        assert!(!is_public_ip(&"::1".parse().unwrap()));
        assert!(!is_public_ip(&"fd00::1".parse().unwrap()));
        assert!(!is_public_ip(&"fe80::1".parse().unwrap()));
        assert!(!is_public_ip(&"::ffff:10.0.0.1".parse().unwrap()));
        assert!(!is_public_ip(&"::ffff:203.0.113.10".parse().unwrap()));
        assert!(is_public_ip(&"2001:4860:4860::8888".parse().unwrap()));
    }

    #[tokio::test]
    async fn static_locator_matches_ip_then_network() {
        let locator = StaticLocator::new()
            .with_ip("203.0.113.10".parse().unwrap(), location())
            .with_network(
                "198.51.100.0/24",
                Location {
                    country_code: Some("US".to_string()),
                    city: Some("New York".to_string()),
                    latitude: Some(40.7128),
                    longitude: Some(-74.0060),
                },
            );
        let found = locator
            .locate("203.0.113.10".parse().unwrap())
            .await
            .unwrap();
        assert_eq!(found, Some(location()));
        let found = locator
            .locate("198.51.100.55".parse().unwrap())
            .await
            .unwrap();
        assert_eq!(found.unwrap().country_code.as_deref(), Some("US"));
        let found = locator.locate("192.0.2.1".parse().unwrap()).await.unwrap();
        assert_eq!(found, None);
    }

    #[tokio::test]
    async fn null_locator_never_knows() {
        let found = NullLocator
            .locate("203.0.113.10".parse().unwrap())
            .await
            .unwrap();
        assert_eq!(found, None);
    }
}
