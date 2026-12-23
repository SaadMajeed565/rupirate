# rupirate-geoip

[![crates.io](https://img.shields.io/crates/v/rupirate-geoip.svg)](https://crates.io/crates/rupirate-geoip)
[![downloads](https://img.shields.io/crates/d/rupirate-geoip.svg)](https://crates.io/crates/rupirate-geoip)
[![license](https://img.shields.io/crates/l/rupirate-geoip.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-geoip/LICENSE)
[![docs.rs](https://docs.rs/rupirate-geoip/badge.svg)](https://docs.rs/rupirate-geoip)

IP geolocation for Laravel Rust: one lookup API over feature-gated MaxMind database, IP-API, IPinfo, and ipapi.co drivers, with a bounded cache and honest private-range handling. The framework resolves the client address behind trusted proxies but has no geography for it. This package adds the geography: country, region, city, time zone, and coordinates, for local pricing, language defaults, fraud signals, and analytics.

## Features

- One `Location` answer shape above every driver, with honest empty fields where providers differ.
- Drivers: local MaxMind `.mmdb` database, IP-API, IPinfo, and ipapi.co, each behind its own Cargo feature, all on by default.
- Fail-closed `lookup` for code that must know, fail-open `locate` with a configured fallback for display code.
- Private, loopback, shared, and reserved addresses answered locally with their class, never leaked to a provider.
- Bounded in-memory cache with positive and negative TTLs, plus cache statistics.
- Fixed provider endpoints, wrapped and redacted API keys, size-capped responses, no redirect following, sanitized provider fields.
- `geoip:lookup` and `geoip:update` commands. The updater verifies the downloaded database before atomically replacing the old file.
- Test doubles: a recording transport fake and a table-driven fake driver.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["geoip"] }
```

```bash
# Or with cargo:
cargo add rupirate --features geoip
```

Examples use the facade paths (`rupirate::geoip::`). If you installed the crate directly, use `rupirate_geoip::` instead.

Or install the crate directly. All four drivers are on by default:

```toml
[dependencies]
rupirate-geoip = "0.2.0"
# Local database only, no API driver code:
# rupirate-geoip = { version = "0.2.0", default-features = false, features = ["maxmind"] }
```

Register the provider:

```rust
use laravel::Application;
use rupirate::geoip::GeoIpServiceProvider;

fn register() {
    Application::configure().with_providers(|providers| {
        providers.add(GeoIpServiceProvider);
    });
}
```

The provider discovers the `GEOIP_*` configuration and registers one `GeoIp` service for handlers to inject. There are no migrations. Then set `GEOIP_DRIVER` and the driver's key or database path.

## Quick Start

Default the storefront from where the request comes from, and fail closed where the answer matters:

```rust
use laravel::container::Inject;
use laravel::http::Request;
use rupirate::geoip::{GeoIp, GeoIpError};

async fn storefront_country(geoip: Inject<GeoIp>, request: Request) -> String {
    // Fail open for display: always a location, fallback included.
    let location = geoip.locate_request(&request).await;
    location.country_code.unwrap_or_else(|| "US".to_string())
}

async fn is_local_visitor(
    geoip: Inject<GeoIp>,
    request: Request,
) -> Result<bool, GeoIpError> {
    // Fail closed where the answer matters.
    let location = geoip.lookup_request(&request).await?;
    Ok(location.country_code.as_deref() == Some("PK"))
}
```

`locate_request` and `lookup_request` use the framework's client address, which already accounts for your trusted proxy setup. Do not read `X-Forwarded-For` yourself.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `GEOIP_DRIVER` | _(empty)_ | `maxmind`, `ip-api`, `ipinfo`, or `ipapi`. Empty disables lookups |
| `GEOIP_API_KEY` | _(empty)_ | Provider API key, where the driver uses one |
| `GEOIP_MAXMIND_PATH` | _(empty)_ | Path to the `.mmdb` database file |
| `GEOIP_MAXMIND_LICENSE_KEY` | _(empty)_ | License key for `geoip:update` |
| `GEOIP_MAXMIND_EDITION` | `GeoLite2-City` | Edition the updater downloads |
| `GEOIP_CACHE_TTL_SECONDS` | `86400` | How long a found location stays cached |
| `GEOIP_NEGATIVE_CACHE_TTL_SECONDS` | `300` | How long a not-found answer stays cached |
| `GEOIP_CACHE_CAPACITY` | `10000` | Most cache entries held; zero disables |
| `GEOIP_TIMEOUT_SECONDS` | `5` | Provider timeout for API drivers |
| `GEOIP_LOOKUP_NON_PUBLIC` | `false` | Ask the driver about private addresses too |
| `GEOIP_FALLBACK_COUNTRY_CODE` | _(empty)_ | Fallback country code for `locate` |
| `GEOIP_FALLBACK_COUNTRY` | _(empty)_ | Fallback country name for `locate` |
| `GEOIP_FALLBACK_CITY` | _(empty)_ | Fallback city for `locate` |
| `GEOIP_FALLBACK_TIMEZONE` | _(empty)_ | Fallback time zone for `locate` |

**Note:** The free IP-API endpoint is plain HTTP, all that tier offers. Set `GEOIP_API_KEY` for its HTTPS pro endpoint in production, or use the MaxMind, IPinfo, or ipapi.co driver.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-geoip/DOCUMENTATION.md) for the full guide: choosing a driver, fail-closed and fail-open lookups, private addresses, caching, database updates, testing, and the configuration and API references.

## Limitations

- Geolocation is approximate. City and coordinates are the provider's best guess, not the user's position; never use them for access decisions without a second factor.
- The cache is per-process. Several servers each keep their own, which is fine for geography.
- IPinfo and ipapi.co do not provide every field; missing fields stay empty rather than invented.
- The MaxMind database is read into memory. A city database is tens of megabytes.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-geoip/LICENSE).
