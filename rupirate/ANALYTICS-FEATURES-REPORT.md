# rupirate-analytics — features report

Loop worker report, 2026-12-08. Upstream is Spatie `spatie/laravel-analytics` v5
(PHP) and Spatie's own Rust port `spatie_analytics` (docs verified live
2026-12-08). Before this loop the crate had 4 named reports, a static bearer
token only, no caching, no periods beyond `days`/`week`/`month`, and no
`DOCUMENTATION.md`.

## Gaps found and built

| # | Upstream feature | Status |
|---|---|---|
| 1 | Service-account auth (JWT grant, token exchange, token cache) | Built. `src/service_account.rs`: parses JSON from a file path or inline text, signs an RS256 JWT, POSTs the JWT-bearer grant, caches the token until shortly before expiry. Config `ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON`, `ANALYTICS_TOKEN_URL`. |
| 2 | `fetchVisitorsAndPageViewsByDate` | Built. `fetch_visitors_and_page_views_by_date`, `DailyPageVisitors` (date, title, visitors, page_views). |
| 3 | `fetchUserTypes` | Built. `fetch_user_types`, `UserType` (new/returning/`(not set)`). |
| 4 | `fetchTopBrowsers` | Built. `fetch_top_browsers`, `Browser`. |
| 5 | `fetchTopCountries` | Built. `fetch_top_countries`, `Country`. |
| 6 | `fetchTopOperatingSystems` | Built. `fetch_top_operating_systems`, `OperatingSystem`. |
| 7 | Distinct period totals | Built. `fetch_period_totals` (one row, no date dimension). The old summing `fetch_total_visitors_and_page_views` is kept; docs now warn daily active users are not additive. |
| 8 | Generic `get()` | Built. `Query` builder (metrics, dimensions, max_results, offset, order_bys, dimension/metric filters, keep_empty_rows) and `ReportRow`/`ReportValue` (Count/Date/Text, typed from the response `metricHeaders`). Validation runs before cache or network. |
| 9 | Realtime reports | Built (Spatie Rust parity; PHP has none). `get_realtime` with `MinuteRange` (0..=29, start is the older minute), `runRealtimeReport`, never cached, offset/empty-rows rejected. |
| 10 | Response caching | Built. In-process TTL cache, default 86,400 s (upstream 60 x 24 min), keyed by base URL + property + full request body, 256-entry cap with oldest eviction. `ANALYTICS_CACHE_TTL_SECONDS`, 0 disables. |
| 11 | Periods `months`, `years`, `create` | Built. Month-end clamping (`months(1)` from 2026-03-31 starts 2026-02-28), `create` validates format and order, every report validates the period before requesting. |
| 12 | Config: cache TTL, timeout | Built. `ANALYTICS_CACHE_TTL_SECONDS` (86400), `ANALYTICS_TIMEOUT_SECONDS` (30). |

## Changed behavior (0.1.0 is unpublished, so no compat break ships)

- `fetch_top_referrers` now uses upstream's `pageReferrer` + `screenPageViews`
  instead of `sessionSource` + `sessions`. `Referrer` fields are now
  `referrer` and `views` (were `source` and `sessions`).
- `fetch_most_visited_pages` keeps `pagePath` where upstream uses
  `fullPageUrl`. Documented as a deliberate deviation: path only, no host
  or query string, matching the local mock GA4 server.

## Security findings, all proven live with tests

- S1. Unbounded `limit` could request unlimited rows. Already capped at
  10,000; test proves `max_results(0)` sends `limit "1"` and 99,999 sends
  `"10000"`.
- S2. Non-numeric property id could reshape the request URL path. Already
  rejected; red-team test proves 8 hostile ids (newline, `../`, `:runReport`,
  query, fragment, full-width digits) are all rejected.
- S3. Named parsers silently turned malformed metrics into 0. Kept for
  named reports (upstream-lenient), but generic `get()` now errors on a
  non-integer `TYPE_INTEGER` value instead of a silent zero. Proven live.
- S4. Cache key did not exist (no cache). New cache keys on base URL +
  property + full request body; test proves two properties never share an
  entry.
- S5. Error messages could carry credentials. Tests prove a 403 error never
  contains the access token, and a bad private key error never contains key
  material.
- S6. Hostile numeric inputs could overflow date/time arithmetic
  (`days(i64::MAX)`, `with_cache_ttl_secs(u64::MAX)`,
  `expires_in: u64::MAX` from a lying token endpoint). Found in the second
  re-read; all clamped (days 1..=36500, months 1..=1200, years 1..=100, TTL
  max 1 year, timeout 1..=3600 s, token expiry 60..=86400 s) with regression
  tests.
- S7. Query names are JSON-encoded, never interpolated. Red-team test sends
  a metric name containing `"}, {"name": "sessions` and proves it arrives
  as one JSON string value.

## Deliberately not built

- `Analytics::fake()` (PHP testing helper). The framework `client::fake()`
  already covers it, and the docs show the pattern. Not a gap.
- A shared/persistent cache store (file/Redis). The framework has no cache
  store this crate can reuse without a new dependency, and Redis is never
  tested live on this VM. In-process cache only, documented.
- Writing to GA4, property/user administration. Upstream is read-only too.
- Pagination across `rowCount` for `get()`. GA4 caps a response at 10,000
  rows and this crate caps `limit` at 10,000, so one request always covers
  the requested limit.

## Design decisions (mine, not the user's)

- A configured service account wins over a static access token.
- Named parsers stay lenient (malformed metric becomes 0); generic `get()`
  is strict.
- Realtime reports bypass the cache entirely.
- Token URL precedence: `ANALYTICS_TOKEN_URL` env, then `token_uri` from
  the service-account JSON, then Google's default.
- Report cache cap 256 entries, oldest evicted; token refresh skew 60 s.

## New dependency

- `jsonwebtoken = "9"` (RS256 JWT signing for the service-account grant).
  Already in the workspace lock via passport; all transitive deps were
  already cached, so the build resolves offline. Justification: no other
  crate in the workspace signs RS256 JWTs for Google, and hand-rolling
  RSA signing is out of the question.

## Verification

- 47 tests pass (19 unit, 20 integration, 7 red-team, 1 live-HTTP):
  was 8 (4 unit + 4 integration).
- Live-HTTP test runs a real socket mock in-process and proves the bearer
  token is sent on real requests.
- Testbed `/admin/analytics` renders end to end against the mock GA4
  server on port 18082 with the new code.
- `cargo clippy --all-targets`: 0 warnings. `cargo fmt --check`: clean.
  `cargo publish --dry-run`: passes. Testbed `cargo check`: passes.
