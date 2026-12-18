//! GeoIP: IP geolocation for Laravel Rust, one lookup API over
//! provider drivers.
//!
//! The framework resolves the client address behind trusted
//! proxies; it has no idea where that address is. This package is
//! the missing geography, in the shape of `torann/laravel-geoip`
//! rebuilt natively. Same concept, different provider, so it is
//! one package with feature-gated drivers:
//!
//! - [`GeoIp`] is the entry point: classification, cache, driver,
//!   and fallback behind `lookup` (fail closed) and `locate`
//!   (fail open).
//! - [`Location`] is the one answer shape, with honest `None`s
//!   where providers differ.
//! - The drivers in [`drivers`]: [`MaxMind`](drivers::MaxMind) for
//!   a local database file, and the IP-API, IPinfo, and ipapi.co
//!   API drivers. Each owns its fixed endpoint, key handling, and
//!   response shape; nothing else.
//! - [`IpClass`], [`classify`], and [`parse_ip`] handle the address
//!   itself: IPv4-mapped IPv6 normalization, and private, loopback,
//!   and reserved ranges answered locally instead of leaked to a
//!   provider.
//! - [`LocationCache`] is the bounded cache, [`GeoIpFake`] and
//!   [`FakeDriver`] are the test doubles, and the `geoip:update`
//!   command keeps a MaxMind database current.
//!
//! Provider endpoints are fixed constants, never configuration, so
//! no setting can point lookups or the API key at an internal
//! address. Keys are wrapped, redacted in `Debug` and URLs, and
//! absent from errors. Responses are size-capped, redirects are
//! never followed, and provider fields are sanitized before they
//! reach a `Location`.

pub mod cache;
pub mod commands;
pub mod config;
pub mod drivers;
pub mod error;
pub mod fake;
pub mod geoip;
pub mod ip;
pub mod location;
pub mod provider;
pub mod secret;
pub mod transport;
#[cfg(feature = "maxmind")]
pub mod updater;

pub use cache::{CacheStats, LocationCache};
pub use config::GeoIpConfig;
pub use drivers::{GeoIpDriver, DEFAULT_TIMEOUT};
pub use error::GeoIpError;
pub use fake::FakeDriver;
pub use geoip::GeoIp;
pub use ip::{classify, normalize, parse_ip, IpClass};
pub use location::{Location, LocationSource};
pub use provider::GeoIpServiceProvider;
pub use secret::ApiKey;
pub use transport::{
    FrameworkTransport, GeoIpFake, GeoIpTransport, ProviderAnswer, ProviderCall, MAX_RESPONSE_BYTES,
};
#[cfg(feature = "maxmind")]
pub use updater::MaxMindUpdater;
