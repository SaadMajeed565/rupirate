# rupirate-geoip

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Choosing a Driver](#choosing-a-driver)
  - [Custom Drivers](#custom-drivers)
- [Fail Closed or Fail Open](#fail-closed-or-fail-open)
- [Private and Reserved Addresses](#private-and-reserved-addresses)
- [Caching](#caching)
- [Updating the MaxMind Database](#updating-the-maxmind-database)
- [Commands](#commands)
- [Testing](#testing)
- [Errors](#errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [GeoIp](#geoip)
  - [Location](#location)
  - [Drivers and Test Doubles](#drivers-and-test-doubles)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-geoip` turns an IP address into a country, region, city, time zone, and coordinates for Laravel Rust. Use it for local pricing, language defaults, fraud signals, and analytics. The framework resolves the client address behind trusted proxies. This package adds the geography for that address.

The pieces are separate types, one per concept. `GeoIp` in `src/geoip.rs` is the entry point: classification, cache, driver, and fallback behind `lookup` (fail closed) and `locate` (fail open). `Location` in `src/location.rs` is the one answer shape above every driver. The drivers in `src/drivers/` each own their provider: its fixed endpoint or database file, how the key is presented, and its response shape. `IpClass`, `classify`, and `parse_ip` in `src/ip.rs` handle the address itself, and `LocationCache` in `src/cache.rs` is the bounded cache.

This guide uses one example throughout: a visitor from Karachi, Pakistan, arriving at your storefront. Your handler asks where the request comes from and defaults the storefront to Pakistani pricing, with Karachi as the configured fallback when a lookup cannot answer.

Examples use the facade paths (`rupirate::geoip::`). If you installed the crate directly, swap the prefix for `rupirate_geoip::` and every example works unchanged.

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

Or install the crate directly. Every driver is behind its own Cargo feature, and all four are on by default. An application that only uses the local database can turn the API drivers off and ship no HTTP lookup code:

```toml
[dependencies]
rupirate-geoip = "0.2.0"
# Local database only:
# rupirate-geoip = { version = "0.2.0", default-features = false, features = ["maxmind"] }
```

The driver features are `maxmind`, `ip-api`, `ipinfo`, and `ipapi`. Naming a driver in `GEOIP_DRIVER` whose feature is not compiled in fails the boot with a message saying so.

Register the provider. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::geoip::GeoIpServiceProvider;

fn register() {
    Application::configure().with_providers(|providers| {
        providers.add(GeoIpServiceProvider);
    });
}
```

The provider discovers the `GEOIP_*` configuration and registers one `GeoIp` plus the `GeoIpConfig` section. There are no migrations and no routes.

Choose a driver in your environment. For the local MaxMind database:

```bash
GEOIP_DRIVER=maxmind
GEOIP_MAXMIND_PATH=storage/geoip/GeoLite2-City.mmdb
GEOIP_MAXMIND_LICENSE_KEY=your-license-key
```

For an API driver:

```bash
GEOIP_DRIVER=ipinfo
GEOIP_API_KEY=your-api-token
```

With no driver set, the application boots and lookups fail closed, while the fail-open `locate` answers the configured fallback. A named driver with a missing database path, an unreadable database, or a malformed key fails the boot, because that is a mistake, not a mode.

## Getting Started

Inject `GeoIp` into the storefront handler and locate the request:

```rust
use laravel::container::Inject;
use laravel::http::Request;
use rupirate::geoip::GeoIp;

async fn home(geoip: Inject<GeoIp>, request: Request) -> String {
    let location = geoip.locate_request(&request).await;
    // Default the storefront for this country. For the Karachi
    // visitor this is "PK", from the driver or the fallback.
    location.country_code.unwrap_or_else(|| "US".to_string())
}
```

`locate_request` uses the framework's client address, which already accounts for your trusted proxy setup. Do not read `X-Forwarded-For` yourself; a header anyone can spoof would let visitors choose their own country.

Look up an address you already hold with `lookup`, or text with `lookup_str`:

```rust
use laravel::container::Inject;
use rupirate::geoip::{GeoIp, GeoIpError};

async fn city_of(geoip: Inject<GeoIp>) -> Result<Option<String>, GeoIpError> {
    let location = geoip.lookup_str("1.2.3.4").await?;
    Ok(location.city)
}
```

Parsing is strict. Hostnames, zone IDs, CIDR ranges, and leading-zero IPv4 forms are errors, never guesses. Surrounding whitespace and one pair of IPv6 brackets are tolerated. An IPv4-mapped IPv6 address such as `::ffff:1.2.3.4` is normalized to the IPv4 address it means, so both spellings share one cache entry.

A `Location` carries the fields providers agree on:

| Field | Meaning |
|---|---|
| `ip`, `class`, `source` | The address, its kind, and where the answer came from |
| `provider` | The driver that answered, such as `maxmind` |
| `country_code`, `country` | ISO code and English name |
| `continent_code`, `is_eu` | When the driver provides them |
| `region`, `region_code`, `city`, `postal_code` | The finer geography |
| `latitude`, `longitude`, `accuracy_radius_km` | Approximate coordinates |
| `timezone` | IANA time zone name |
| `isp`, `organization`, `asn` | Network owner, when known |

Fields a provider does not supply stay empty. Nothing is invented to fill a gap. `is_public()` says whether the address is public, and `is_located()` says whether any geography field is present.

## Choosing a Driver

| Driver | Source | Key | Notes |
|---|---|---|---|
| `maxmind` | Local `.mmdb` file | License key for updates | No network, no per-lookup cost, addresses never leave the server |
| `ip-api` | ip-api.com | Optional | Free tier is plain HTTP. A key switches to the HTTPS pro endpoint |
| `ipinfo` | ipinfo.io | Optional token | Token travels in a header, never the URL |
| `ipapi` | ipapi.co | Optional | Keyless tier is rate limited per day |

The MaxMind driver is the production default for most applications. Download GeoLite2-City with the updater command, lookups stay local, and the only recurring job is a weekly update. Choose an API driver when you cannot ship a database file or want ISP data the free database lacks.

**Warning:** The free IP-API endpoint is plain HTTP, all that tier offers, so looked-up addresses cross the network unencrypted. Set `GEOIP_API_KEY` for the HTTPS pro endpoint in production, or use another driver.

Provider endpoints are fixed constants inside the drivers. There is deliberately no endpoint setting, so configuration cannot point lookups, or your API key, at an internal address. Keys are wrapped in `ApiKey`, redacted in debug output and URLs, and absent from errors. Responses are size-capped, redirects are never followed, and provider fields are sanitized before they reach a `Location`.

The driver types are public in the `drivers` module for code that holds one directly: `MaxMind::open(path)` and `MaxMind::from_bytes(bytes)`, `IpApi::free()` and `IpApi::pro(key)`, `Ipinfo::new(token)`, and `IpapiCo::new(key)`, each API driver with `with_transport` and `with_timeout` builders.

### Custom Drivers

A custom provider joins the same API by implementing `GeoIpDriver` and passing it to `GeoIp::with_driver`. Classification, caching, and fallback still apply above it. The trait has two methods: `name()` returns the driver name, and `lookup(ip)` returns a boxed future of a `Location`. A driver may assume the address it receives is public and normalized, and it fails closed on every error path.

```rust
use rupirate::geoip::{FakeDriver, GeoIp, GeoIpConfig, GeoIpError};
use std::sync::Arc;

async fn custom_driver_lookup() -> Result<Option<String>, GeoIpError> {
    // FakeDriver is the built-in table driver. A custom provider
    // implements the same GeoIpDriver trait and slots in here.
    let fake = Arc::new(FakeDriver::new());
    fake.insert_country("1.2.3.4".parse().unwrap(), "PK", "Pakistan");
    let geoip = GeoIp::with_driver(Some(fake), GeoIpConfig::default());
    let location = geoip.lookup_str("1.2.3.4").await?;
    assert_eq!(geoip.driver_name(), Some("fake"));
    Ok(location.country_code)
}
```

`GeoIp::from_config(&config)` builds the configured driver from a `GeoIpConfig` when you construct the service yourself instead of resolving it.

## Fail Closed or Fail Open

The two lookup flavours are the fail-open decision, made at each call site:

```rust
use laravel::container::Inject;
use laravel::http::Request;
use rupirate::geoip::{GeoIp, GeoIpError, Location};

async fn both_flavours(
    geoip: Inject<GeoIp>,
    request: Request,
) -> Result<(Location, Location), GeoIpError> {
    // Fail closed: an error when the provider cannot answer.
    let strict = geoip.lookup_request(&request).await?;
    // Fail open: always a location, fallback included.
    let display = geoip.locate_request(&request).await;
    Ok((strict, display))
}
```

Use `lookup` where the answer matters, such as a compliance rule or a fraud check, and handle `GeoIpError` explicitly. `NotFound` means the provider has no location for the address. `RateLimited` carries the provider's retry hint when it sent one. `InvalidApiKey` and `Unavailable` separate a configuration problem from an outage.

Use `locate` for display and defaults, where a provider outage must never break the page. Configure the fallback your application should assume:

```bash
GEOIP_FALLBACK_COUNTRY_CODE=PK
GEOIP_FALLBACK_COUNTRY=Pakistan
GEOIP_FALLBACK_CITY=Karachi
GEOIP_FALLBACK_TIMEZONE=Asia/Karachi
```

The fallback also fills non-public addresses, so a request from your office network still gets sensible defaults in development. Check `location.source` when you need to know whether an answer came from the driver (`LocationSource::Driver`), the cache (`Cache`), a non-public shortcut (`NonPublic`), or the fallback (`Fallback`).

**Note:** Geolocation is approximate even when it succeeds. City and coordinates are the provider's best guess. Never make an access decision from geography alone.

## Private and Reserved Addresses

Private, loopback, shared, link-local, multicast, documentation, and reserved addresses have no geography. They are answered locally with an empty location, their `IpClass`, and `LocationSource::NonPublic`. They are never sent to an API provider, which would only leak your internal addressing to a third party. The configured fallback still fills the empty fields, so display code gets sensible defaults.

```rust
use laravel::container::Inject;
use rupirate::geoip::{GeoIp, GeoIpError, IpClass, LocationSource};

async fn office_network(geoip: Inject<GeoIp>) -> Result<(), GeoIpError> {
    let location = geoip.lookup_str("192.168.1.10").await?;
    assert_eq!(location.class, IpClass::Private);
    assert_eq!(location.source, LocationSource::NonPublic);
    assert!(!location.is_public());
    Ok(())
}
```

Classification covers IPv4 and IPv6, including unique-local, link-local, documentation, benchmarking, and discard ranges, and addresses outside global unicast. The classes are `Public`, `Private`, `Shared`, `Loopback`, `LinkLocal`, `Multicast`, `Reserved`, `Unspecified`, and `Broadcast`, each with `is_public()` and a `label()`. `classify`, `parse_ip`, and `normalize` are public for code that needs the same rules.

Set `GEOIP_LOOKUP_NON_PUBLIC=true` only when a local database genuinely covers your internal ranges. With an API driver it sends internal addresses to the provider for no benefit.

## Caching

IP geography changes slowly, so found locations are cached for a day by default and not-found answers for five minutes. The cache is bounded by entry count with oldest-first eviction, so a flood of distinct addresses cannot grow it without limit.

```rust
use laravel::container::Inject;
use rupirate::geoip::GeoIp;

async fn cache_report(geoip: Inject<GeoIp>) -> (u64, u64, usize) {
    let stats = geoip.cache_stats();
    println!("{} hits, {} misses, {} entries", stats.hits, stats.misses, stats.entries);
    let report = (stats.hits, stats.misses, stats.entries);
    geoip.clear_cache();
    report
}
```

The cache is per-process. Several servers each keep their own, which is fine for geography and keeps no shared state to poison. Tune it with `GEOIP_CACHE_TTL_SECONDS`, `GEOIP_NEGATIVE_CACHE_TTL_SECONDS`, and `GEOIP_CACHE_CAPACITY`. A capacity of zero disables caching. `LocationCache` is public when you need the cache on its own, with `get`, `put`, `put_not_found`, `clear`, and `stats`.

## Updating the MaxMind Database

MaxMind updates the GeoLite2 databases twice a week. Schedule the updater weekly:

```bash
cargo run -- geoip:update
```

The updater downloads the edition named by `GEOIP_MAXMIND_EDITION` (`GeoLite2-City`, `GeoLite2-Country`, `GeoIP2-City`, or `GeoIP2-Country`) from MaxMind's fixed download endpoint with your license key, then treats the archive as hostile: size caps on the download and the extracted file, exactly one `.mmdb` entry, no path traversal names, and the extracted bytes must open as a database of the expected type. Only then does it replace `GEOIP_MAXMIND_PATH`, atomically, so a failed update leaves the old database serving and a concurrent reader never sees a half-written file.

A running application picks up a replaced database on restart, or immediately when you call `reload_if_changed` on a `MaxMind` driver you hold directly. `info()` reports the open database's type, build epoch, and node count, and `path()` the file it came from. Clear the cache after an update if stale answers matter. `MaxMindUpdater::new(license_key, edition)` and its `update(path)` method are the programmatic form of the command.

## Commands

| Command | What it does |
|---|---|
| `geoip:lookup --ip=1.2.3.4` | Look up one address and print its location |
| `geoip:update` | Download the current MaxMind database and install it at `GEOIP_MAXMIND_PATH`. Needs the `maxmind` feature |

```bash
cargo run -- geoip:lookup --ip=1.2.3.4
```

## Testing

Two doubles cover the two seams. `FakeDriver` answers from a table and records every address it was asked about, which proves private addresses never reach a provider:

```rust
use rupirate::geoip::{FakeDriver, GeoIp, GeoIpConfig, GeoIpError};
use std::sync::Arc;

async fn fake_lookup() -> Result<(), GeoIpError> {
    let fake = Arc::new(FakeDriver::new());
    fake.insert_country("1.2.3.4".parse().unwrap(), "PK", "Pakistan");
    let geoip = GeoIp::with_driver(Some(fake.clone()), GeoIpConfig::default());
    let location = geoip.lookup_str("1.2.3.4").await?;
    assert_eq!(location.country_code.as_deref(), Some("PK"));

    // A private address is answered locally, never asked about.
    let _ = geoip.lookup_str("192.168.1.10").await?;
    assert_eq!(fake.asked().len(), 1);
    Ok(())
}
```

`insert(location)` answers a full `Location` for its address, and `insert_error(ip, error)` makes one address fail, to test fallback paths. An address with no entry answers not-found.

`GeoIpFake` is the recording transport under the API drivers. Queue the provider answers a test needs, then assert on the calls made, with credentials redacted:

```rust
use rupirate::geoip::drivers::IpApi;
use rupirate::geoip::{GeoIp, GeoIpConfig, GeoIpError, GeoIpFake};
use std::sync::Arc;

async fn transport_fake_lookup() -> Result<Option<String>, GeoIpError> {
    let fake = Arc::new(GeoIpFake::new());
    fake.queue_json(r#"{"status":"success","countryCode":"PK","country":"Pakistan"}"#);
    let driver = IpApi::free().with_transport(fake.clone());
    let geoip = GeoIp::with_driver(Some(Arc::new(driver)), GeoIpConfig::default());
    let location = geoip.lookup_str("1.2.3.4").await?;
    assert_eq!(fake.sent_count(), 1);
    Ok(location.country_code)
}
```

`queue(answers)` queues full `ProviderAnswer` values or errors, and `queue_status(status)` queues a bare HTTP status, and `sent()` returns the recorded calls. With nothing queued, the fake fails as unavailable, so a test that forgets to queue an answer cannot pass by accident. The framework HTTP client's own fake also intercepts driver calls, because API drivers send through it.

## Errors

Every failure is a `GeoIpError`, defined in `src/error.rs`. Messages never carry the API key, the provider URL, or the raw provider body.

| Variant | Meaning |
|---|---|
| `NotConfigured` | No driver is set. `locate` still answers the fallback |
| `InvalidConfiguration` | An unsafe or inconsistent setting; the message names it |
| `InvalidIp` | The text was not one IP address |
| `NotFound` | The provider has no location for this address |
| `InvalidApiKey` | The provider rejected the API key. Check `GEOIP_API_KEY` |
| `RateLimited` | The provider rate-limited the lookup; carries `retry_after_seconds` when sent |
| `Unavailable` | The provider could not be reached or answered with a server error |
| `MalformedResponse` | Oversized, non-JSON, or missing the fields a location needs |
| `Provider` | The provider reported an error of its own, sanitized and capped |
| `Database` | The local MaxMind database could not be opened, read, or updated |

`is_transient()` is true for `Unavailable` and `RateLimited`, where retrying later could succeed.

## Configuration

Configuration lives in `src/config.rs` as `GeoIpConfig`. The provider discovers it from the environment; applications override it in `src/config/` like any other section. There is no config file to publish, and deliberately no endpoint setting. Values outside the safe ranges fail the boot instead of weakening a lookup at runtime.

| Env var | Default | Description |
|---|---|---|
| `GEOIP_DRIVER` | _(empty)_ | `maxmind`, `ip-api`, `ipinfo`, or `ipapi`. Empty disables lookups |
| `GEOIP_API_KEY` | _(empty)_ | Provider API key. Required for the IP-API pro endpoint, optional for IPinfo and ipapi.co |
| `GEOIP_MAXMIND_PATH` | _(empty)_ | Path to the `.mmdb` database file |
| `GEOIP_MAXMIND_LICENSE_KEY` | _(empty)_ | License key for `geoip:update` |
| `GEOIP_MAXMIND_EDITION` | `GeoLite2-City` | Edition the updater downloads |
| `GEOIP_CACHE_TTL_SECONDS` | `86400` | Found-location cache lifetime, at most 2592000 |
| `GEOIP_NEGATIVE_CACHE_TTL_SECONDS` | `300` | Not-found cache lifetime, at most 86400 |
| `GEOIP_CACHE_CAPACITY` | `10000` | Most cache entries, at most 1000000; zero disables |
| `GEOIP_TIMEOUT_SECONDS` | `5` | API provider timeout, 1 to 60 |
| `GEOIP_LOOKUP_NON_PUBLIC` | `false` | Ask the driver about private addresses |
| `GEOIP_FALLBACK_COUNTRY_CODE` | _(empty)_ | Fallback country code for `locate`, two letters |
| `GEOIP_FALLBACK_COUNTRY` | _(empty)_ | Fallback country name |
| `GEOIP_FALLBACK_CITY` | _(empty)_ | Fallback city |
| `GEOIP_FALLBACK_TIMEZONE` | _(empty)_ | Fallback IANA time zone |

`GeoIpConfig::validate()` is the boot check, and `build_driver()` builds the configured driver, or `None` when no driver is set.

## API Reference

### GeoIp

| Method | What it does |
|---|---|
| `GeoIp::from_config(config)` | Build from configuration, driver included |
| `GeoIp::with_driver(driver, config)` | Build around your own driver, with cache and fallback policy |
| `driver_name()` | The configured driver name, when one is set |
| `lookup(ip)` / `lookup_str(text)` / `lookup_request(request)` | Fail-closed lookup by address, text, or request |
| `locate(ip)` / `locate_request(request)` | Fail-open lookup with the configured fallback |
| `cache_stats()` / `clear_cache()` | Cache counters, and dropping every cached answer |

### Location

| Type | What it carries |
|---|---|
| `Location` | The fields in the Getting Started table, plus `empty(ip, provider, source)`, `is_public()`, and `is_located()` |
| `LocationSource` | `Driver`, `Cache`, `NonPublic`, or `Fallback` |
| `IpClass` | `Public`, `Private`, `Shared`, `Loopback`, `LinkLocal`, `Multicast`, `Reserved`, `Unspecified`, `Broadcast` |
| `CacheStats` | `hits`, `misses`, `entries` |

### Drivers and Test Doubles

| Type | What it does |
|---|---|
| `GeoIpDriver` | The driver trait: `name()` and `lookup(ip)` |
| `drivers::MaxMind` | Local database driver: `open`, `from_bytes`, `path`, `info`, `reload_if_changed` |
| `drivers::IpApi` | `free()` or `pro(key)`, with `with_transport` and `with_timeout` |
| `drivers::Ipinfo` / `drivers::IpapiCo` | `new(token)`, with `with_transport` and `with_timeout` |
| `MaxMindUpdater` | `new(license_key, edition)`, `with_transport`, `update(path)` (the `maxmind` feature) |
| `FakeDriver` | Table driver for tests: `insert`, `insert_country`, `insert_error`, `asked` |
| `GeoIpFake` | Recording transport: `queue`, `queue_json`, `queue_status`, `sent`, `sent_count` |
| `ApiKey` | Wrapped provider key, redacted in debug output; `ApiKey::new(key)` validates it |

## Limitations

- Geolocation is approximate. Country is usually right; city and coordinates are a guess with an accuracy radius, not a position.
- The cache is per-process and in memory. It does not survive restarts or share across servers.
- Providers differ. IPinfo has no continent or country name, a country database has no city, and missing fields stay empty.
- The MaxMind database is read into memory at open. A city database is tens of megabytes.
- The free IP-API endpoint is plain HTTP. Use its pro key or another driver in production.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-geoip/LICENSE).
