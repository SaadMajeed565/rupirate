# rupirate-geoip Completion Report

Date: 2026-12-15. Status: built, not shipped. Nothing published, pushed, or committed. Facade not edited; wiring spec below for coordinator integration.

## Verdict

Necessity PASS. Built as one package with feature-gated provider drivers, per the provider-pattern rule. Version 0.1.0.

## Necessity evidence (installed laravel-rust 0.3.0 source)

- Grep `geoip|geolocation|maxmind` over all 22 laravel-rust 0.3.0 crates: 0 hits. No IP-location capability exists in the framework.
- Framework already provides, and geoip reuses rather than duplicates: client IP resolution behind trusted proxies (`Request::ip()`, including IPv4-mapped normalization) and the HTTP client (fake interception, URL redaction, redirect and retry policy hooks). Geoip adds classification, drivers, cache, and fallback above those.
- One crate, drivers feature-gated (`maxmind`, `ip-api`, `ipinfo`, `ipapi`, all default), one lookup API, escape hatches where providers differ: driver structs are public with their own constructors, `GeoIpDriver` is public for custom providers, and provider-only fields stay optional in `Location` instead of being invented.

## API shape

Entry point `GeoIp` (provider `GeoIpServiceProvider`, `GEOIP_*` env config; no driver boots and fails closed, a named driver with a missing database or malformed key fails boot). Concept classes, one per file:

- `GeoIp` (`geoip.rs`): classification, cache, driver, fallback. `lookup`/`lookup_str`/`lookup_request` fail closed; `locate`/`locate_request` fail open to the configured fallback. The fail-open versus closed choice is explicit at every call site and documented as display-only.
- `Location` and `LocationSource` (`location.rs`): one answer shape, honest `None`s, field sanitization.
- `IpClass`, `classify`, `parse_ip`, `normalize` (`ip.rs`): strict parsing, IPv4-mapped normalization, full private/reserved classification for IPv4 and IPv6.
- Drivers (`drivers/`): `MaxMind` (local `.mmdb`, metadata, reload-if-changed), `IpApi` (free HTTP tier or pro HTTPS with key), `Ipinfo` (token in Authorization header), `IpapiCo`. Each owns its fixed endpoint, key presentation, and response shape.
- `LocationCache` and `CacheStats` (`cache.rs`): bounded by count and TTL, negative answers cached shorter, oldest-first eviction, per-process.
- `MaxMindUpdater` (`updater.rs`) plus `geoip:update` and `geoip:lookup` commands (`commands.rs`): allow-listed editions, verified atomic install.
- `GeoIpFake` recording transport and `FakeDriver` table driver for tests; env-gated ignored live test in `tests/live.rs`.

## Hostile coverage

