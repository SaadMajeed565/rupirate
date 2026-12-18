# GeoIP

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Choosing a Driver](#choosing-a-driver)
- [Fail Closed or Fail Open](#fail-closed-or-fail-open)
- [Private and Reserved Addresses](#private-and-reserved-addresses)
- [Caching](#caching)
- [Updating the MaxMind Database](#updating-the-maxmind-database)
- [Testing](#testing)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

GeoIP turns an IP address into a country, region, city, time zone, and coordinates. Use it for local pricing, language defaults, fraud signals, and analytics.

The pieces are separate types, one per concept. `GeoIp` is the entry point. `Location` is the one answer shape above every driver. The drivers in the `drivers` module each own their provider: its fixed endpoint or database file, how the key is presented, and its response shape. `IpClass` and `classify` handle the address itself, and `LocationCache` is the bounded cache.

The running example is a visitor from Karachi, Pakistan, arriving at your application. Your handler asks where the request comes from and defaults the storefront to Pakistani pricing.

## Installation

Add the crate to your `Cargo.toml`:

```toml
[dependencies]
rupirate-geoip = "0.1"
```

Or install it through the facade:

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

Choose a driver in your environment. For the local MaxMind database:

```text
GEOIP_DRIVER=maxmind
GEOIP_MAXMIND_PATH=storage/geoip/GeoLite2-City.mmdb
GEOIP_MAXMIND_LICENSE_KEY=your-license-key
```

For an API driver:

```text
GEOIP_DRIVER=ipinfo
GEOIP_API_KEY=your-token
```

With no driver set, the application boots and lookups fail closed, while the fail-open `locate` answers the configured fallback. A named driver with a missing database path, an unreadable database, or a malformed key fails the boot.

Every driver is behind its own Cargo feature, and all four are on by default. An application that only uses the local database can turn the API drivers off:

```toml
rupirate-geoip = { version = "0.1", default-features = false, features = ["maxmind"] }
```

## Getting Started

Resolve `GeoIp` from the container and locate the request:

```rust
use laravel::container::Inject;
use rupirate::geoip::GeoIp;

async fn home(geoip: Inject<GeoIp>, request: Request) -> laravel::Result<()> {
    let location = geoip.locate_request(&request).await;
    let country = location.country_code.as_deref().unwrap_or("US");
    // Default the storefront for `country`.
    Ok(())
}
```

`locate_request` uses the framework's client address, which already accounts for your trusted proxy setup. Do not read `X-Forwarded-For` yourself; a header anyone can spoof would let visitors choose their own country.

Look up an address you already hold with `lookup`, or text with `lookup_str`:

```rust
let location = geoip.lookup_str("1.2.3.4").await?;
println!("{:?}", location.city);
```

Parsing is strict. Hostnames, zone IDs, CIDR ranges, and leading-zero IPv4 forms are errors, never guesses. An IPv4-mapped IPv6 address such as `::ffff:1.2.3.4` is normalized to the IPv4 address it means, so both spellings share one cache entry.

A `Location` carries the fields providers agree on:

| Field | Meaning |
| --- | --- |
| `ip`, `class`, `source` | The address, its kind, and where the answer came from. |
| `provider` | The driver that answered, such as `maxmind`. |
| `country_code`, `country` | ISO code and English name. |
| `continent_code`, `is_eu` | When the driver provides them. |
| `region`, `region_code`, `city`, `postal_code` | The finer geography. |
| `latitude`, `longitude`, `accuracy_radius_km` | Approximate coordinates. |
| `timezone` | IANA time zone name. |
| `isp`, `organization`, `asn` | Network owner, when known. |

Fields a provider does not supply stay empty. Nothing is invented to fill a gap.

## Choosing a Driver

| Driver | Source | Key | Notes |
| --- | --- | --- | --- |
| `maxmind` | Local `.mmdb` file | License key for updates | No network, no per-lookup cost, addresses never leave the server. |
| `ip-api` | ip-api.com | Optional | Free tier is plain HTTP. A key switches to the HTTPS pro endpoint. |
| `ipinfo` | ipinfo.io | Optional token | Token travels in a header, never the URL. |
| `ipapi` | ipapi.co | Optional | Keyless tier is rate limited per day. |

The MaxMind driver is the production default for most applications. Download GeoLite2-City with the updater command, lookups stay local, and the only recurring job is a weekly update. Choose an API driver when you cannot ship a database file or want ISP data the free database lacks.

> [!WARNING]
> The free IP-API endpoint is plain HTTP, all that tier offers, so looked-up addresses cross the network unencrypted. Set `GEOIP_API_KEY` for the HTTPS pro endpoint in production, or use another driver.

Provider endpoints are fixed constants inside the drivers. There is deliberately no endpoint setting, so configuration cannot point lookups, or your API key, at an internal address. Keys are wrapped, redacted in debug output and URLs, and absent from errors. Responses are size-capped, redirects are never followed, and provider fields are sanitized before they reach a `Location`.

A custom provider joins the same API by implementing `GeoIpDriver` and passing it to `GeoIp::with_driver`. Classification, caching, and fallback still apply above it.

## Fail Closed or Fail Open

The two lookup flavours are the fail-open decision, made at each call site:

```rust
// Fail closed: an error when the provider cannot answer.
let location = geoip.lookup_request(&request).await?;

// Fail open: always a location, fallback included.
let location = geoip.locate_request(&request).await;
```

Use `lookup` where the answer matters, such as a compliance rule or a fraud check, and handle `GeoIpError` explicitly. `NotFound` means the provider has no location for the address. `RateLimited` carries the provider's retry hint when it sent one. `InvalidApiKey` and `Unavailable` separate a configuration problem from an outage.

Use `locate` for display and defaults, where a provider outage must never break the page. Configure the fallback your application should assume:

```text
GEOIP_FALLBACK_COUNTRY_CODE=PK
GEOIP_FALLBACK_COUNTRY=Pakistan
GEOIP_FALLBACK_CITY=Karachi
GEOIP_FALLBACK_TIMEZONE=Asia/Karachi
```

The fallback also fills non-public addresses, so a request from your office network still gets sensible defaults in development. Check `location.source` when you need to know whether an answer came from the driver, the cache, a non-public shortcut, or the fallback.

> [!NOTE]
> Geolocation is approximate even when it succeeds. City and coordinates are the provider's best guess. Never make an access decision from geography alone.

## Private and Reserved Addresses

Private, loopback, shared, link-local, multicast, documentation, and reserved addresses have no geography. They are answered locally with an empty location, their `IpClass`, and `LocationSource::NonPublic`. They are never sent to an API provider, which would only leak your internal addressing to a third party.

```rust
let location = geoip.lookup_str("192.168.1.10").await?;
assert_eq!(location.class, IpClass::Private);
```

Classification covers IPv4 and IPv6, including unique-local, link-local, documentation, benchmarking, and discard ranges, and addresses outside global unicast. `classify` and `parse_ip` are public for code that needs the same rules.

Set `GEOIP_LOOKUP_NON_PUBLIC=true` only when a local database genuinely covers your internal ranges. With an API driver it sends internal addresses to the provider for no benefit.

## Caching

IP geography changes slowly, so found locations are cached for a day by default and not-found answers for five minutes. The cache is bounded by entry count with oldest-first eviction, so a flood of distinct addresses cannot grow it without limit.

```rust
let stats = geoip.cache_stats();
println!("{} hits, {} misses, {} entries", stats.hits, stats.misses, stats.entries);
geoip.clear_cache();
```

The cache is per-process. Several servers each keep their own, which is fine for geography and keeps no shared state to poison. Tune it with `GEOIP_CACHE_TTL_SECONDS`, `GEOIP_NEGATIVE_CACHE_TTL_SECONDS`, and `GEOIP_CACHE_CAPACITY`. A capacity of zero disables caching.

## Updating the MaxMind Database

MaxMind updates the GeoLite2 databases twice a week. Schedule the updater weekly:

```bash
cargo run -- geoip:update
```

The updater downloads the edition named by `GEOIP_MAXMIND_EDITION` from MaxMind's fixed download endpoint with your license key, then treats the archive as hostile: size caps on the download and the extracted file, exactly one `.mmdb` entry, no path traversal names, and the extracted bytes must open as a database of the expected type. Only then does it replace `GEOIP_MAXMIND_PATH`, atomically, so a failed update leaves the old database serving and a concurrent reader never sees a half-written file.

Inspect a single lookup from the console with:

```bash
cargo run -- geoip:lookup --ip=1.2.3.4
```

A running application picks up a replaced database on restart, or immediately when you call `reload_if_changed` on a `MaxMind` driver you hold directly. Clear the cache after an update if stale answers matter.

## Testing

Two doubles cover the two seams. `FakeDriver` answers from a table and records every address it was asked about, which proves private addresses never reach a provider:

```rust
let fake = Arc::new(FakeDriver::new());
fake.insert_country("1.2.3.4".parse()?, "PK", "Pakistan");
let geoip = GeoIp::with_driver(Some(fake.clone()), GeoIpConfig::default());
let location = geoip.lookup_str("1.2.3.4").await?;
assert_eq!(location.country_code.as_deref(), Some("PK"));
```

`GeoIpFake` is the recording transport under the API drivers. Queue the provider answers a test needs, then assert on the calls made, with credentials redacted:

```rust
let fake = Arc::new(GeoIpFake::new());
fake.queue_json(r#"{"status":"success","countryCode":"PK"}"#);
let driver = IpApi::free().with_transport(fake.clone());
```

With nothing queued, the fake fails as unavailable, so a test that forgets to queue an answer cannot pass by accident. The framework HTTP client's own fake also intercepts driver calls, because API drivers send through it.

## Configuration

| Variable | Default | Meaning |
| --- | --- | --- |
| `GEOIP_DRIVER` | empty | `maxmind`, `ip-api`, `ipinfo`, or `ipapi`. |
| `GEOIP_API_KEY` | empty | Provider API key, where the driver uses one. |
| `GEOIP_MAXMIND_PATH` | empty | Path to the `.mmdb` database file. |
| `GEOIP_MAXMIND_LICENSE_KEY` | empty | License key for `geoip:update`. |
| `GEOIP_MAXMIND_EDITION` | `GeoLite2-City` | Edition the updater downloads. |
| `GEOIP_CACHE_TTL_SECONDS` | `86400` | Found-location cache lifetime. |
| `GEOIP_NEGATIVE_CACHE_TTL_SECONDS` | `300` | Not-found cache lifetime. |
| `GEOIP_CACHE_CAPACITY` | `10000` | Most cache entries; zero disables. |
| `GEOIP_TIMEOUT_SECONDS` | `5` | API provider timeout, 1 to 60. |
| `GEOIP_LOOKUP_NON_PUBLIC` | `false` | Ask the driver about private addresses. |
| `GEOIP_FALLBACK_COUNTRY_CODE` | empty | Fallback country code for `locate`. |
| `GEOIP_FALLBACK_COUNTRY` | empty | Fallback country name. |
| `GEOIP_FALLBACK_CITY` | empty | Fallback city. |
| `GEOIP_FALLBACK_TIMEZONE` | empty | Fallback time zone. |

Applications override the section in `src/config/` like any other section. Values outside the safe ranges fail the boot instead of weakening a lookup at runtime.

## Limitations

- Geolocation is approximate. Country is usually right; city and coordinates are a guess with an accuracy radius, not a position.
- The cache is per-process and in memory. It does not survive restarts or share across servers.
- Providers differ. IPinfo has no continent or country name, a country database has no city, and missing fields stay empty.
- The MaxMind database is read into memory at open. A city database is tens of megabytes.
- The free IP-API endpoint is plain HTTP. Use its pro key or another driver in production.

## License

MIT
