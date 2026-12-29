# Changelog

## 0.5.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.4.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.3.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-analytics` will be documented in this file.

## 0.3.0 — 2026-12-15

- Quality sweep. Breaking: endpoint URLs must be https (http only on loopback) with no userinfo, query, or fragment, for the base URL, the token URL, and a service-account `token_uri`; custom queries are capped at the Data API's 10 metrics / 9 dimensions, reject duplicate or non-identifier field names and non-object filters; periods require zero-padded `YYYY-MM-DD`.
- Security: `ServiceAccountCredentials` and `AnalyticsConfig` redact secrets in `Debug` (the private key previously printed); requests follow no redirects and redact their URL; HTTP errors no longer embed the response body, which a hostile endpoint could use to echo the token or signed assertion into logs; responses over 16 MiB are rejected; service-account JSON is capped at 1 MiB.
- New: `Analytics::builder()`, `fetch_totals` returning typed `PeriodTotals`, `set_property_id` (upstream `setPropertyId`, clears the cache), `clear_cache`, `property_id()`. Report row types and parsers moved to `reports` (re-exported, paths unchanged). Short-lived tokens no longer re-exchange on every report. Realtime minute ranges are validated even when built by hand.

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs, so they work from crates.io. No code changes.

## 0.2.0 — 2026-12-09

- Moved to laravel-rust 0.3 (sqlx removed, unified database API).

## 0.1.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::analytics::`); direct-install import paths are noted after Installation.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, matching the README.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions.

## 0.1.0 — 2026-12-08

- Initial release: GA4 Data API reporting with named reports (visitors and page views per day and per title, period totals, most visited pages, top referrers, browsers, countries, operating systems, user types), custom `get()` queries with filters and ordering, realtime reports, service-account JWT token exchange with a static-token fallback, in-process report caching, and validated periods.
