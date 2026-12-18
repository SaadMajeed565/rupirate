# rupirate-analytics

Google Analytics 4 reporting, for Laravel Rust.

You fetch visitors, page views, top pages, referrers, browsers, countries, operating systems, and user types from the GA4 Data API, plus any custom query you build. It is inspired by Spatie `spatie/laravel-analytics` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie, Google, or Laravel.

## Features

- Named reports: visitors and page views per day, per day and title, period totals, most visited pages, top referrers, browsers, countries, operating systems, and user types.
- Custom `get()` queries with metrics, dimensions, limit, offset, ordering, filters, and `keep_empty_rows`, in the shape of upstream's `Analytics::get()`.
- Realtime reports with `get_realtime()` for the last 0 to 29 minutes.
- Service-account authentication: a signed JWT is exchanged for a short-lived token, cached until shortly before expiry; a static access token works too.
- Response caching with a 24-hour default TTL and a 256-entry cap; TTL zero disables it.
- `AnalyticsPeriod` helpers: `days`, `months`, `years`, `week`, `month`, and validated `create`.
- `Analytics::builder()` with validated https endpoints, typed `fetch_totals`, and `set_property_id` for switching properties.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["analytics"] }
```

```bash
# Or with cargo:
cargo add rupirate --features analytics
```

Examples use the facade paths (`rupirate::analytics::`). If you installed the crate directly, use `rupirate_analytics::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-analytics = "0.3.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-analytics = { path = "../rupirate-analytics" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::analytics::AnalyticsServiceProvider);
})
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::analytics::{Analytics, AnalyticsPeriod};

let analytics = app.resolve::<Analytics>().await;
let period = AnalyticsPeriod::days(7);

let daily = analytics
    .fetch_visitors_and_page_views(&period)
    .await?;
// [DailyVisitors { date: "2026-12-01", visitors: 120, page_views: 340 }]

let pages = analytics
    .fetch_most_visited_pages(&period, 10)
    .await?;
// [PageVisit { path: "/pricing", title: "Pricing", views: 512 }]
```

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `ANALYTICS_PROPERTY_ID` | _(empty)_ | GA4 property id, e.g. `123456789` |
| `ANALYTICS_ACCESS_TOKEN` | _(empty)_ | Static OAuth access token (used only when no service account is set) |
| `ANALYTICS_BASE_URL` | `https://analyticsdata.googleapis.com/v1beta` | Data API base URL (override to point at a test double) |
| `ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON` | _(empty)_ | Service-account JSON: a file path, or the JSON itself |
| `ANALYTICS_TOKEN_URL` | _(empty)_ | OAuth token endpoint (Google's default, or `token_uri` from the JSON) |
| `ANALYTICS_CACHE_TTL_SECONDS` | `86400` | Report cache lifetime in seconds; `0` disables caching |
| `ANALYTICS_TIMEOUT_SECONDS` | `30` | HTTP deadline for GA4 and token requests, in seconds |

## Documentation

Full guide: [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-analytics/DOCUMENTATION.md).

## Limitations

- The package has never run against the live Google API; tests use the framework HTTP fake and a local mock server, so the service-account token exchange is untested against Google.
- Most visited pages use the `pagePath` dimension (path only); upstream uses `fullPageUrl` (host plus query string).
- The report cache is in-process memory only; it is not shared between workers or restarts.
- Realtime reports are never cached.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-analytics/LICENSE).