- IP parsing: strict standard parser, zone IDs, hostnames, CIDR, ports, and leading-zero forms refused; IPv4-mapped IPv6 normalized so both spellings share cache and classification. Private, loopback, shared (CGNAT), link-local, multicast, documentation, benchmarking, discard, and non-global-unicast IPv6 ranges are answered locally with their class and never sent to a provider (asserted in tests via the fake driver's asked list), unless `GEOIP_LOOKUP_NON_PUBLIC` is explicitly on.
- SSRF: provider endpoints are fixed constants in the drivers; there is deliberately no endpoint configuration. The only variable URL parts are a parsed IP address and the key. Redirects are never followed, retries are off, timeouts are bounded, and the updater edition is allow-listed.
- API keys: wrapped in `ApiKey` (redacted Debug, no Display, charset and length validated), sent by header where the provider allows (IPinfo), redacted in `ProviderCall` Debug and `url()`, redacted in framework client logs, and absent from every error. Tested: key string appears in none of Debug, URL, or error output.
- Provider answers: 64 KiB cap enforced in transport and driver, non-JSON and non-object bodies malformed, status mapping for auth (401/403), rate limit (429 with capped Retry-After), not-found shapes per provider, and server errors. Fields are sanitized: country and continent codes must be two letters, text capped at 256 bytes with no control characters, coordinates must be finite and in range, time zones must match the IANA charset. Provider error messages are capped at 200 chars and stripped of control characters.
- Cache bounds: entry cap with eviction tested at 20 inserts into capacity 5; TTLs validated; negative caching prevents not-found hammering; the order queue is compacted so refreshes cannot grow it without bound.
- MaxMind database: file size cap before reading into memory, open fails at boot for missing or corrupt files, lookup errors surface as database errors, reload keeps the old database when a replacement is corrupt.
- Updater archive: download and extracted-size caps, exactly one `.mmdb` entry, traversal entry names refused (tested with a hand-patched tar header, since the tar builder refuses to write one), extracted bytes must open as a database of the expected edition family before disk changes, install is write-beside-then-rename with fsync, and every failure leaves the old file byte-identical (asserted).
- Fail-open honesty: `locate` answers are marked `LocationSource::Fallback` or `NonPublic`, so display code can tell a guess from an answer; docs state never to use geography for access decisions.

## Verification

Run 2026-12-15 in the shared workspace, `-j 1` to `-j 2`, offline after dependency fetch. Parallel builders repeatedly exhausted disk quota and the build lock during this run; results below are the completed runs, not attempts.

- `cargo test -p rupirate-geoip`: 8 package tests and 6 red-team tests passed, 0 failed; 1 live test ignored (needs real provider accounts, env-gated). 1 doc test ignored.
- `cargo clippy -p rupirate-geoip --all-targets -- -D warnings`: clean. `cargo fmt --check`: clean.
- Feature matrix: `--no-default-features` and `--no-default-features --features maxmind` both compile warning-free. `cargo package --list --allow-dirty`: complete. `cargo publish --dry-run --allow-dirty`: passed, packaged and verified, upload aborted as dry run.

The MaxMind tests use a synthetic `.mmdb` built byte by byte in the test suite (one-node IPv4 tree, real MMDB data encoding, real metadata), parsed by the maxminddb crate. That proves format handling, driver mapping, and updater verification. It does not prove MaxMind's production databases or any live provider API; no live geoip accounts exist in this environment, and none is claimed. Provider response shapes are from the providers' documented formats, exercised through the recording fake transport.

## Facade wiring spec (coordinator)

In `rupirate/Cargo.toml` dependencies:

```toml
rupirate-geoip = { version = "0.1", path = "../rupirate-geoip", optional = true }
```

In `rupirate/Cargo.toml` features (alphabetically after `feed`, before `holidays`; coordinate with fortify if it lands in the same slot):

```toml
geoip = ["dep:rupirate-geoip"]
```

In `rupirate/src/lib.rs` (same position):

```rust
#[cfg(feature = "geoip")]
pub use rupirate_geoip as geoip;
```

User install: `rupirate = { version = "0.3", features = ["geoip"] }`. Provider path: `rupirate::geoip::GeoIpServiceProvider`. Note the facade feature enables the crate's default features, so all four drivers ship; an app wanting only MaxMind should depend on the crate directly with `default-features = false`.

## Caveats

- Own audit, not independent. No real-app run, no live provider accounts, no production MaxMind database proof (see Verification).
- Geolocation is approximate by nature; city and coordinates are provider guesses.
- The free IP-API tier is plain HTTP by the provider's design; the driver warns in docs and switches to HTTPS with a key. Builder default: keep the free tier available rather than refusing it.
- Cache is per-process and in memory; the MaxMind database is read fully into memory (tens of megabytes for a city database).
- Design defaults chosen by builder: cache 24h positive and 5m negative, capacity 10,000, provider timeout 5s, non-public lookups off, fallback empty unless configured, updater editions allow-listed to the four city/country products.

## Needs from user

- Approve ship (publish 0.1.0, facade wiring, push) when ready. Nothing shipped yet.
- Provider accounts or a MaxMind license key for a live smoke test before calling it production-proven.
- Confirm the design defaults above, especially keeping the plain-HTTP free IP-API tier.
