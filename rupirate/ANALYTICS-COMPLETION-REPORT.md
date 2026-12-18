# rupirate-analytics — completion report (Phase A batch E, 2026-12-15)

Version 0.2.1 -> 0.3.0 (local only, not published/pushed). Facade constraint for this crate updated 0.2 -> 0.3 in `rupirate/Cargo.toml`.

## API before/after
- Before: `Analytics::new(property, token, base)` positional strings; tuple totals; row types + parsers inside the 1120-line `analytics.rs`; any http endpoint accepted.
- After: `Analytics::builder()` (validated), `fetch_totals() -> PeriodTotals`, `set_property_id()`/`clear_cache()`/`property_id()`, row types + parsers in `reports` (re-exported, paths unchanged). Breaking: https-only endpoints (http loopback only), query caps (10 metrics/9 dimensions, no duplicates, identifier field names, object filters), strict zero-padded period dates.

## Defects fixed
- `ServiceAccountCredentials` derived `Debug` printed the private key. Now redacted; config too.
- Bearer token / signed JWT could go to plaintext or userinfo/query-bearing URLs, follow redirects, and be echoed back in framework status errors (body summary) into logs. All closed: endpoint validation incl. `token_uri`, no redirects, URL redaction, status-only errors.
- Unbounded response parsing/caching (16 MiB cap), unbounded credentials file (1 MiB), hand-built `MinuteRange` bypassed validation in `get_realtime`, short-lived tokens re-exchanged every report, daily-total sums could overflow.

## Features
- Added above. Blocked: live Google proof (below); multi-property concurrent reporting beyond `set_property_id` is upstream-shaped already.

## Tests
51 passed (23 unit, 1 live_http loopback, 20 package, 7 redteam, 0 doc + 1 ignored). Facade feature `analytics` compiles (check).

## Caveats / live proof needed
- Never run against live Google. User must provide: a GA4 property id and either a service-account JSON whose account has Viewer access to that property, or a static OAuth access token, then run one named report + one realtime report and confirm rows match the GA4 UI.
- Audit was my own, not independent; crate not run in a real app. Framework client reads whole response bodies, so the 16 MiB cap bounds parsing/caching, not download memory.
