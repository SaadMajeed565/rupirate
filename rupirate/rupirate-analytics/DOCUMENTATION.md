# rupirate-analytics

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Periods](#periods)
- [Visitors and page views](#visitors-and-page-views)
- [Most visited pages](#most-visited-pages)
- [Top referrers](#top-referrers)
- [Top browsers](#top-browsers)
- [Top countries](#top-countries)
- [Top operating systems](#top-operating-systems)
- [User types](#user-types)
- [Custom queries](#custom-queries)
  - [Building a query](#building-a-query)
  - [Reading rows](#reading-rows)
  - [Filters](#filters)
- [Realtime reports](#realtime-reports)
- [Caching](#caching)
- [Authentication](#authentication)
  - [Service account](#service-account)
  - [Static access token](#static-access-token)
- [Error handling](#error-handling)
- [Testing](#testing)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this package to read Google Analytics 4 data in a Laravel Rust app. It calls the GA4 Data API (`runReport` and `runRealtimeReport`) and returns typed rows.

The moving parts are small:

- `Analytics` is the service you resolve from the container. It holds your property id, your credentials, and the report cache.
- `AnalyticsPeriod` is the date range every report takes.
- Named reports cover the common questions: visitors, top pages, referrers, browsers, countries, operating systems, and user types.
- `Query` covers everything else: any metrics and dimensions, with limits, offsets, ordering, and filters.
- Authentication is a Google service-account JSON file or a static access token.

The running example through this guide is a weekly traffic dashboard for your blog. You show visitors per day, the most visited pages, and the top countries, all for the last 7 days, from GA4 property `123456789`.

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

Or install the crate directly:

```toml
[dependencies]
rupirate-analytics = "0.3.0"
```

Register the provider. The provider reads config from the environment and registers `Analytics` as a singleton.

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::analytics::AnalyticsServiceProvider);
})
```

Set at least your property id and one credential before you call anything:

```sh
ANALYTICS_PROPERTY_ID=123456789
ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON=storage/app/analytics/service-account-credentials.json
```

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

Resolve `Analytics` from the container and call a named report. This is in `src/analytics.rs`.

```rust
use rupirate::analytics::{Analytics, AnalyticsPeriod};

let analytics = app.resolve::<Analytics>().await;
let period = AnalyticsPeriod::days(7);

let daily = analytics
    .fetch_visitors_and_page_views(&period)
    .await?;
```

You get one `DailyVisitors` per day, oldest first:

```rust
// [DailyVisitors { date: "2026-12-01", visitors: 120, page_views: 340 }]
```

Every report method returns `laravel::Result`, so a missing credential or a Google error is an `Err`, never an empty list. See [Error handling](#error-handling).

## Periods

`AnalyticsPeriod` is in `src/period.rs`. Every period ends today and counts back that many calendar units, so `days(7)` covers today and the six days before it.

```rust
use rupirate::analytics::AnalyticsPeriod;

let week = AnalyticsPeriod::days(7);
let six_months = AnalyticsPeriod::months(6);
let one_year = AnalyticsPeriod::years(1);
let last_week = AnalyticsPeriod::week();
let last_month = AnalyticsPeriod::month();
```

`months` and `years` clamp to the last valid day of shorter months. `months(1)` from 2026-03-31 starts 2026-02-28, and `years(1)` from 2028-02-29 starts 2027-02-28.

For an explicit range, use `create`. It rejects a reversed or malformed range instead of letting Google return a 400 for it.

```rust
let period = AnalyticsPeriod::create("2026-12-01", "2026-12-07")?;
// Err: start date 2026-12-07 is after end date 2026-12-01
let bad = AnalyticsPeriod::create("2026-12-07", "2026-12-01");
```

Report methods validate the period before any request, so `AnalyticsPeriod::new` with bad dates fails fast too, with the same readable error.

## Visitors and page views

These methods are in `src/analytics.rs`. They query the `date` dimension with the `activeUsers` and `screenPageViews` metrics.

```rust
let daily = analytics
    .fetch_visitors_and_page_views(&period)
    .await?;
// [DailyVisitors { date: "2026-12-01", visitors: 120, page_views: 340 }]
```

For visitors split by page title as well as date, use the by-date variant. It adds the `pageTitle` dimension and orders by date ascending.

```rust
let by_date = analytics
    .fetch_visitors_and_page_views_by_date(&period)
    .await?;
// [DailyPageVisitors { date: "2026-12-01", title: "Pricing", visitors: 120, page_views: 340 }]
```

For the totals of a period, sum the daily rows with `fetch_total_visitors_and_page_views`. It returns one `(visitors, page_views)` tuple.

```rust
let (visitors, page_views) = analytics
    .fetch_total_visitors_and_page_views(&period)
    .await?;
```

> [!WARNING]
> Daily active users are not additive. A person who visits on two days counts twice in the summed total. Use `fetch_period_totals` when you want distinct users across the whole period.

`fetch_period_totals` asks Google for one row with no date dimension, so active users count once per person.

```rust
let (users, views) = analytics.fetch_period_totals(&period).await?;
// (118, 550): 118 distinct people, 550 page views
```

## Most visited pages

This method is in `src/analytics.rs`. It queries the `pagePath` and `pageTitle` dimensions with the `screenPageViews` metric, most views first.

```rust
let pages = analytics
    .fetch_most_visited_pages(&period, 10)
    .await?;
// [PageVisit { path: "/pricing", title: "Pricing", views: 512 }]
```

`max_results` is clamped to the range 1 to 10,000, the most the Data API returns per request. Pass `0` and you get one row, not an error.

> [!NOTE]
> Upstream uses the `fullPageUrl` dimension, which includes the host and query string. This package uses `pagePath` (path only), so `/pricing` and `/pricing?ref=x` count as one page.

## Top referrers

This method is in `src/analytics.rs`. It queries the `pageReferrer` dimension with the `screenPageViews` metric, most views first.

```rust
let referrers = analytics
    .fetch_top_referrers(&period, 10)
    .await?;
// [Referrer { referrer: "https://example.com/blog", views: 900 }]
```

A referrer is the URL of the page that linked to yours. Google labels missing referrers as `(not set)`, and this package preserves that label.

## Top browsers

This method is in `src/analytics.rs`. It queries the `browser` dimension with the `screenPageViews` metric, most views first.

```rust
let browsers = analytics
    .fetch_top_browsers(&period, 10)
    .await?;
// [Browser { browser: "Chrome", views: 700 }]
```

## Top countries

This method is in `src/analytics.rs`. It queries the `country` dimension with the `screenPageViews` metric, most views first.

```rust
let countries = analytics
    .fetch_top_countries(&period, 10)
    .await?;
// [Country { country: "Belgium", views: 300 }]
```

## Top operating systems

This method is in `src/analytics.rs`. It queries the `operatingSystem` dimension with the `screenPageViews` metric, most views first.

```rust
let systems = analytics
    .fetch_top_operating_systems(&period, 10)
    .await?;
// [OperatingSystem { operating_system: "macOS", views: 250 }]
```

## User types

This method is in `src/analytics.rs`. It queries the `newVsReturning` dimension with the `activeUsers` metric, most users first.

```rust
let types = analytics.fetch_user_types(&period).await?;
// [UserType { user_type: "new", users: 80 }, UserType { user_type: "returning", users: 40 }]
```

Each row's `user_type` is `new`, `returning`, or a Google label such as `(not set)`.

## Custom queries

`get()` is in `src/analytics.rs`, and the query types are in `src/query.rs`. It is the Rust shape of upstream's `Analytics::get()`: any metrics and dimensions, with a row limit, an offset, ordering, filters, and `keep_empty_rows`.

### Building a query

```rust
use rupirate::analytics::{OrderBy, Query};

let query = Query::new(["activeUsers", "screenPageViews"], ["country", "city"])
    .max_results(100)
    .offset(20)
    .order_by(OrderBy::metric("activeUsers", true))
    .order_by(OrderBy::dimension("city", false))
    .keep_empty_rows(true);

let rows = analytics.get(&period, &query).await?;
```

Defaults are ten rows, offset zero, no ordering, no filters, and no empty rows. Each `order_by` call appends a rule in precedence order. `OrderBy::metric` and `OrderBy::dimension` take a name and a `desc` flag.

The query is validated when it runs, before any cache lookup or network request. An empty metric list, an empty name, or `max_results(0)` is an error.

### Reading rows

A row is a `ReportRow`: a map from column name to `ReportValue`. You look a column up by the metric or dimension name you asked for.

```rust
let row = &rows[0];
let users = row.count("activeUsers");   // Some(42)
let country = row.text("country");      // Some("Belgium")
let date = row.date("date");            // Some("2026-12-01")
```

`ReportValue` has three shapes. Integer metrics become `Count(u64)` using the `TYPE_INTEGER` in Google's `metricHeaders`. The `date` dimension becomes `Date` in `YYYY-MM-DD` form. Everything else stays `Text` with its original string, including decimal metrics such as `bounceRate`.

### Filters

Set a dimension filter or a metric filter with raw GA4 `FilterExpression` JSON, exactly as the Data API expects it. A setter replaces any filter set before.

```rust
use serde_json::json;

let query = Query::new(["activeUsers"], ["country"])
    .dimension_filter(json!({
        "filter": {"fieldName": "country", "stringFilter": {"matchType": "EXACT", "value": "Belgium"}}
    }))
    .metric_filter(json!({
        "filter": {"fieldName": "activeUsers", "numericFilter": {"operation": "GREATER_THAN", "value": {"int64Value": "10"}}}
    }));
```

A dimension filter narrows which rows Google returns. A metric filter applies after aggregation, like a SQL `HAVING` clause, and cannot use dimensions.

## Realtime reports

`get_realtime()` is in `src/analytics.rs`, and `MinuteRange` is in `src/query.rs`. It calls `runRealtimeReport` with the same query shape as `get()`, for the last minutes instead of a date period.

```rust
use rupirate::analytics::{MinuteRange, Query};

let query = Query::new(["activeUsers"], ["country"]).max_results(100);
let rows = analytics
    .get_realtime(&MinuteRange::create(29, 0)?, &query)
    .await?;
```

`MinuteRange::create(start, end)` takes minutes ago, from 0 to 29, for standard GA4 properties. The start is the older minute, so `create(29, 0)` means the last 29 minutes up to now. A start below the end, or either minute above 29, is an error.

Realtime reports do not support offsets or empty rows. Passing either is an error before any request, and realtime responses are never cached.

## Caching

The cache lives in `src/analytics.rs`. Standard reports are cached in process memory, keyed by base URL, property id, and the full request body, so two properties or two queries never share an entry.

The default lifetime is 86,400 seconds (24 hours), matching upstream's `cache_lifetime_in_minutes` of 60 times 24. At most 256 entries are kept; the oldest entry is evicted past that, so the cache cannot grow without bound. Expired entries are dropped when a new one is stored.

```rust
let analytics = Analytics::new(property_id, token, base_url)
    .with_cache_ttl_secs(3600); // one hour
let uncached = Analytics::new(property_id, token, base_url)
    .with_cache_ttl_secs(0);    // caching disabled
```

Set `ANALYTICS_CACHE_TTL_SECONDS=0` to disable caching from the environment. Realtime reports bypass the cache entirely.

> [!NOTE]
> The cache is per process. Two workers and two restarts do not share it, so the first request after a restart always hits Google.

## Authentication

Authentication is in `src/service_account.rs` and `src/analytics.rs`. You authenticate with a Google service-account JSON file or a static access token. When a service account is configured it wins over a static token. This precedence is a package default, not an upstream rule.

### Service account

This is the upstream way. You create the credentials in the Google Cloud Console: select or create a project, enable the Google Analytics Data API, create a service account, and download a JSON key. Then you give the service account's email address the Analyst role on your GA4 property, under Property Access Management in the Analytics admin section.

Point the package at the JSON file, or paste the JSON itself:

```sh
ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON=storage/app/analytics/service-account-credentials.json
```

The value is a file path unless it starts with `{`, in which case it is the JSON itself. The package reads `client_email` and `private_key` from it, signs an RS256 JWT, and exchanges it at the token endpoint for a short-lived access token. The token is cached in memory and refreshed shortly before it expires, so a burst of reports costs one exchange.

The token endpoint is Google's `https://oauth2.googleapis.com/token` by default. The package uses `token_uri` from the JSON file when the file names one, and `ANALYTICS_TOKEN_URL` overrides both. Point the token URL at a test double to exercise the exchange offline.

> [!WARNING]
> The JSON file holds a private key. Never commit it to git, and never log it. Error messages name the failure only; the key itself never appears in one.

### Static access token

When no service account is configured, the package sends `ANALYTICS_ACCESS_TOKEN` as a bearer token. You obtain the token yourself, from a service account or a user OAuth flow, and you refresh it yourself: the package does not refresh a static token.

```sh
ANALYTICS_ACCESS_TOKEN=ya29.your-access-token
```

This is the simplest setup for a quick check or a test, and the only setup that needs no JSON file.

## Error handling

Report methods return `laravel::Result`. The failure modes are:

| Situation | Result |
|---|---|
| Property id empty or not numeric | Error naming the problem, before any request |
| No credential configured | Error naming the env vars to set |
| Period reversed or malformed | Error naming the bad dates, before any request |
| Invalid query (no metrics, zero limit, empty name) | Error naming the problem, before any request |
| Google returns an error status | Error carrying Google's status and message |
| Token endpoint fails or returns no token | Error naming the failure, without the key or the token |
| Malformed integer in a custom query response | Error naming the metric and the bad value |

Named parsers are lenient where upstream is lenient: a missing or malformed metric in a named report parses as zero, and a missing dimension as an empty string, so a partial Google response still yields rows. Custom `get()` rows are strict instead: a value Google typed `TYPE_INTEGER` that does not parse as a count is an error, never a silent zero.

Error messages never contain the access token, the service-account private key, or a signed assertion.

## Testing

You test against the framework HTTP fake, with no Google account and no network. This is the same pattern the package's own tests use.

```rust
use laravel::http::client;
use serde_json::json;

let _http = client::fake().with(
    "analyticsdata.googleapis.com/*",
    client::response().json(json!({
        "rows": [
            { "dimensionValues": [{ "value": "20261201" }],
              "metricValues": [{ "value": "120" }, { "value": "340" }] },
        ],
    })),
);

let rows = analytics
    .fetch_visitors_and_page_views(&AnalyticsPeriod::days(7))
    .await?;
```

You can also point `ANALYTICS_BASE_URL` at a local server that answers `runReport`, and run the package against that. The fake's `sent()` list shows every request the package made, so you can assert on the request body, for example the `limit` it sent, or that a repeated identical report sent only one request because of the cache.

To exercise the service-account exchange, fake the token endpoint too and point the package at it with `with_token_url`. The package's own tests do this with a throwaway test key.

## Configuration

`AnalyticsConfig` is in `src/config.rs`. Every field comes from the environment, and every field has a default.

| Env | Default | Meaning |
|---|---|---|
| `ANALYTICS_PROPERTY_ID` | _(empty)_ | GA4 property id, e.g. `123456789` |
| `ANALYTICS_ACCESS_TOKEN` | _(empty)_ | Static OAuth access token (used only when no service account is set) |
| `ANALYTICS_BASE_URL` | `https://analyticsdata.googleapis.com/v1beta` | Data API base URL (override to point at a test double) |
| `ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON` | _(empty)_ | Service-account JSON: a file path, or the JSON itself |
| `ANALYTICS_TOKEN_URL` | _(empty)_ | OAuth token endpoint (Google's default, or `token_uri` from the JSON) |
| `ANALYTICS_CACHE_TTL_SECONDS` | `86400` | Report cache lifetime in seconds; `0` disables caching |
| `ANALYTICS_TIMEOUT_SECONDS` | `30` | HTTP deadline for GA4 and token requests, in seconds |

## Switching properties and building by hand

`set_property_id` points a service at another GA4 property (upstream's `setPropertyId`) and clears the report cache, so no row from the old property is served for the new one. `fetch_totals` returns the period totals as a typed `PeriodTotals` instead of a tuple.

When you build the service in code, `Analytics::builder()` names each setting instead of relying on positional strings, and validates the endpoints before any request:

```rust
let analytics = Analytics::builder()
    .property_id("123456789")
    .access_token(token)
    .build()?;
```

Endpoint URLs (base URL, token URL, and a service account's `token_uri`) must be https, or http on loopback for a test double, with no userinfo, query, or fragment: they carry the bearer token and the signed assertion. Requests follow no redirects, and HTTP errors report the status only, never the response body.

## Limitations

- The package has never run against the live Google API. Tests use the framework HTTP fake and a local mock server, so the service-account token exchange is untested against Google.
- Most visited pages use the `pagePath` dimension (path only); upstream uses `fullPageUrl` (host plus query string).
- The report cache is in-process memory only. It is not shared between workers or restarts.
- Realtime reports are never cached, and they support no offset and no empty rows.
- The package reads GA4 only. It cannot write data, manage properties, or administer users.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-analytics/LICENSE).
