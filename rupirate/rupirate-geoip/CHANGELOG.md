# Changelog

## 0.3.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-geoip` will be documented in this file.

## 0.1.0 - 2026-12-15

- First release. IP geolocation for Laravel Rust: one lookup API over feature-gated MaxMind database, IP-API, IPinfo, and ipapi.co drivers.
- Fail-closed `lookup` and fail-open `locate` with a configured fallback; private, loopback, shared, and reserved addresses answered locally with their class, never sent to a provider.
- Bounded in-memory cache with positive and negative TTLs; fixed provider endpoints, wrapped and redacted API keys, size-capped responses, sanitized provider fields.
- `geoip:lookup` and `geoip:update` commands; the updater verifies the downloaded database before atomically replacing the old file. Recording transport fake and table-driven fake driver for tests.
- The MaxMind driver reads databases through `maxminddb` 0.34, past the RUSTSEC-2025-0132 fix in 0.27; the memory-mapped reader is neither enabled nor used.
