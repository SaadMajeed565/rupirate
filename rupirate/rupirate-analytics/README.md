# rupirate-analytics

[![crates.io](https://img.shields.io/crates/v/rupirate-analytics.svg)](https://crates.io/crates/rupirate-analytics)
[![downloads](https://img.shields.io/crates/d/rupirate-analytics.svg)](https://crates.io/crates/rupirate-analytics)
[![license](https://img.shields.io/crates/l/rupirate-analytics.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-analytics/LICENSE)
[![docs.rs](https://docs.rs/rupirate-analytics/badge.svg)](https://docs.rs/rupirate-analytics)

Google Analytics 4 reporting for Laravel Rust. You fetch visitors, page views, top pages, referrers, browsers, countries, operating systems, and user types from the GA4 Data API as typed rows, plus any custom query you build, and realtime reports for the last 29 minutes.

## Features

- Named reports: visitors and page views per day, per day and title, period totals, most visited pages, top referrers, browsers, countries, operating systems, and user types.
- Custom `get()` queries with metrics, dimensions, limit, offset, ordering, dimension and metric filters, and `keep_empty_rows`.
- Realtime reports with `get_realtime()` for the last 0 to 29 minutes.
- Service-account authentication: a signed JWT is exchanged for a short-lived token, cached until shortly before expiry. A static access token works too.
- Response caching with a 24-hour default TTL and a 256-entry cap. A TTL of zero disables it.
- `AnalyticsPeriod` helpers: `days`, `months`, `years`, `week`, `month`, and validated `create`.
- `Analytics::builder()` with validated https endpoints, typed `fetch_totals`, and `set_property_id` for switching properties.
- Secrets stay out of logs and errors: the config `Debug` output redacts the token and the service-account JSON.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["analytics"] }
```

```bash
# Or with cargo:
cargo add rupirate --features analytics
```

Or install the crate directly:

```toml
[dependencies]
rupirate-analytics = "0.3.1"
```

Examples use the facade paths (`rupirate::analytics::...`). If you installed the crate directly, use `rupirate_analytics::...` instead.

Register the provider in your application:

```rust
use laravel::Application;
use rupirate::analytics::AnalyticsServiceProvider;

fn register_provider() {
    Application::configure().with_providers(|providers| {
        providers.add(AnalyticsServiceProvider);
    });
}
```

The provider registers `Analytics` as a singleton built from the package config. Set at least your property id and one credential before you call anything:

```bash
ANALYTICS_PROPERTY_ID=123456789
ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON=storage/app/analytics/service-account-credentials.json
```

## Quick Start

This example is a weekly traffic dashboard for a blog, on GA4 property `123456789`:

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, AnalyticsPeriod};

async fn dashboard(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let period = AnalyticsPeriod::days(7);

    let daily = analytics.fetch_visitors_and_page_views(&period).await?;
    // One DailyVisitors per day, oldest first:
    // DailyVisitors { date: "2026-12-01", visitors: 120, page_views: 340 }

    let pages = analytics.fetch_most_visited_pages(&period, 10).await?;
    // PageVisit { path: "/pricing", title: "Pricing", views: 512 }

    let totals = analytics.fetch_totals(&period).await?;
    // PeriodTotals { visitors: 118, page_views: 550 }

    let _ = (daily, pages, totals);
    Ok(())
}
```

Every report method returns `laravel::Result`, so a missing credential or a Google error is an `Err`, never an empty list.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `ANALYTICS_PROPERTY_ID` | empty | GA4 property id, for example `123456789`. |
| `ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON` | empty | Service-account JSON: a file path, or the JSON itself. Wins over a static token. |
| `ANALYTICS_ACCESS_TOKEN` | empty | Static OAuth access token, used only when no service account is set. |
| `ANALYTICS_BASE_URL` | `https://analyticsdata.googleapis.com/v1beta` | Data API base URL. Override it to point at a test double. |
| `ANALYTICS_TOKEN_URL` | empty | OAuth token endpoint. Empty means Google's default, or `token_uri` from the JSON. |
| `ANALYTICS_CACHE_TTL_SECONDS` | `86400` | Report cache lifetime in seconds. `0` disables caching. |
| `ANALYTICS_TIMEOUT_SECONDS` | `30` | HTTP deadline for GA4 and token requests, in seconds. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-analytics/DOCUMENTATION.md) for the full guide: periods, every named report, custom and realtime queries, caching, authentication, and the API reference.

## Limitations

- The package has not been run against the live Google API. Tests use the framework HTTP fake and a local mock server, so the service-account token exchange is untested against Google.
- Most visited pages use the `pagePath` dimension (path only), so `/pricing` and `/pricing?ref=x` count as one page.
- The report cache is in-process memory only. It is not shared between workers or restarts, and realtime reports are never cached.
- The package reads GA4 only. It cannot write data, manage properties, or administer users.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-analytics/LICENSE).
