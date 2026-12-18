# rupirate-geoip

IP geolocation for Laravel Rust: one lookup API over feature-gated MaxMind database, IP-API, IPinfo, and ipapi.co drivers, with a bounded cache and honest private-range handling.

This package is a native Rust port of the idea behind `torann/laravel-geoip`. It is not affiliated with Torann or MaxMind. The framework resolves the client address behind trusted proxies but has no geography for it; this package adds the geography. Same concept, different provider, so it is one package with drivers, not four packages.

## Features

- One `Location` answer shape above every driver, with honest empty fields where providers differ.
- Drivers: local MaxMind `.mmdb` database, IP-API, IPinfo, and ipapi.co, each behind its own Cargo feature.
- Fail-closed `lookup` for code that must know, fail-open `locate` with a configured fallback for display code.
- Private, loopback, shared, and reserved addresses answered locally with their class, never leaked to a provider.
- Bounded in-memory cache with positive and negative TTLs, plus cache statistics.
- Fixed provider endpoints (no SSRF through configuration), wrapped and redacted API keys, size-capped responses, no redirect following, sanitized provider fields.
- `geoip:lookup` and `geoip:update` commands; the updater verifies the downloaded database before atomically replacing the old file.
- Test doubles: a recording transport fake and a table-driven fake driver.

## Installation

```toml
[dependencies]
rupirate-geoip = "0.1"
```

Or through the facade:

```toml
[dependencies]
rupirate = { version = "0.4", features = ["geoip"] }
```

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::geoip::GeoIpServiceProvider);
})
```

Then set `GEOIP_DRIVER` and the driver's key or database path. No migrations ship with the package.

## Quick Start

```rust
// Fail open for display: always a location, fallback included.
let location = geoip.locate_request(&request).await;
let country = location.country_code.as_deref().unwrap_or("US");

// Fail closed where the answer matters.
let location = geoip.lookup_request(&request).await?;
if location.country_code.as_deref() == Some("PK") {
    // Local pricing, language, or compliance rules.
}
```

The full guide is in [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-geoip/DOCUMENTATION.md).

## Configuration

| Variable | Default | Meaning |
| --- | --- | --- |
| `GEOIP_DRIVER` | empty | `maxmind`, `ip-api`, `ipinfo`, or `ipapi`. |
| `GEOIP_API_KEY` | empty | Provider API key, where the driver uses one. |
| `GEOIP_MAXMIND_PATH` | empty | Path to the `.mmdb` database file. |
| `GEOIP_MAXMIND_LICENSE_KEY` | empty | License key for `geoip:update`. |
| `GEOIP_MAXMIND_EDITION` | `GeoLite2-City` | Edition the updater downloads. |
| `GEOIP_CACHE_TTL_SECONDS` | `86400` | How long a found location stays cached. |
| `GEOIP_NEGATIVE_CACHE_TTL_SECONDS` | `300` | How long a not-found answer stays cached. |
| `GEOIP_CACHE_CAPACITY` | `10000` | Most cache entries held; zero disables. |
| `GEOIP_TIMEOUT_SECONDS` | `5` | Provider timeout for API drivers. |
| `GEOIP_LOOKUP_NON_PUBLIC` | `false` | Ask the driver about private addresses too. |
| `GEOIP_FALLBACK_COUNTRY_CODE` | empty | Fallback country code for `locate`. |
| `GEOIP_FALLBACK_COUNTRY` | empty | Fallback country name for `locate`. |
| `GEOIP_FALLBACK_CITY` | empty | Fallback city for `locate`. |
| `GEOIP_FALLBACK_TIMEZONE` | empty | Fallback time zone for `locate`. |

**Note:** the free IP-API endpoint is plain HTTP, all that tier offers. Set `GEOIP_API_KEY` for its HTTPS pro endpoint in production, or use the MaxMind, IPinfo, or ipapi.co driver.

## Limitations

- Geolocation is approximate. City and coordinates are the provider's best guess, not the user's position; never use them for access decisions without a second factor.
- The cache is per-process. Several servers each keep their own, which is fine for geography.
- IPinfo and ipapi.co do not provide every field; missing fields stay empty rather than invented.
- The MaxMind database is read into memory. A city database is tens of megabytes.

## License

MIT
