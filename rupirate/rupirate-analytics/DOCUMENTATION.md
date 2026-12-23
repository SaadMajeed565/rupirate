# rupirate-analytics

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Periods](#periods)
- [Named Reports](#named-reports)
  - [Visitors and page views](#visitors-and-page-views)
  - [Most visited pages](#most-visited-pages)
  - [Top referrers](#top-referrers)
  - [Top browsers](#top-browsers)
  - [Top countries](#top-countries)
  - [Top operating systems](#top-operating-systems)
  - [User types](#user-types)
- [Custom Queries](#custom-queries)
  - [Building a query](#building-a-query)
  - [Reading rows](#reading-rows)
  - [Filters](#filters)
- [Realtime Reports](#realtime-reports)
- [Caching](#caching)
- [Authentication](#authentication)
  - [Service account](#service-account)
  - [Static access token](#static-access-token)
- [Error Handling](#error-handling)
- [Testing](#testing)
- [Switching Properties](#switching-properties)
- [Configuration](#configuration)
  - [Building the service in code](#building-the-service-in-code)
- [API Reference](#api-reference)
  - [Analytics](#analytics)
  - [AnalyticsPeriod](#analyticsperiod)
  - [Query and ReportRow](#query-and-reportrow)
  - [Report row types](#report-row-types)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-analytics` reads Google Analytics 4 data in your Laravel Rust app. It calls the GA4 Data API (`runReport` and `runRealtimeReport`) and returns typed rows, so your dashboard code works with `DailyVisitors` and `PageVisit` values instead of raw JSON.

The moving parts are small:

- `Analytics` is the service you resolve from the container. It holds your property id, your credentials, and the report cache. It lives in `src/analytics.rs`.
- `AnalyticsPeriod` is the date range every report takes, in `src/period.rs`.
- Named reports cover the common questions: visitors, top pages, referrers, browsers, countries, operating systems, and user types. The row types are in `src/reports.rs`.
- `Query` covers everything else: any metrics and dimensions, with limits, offsets, ordering, and filters. It lives in `src/query.rs`.
- Authentication is a Google service-account JSON file or a static access token, in `src/service_account.rs`.

This guide uses one example throughout: a weekly traffic dashboard for a blog, on GA4 property `123456789`. You show visitors per day, the most visited pages, and the top countries, all for the last 7 days. Swap in your own property and period. The flow stays the same.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["analytics"] }
```

```bash
# Or with cargo:
cargo add rupirate --features analytics
```

Or install the crate directly:

```toml
[dependencies]
rupirate-analytics = "0.4.0"
```

Examples in this guide use the facade paths (`rupirate::analytics::...`). If you installed the crate directly, use `rupirate_analytics::...` instead. Everything else is identical.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::analytics::AnalyticsServiceProvider;

fn register_provider() {
    Application::configure().with_providers(|providers| {
        providers.add(AnalyticsServiceProvider);
    });
}
```

The provider reads config from the environment and registers `Analytics` as a singleton. Set at least your property id and one credential before you call anything:

```bash
ANALYTICS_PROPERTY_ID=123456789
ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON=storage/app/analytics/service-account-credentials.json
```

There are no migrations. The package stores nothing in your database.

## Getting Started

You receive `Analytics` by injection, or resolve it from the container, and call a named report with a period. Here is the dashboard's first panel, end to end:

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, AnalyticsPeriod};

async fn visitors_panel(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let period = AnalyticsPeriod::days(7);
    let daily = analytics.fetch_visitors_and_page_views(&period).await?;

    for day in &daily {
        // day.date is "2026-12-01", day.visitors 120, day.page_views 340.
        let _ = (day.date.as_str(), day.visitors, day.page_views);
    }

    Ok(())
}
```

You get one `DailyVisitors` per day, oldest first. Every report method returns `laravel::Result`, so a missing credential or a Google error is an `Err`, never an empty list. See [Error Handling](#error-handling).

## Periods

`AnalyticsPeriod` is in `src/period.rs`. Every relative period ends today and counts back that many calendar units, so `days(7)` covers today and the six days before it:

```rust
use rupirate::analytics::AnalyticsPeriod;

fn periods() {
    let week = AnalyticsPeriod::days(7);
    let six_months = AnalyticsPeriod::months(6);
    let one_year = AnalyticsPeriod::years(1);
    let last_week = AnalyticsPeriod::week();
    let last_month = AnalyticsPeriod::month();
    let _ = (week, six_months, one_year, last_week, last_month);
}
```

`months` and `years` clamp to the last valid day of shorter months. `months(1)` from 2026-03-31 starts 2026-02-28, and `years(1)` from 2028-02-29 starts 2027-02-28.

For an explicit range, use `create`. It rejects a reversed or malformed range instead of letting Google return a 400 for it:

```rust
use rupirate::analytics::AnalyticsPeriod;

fn explicit_range() -> laravel::Result<()> {
    let period = AnalyticsPeriod::create("2026-12-01", "2026-12-07")?;
    assert_eq!(period.start_date, "2026-12-01");
    assert_eq!(period.end_date, "2026-12-07");

    // Reversed ranges are an error, before any request.
    assert!(AnalyticsPeriod::create("2026-12-07", "2026-12-01").is_err());
    Ok(())
}
```

Report methods validate the period before any request, so `AnalyticsPeriod::new` with bad dates fails fast too, with the same readable error. `new` itself does not validate, which is why `create` is the one to reach for with user input.

## Named Reports

The named reports are methods on `Analytics` in `src/analytics.rs`. Each takes a period, and the top-N reports also take a row limit. The limit is clamped to the range 1 to 10,000, the most the Data API returns per request, so passing `0` returns one row instead of erroring.

### Visitors and page views

These methods query the `date` dimension with the `activeUsers` and `screenPageViews` metrics:

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, AnalyticsPeriod};

async fn visitors(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let period = AnalyticsPeriod::days(7);

    let daily = analytics.fetch_visitors_and_page_views(&period).await?;
    // DailyVisitors { date: "2026-12-01", visitors: 120, page_views: 340 }

    let by_date = analytics.fetch_visitors_and_page_views_by_date(&period).await?;
    // DailyPageVisitors { date: "2026-12-01", title: "Pricing", visitors: 120, page_views: 340 }

    let (visitors, page_views) =
        analytics.fetch_total_visitors_and_page_views(&period).await?;

    let totals = analytics.fetch_totals(&period).await?;
    // PeriodTotals { visitors: 118, page_views: 550 }

    let _ = (daily, by_date, visitors, page_views, totals);
    Ok(())
}
```

The by-date variant adds the `pageTitle` dimension and orders by date ascending, so you see visitors split by page title as well as date. `fetch_total_visitors_and_page_views` sums the daily rows into one `(visitors, page_views)` tuple.

**Warning:** daily active users are not additive. A person who visits on two days counts twice in the summed total. Use `fetch_totals` (or its tuple form, `fetch_period_totals`) when you want distinct users across the whole period. It asks Google for one row with no date dimension, so active users count once per person.

### Most visited pages

This method queries the `pagePath` and `pageTitle` dimensions with the `screenPageViews` metric, most views first:

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, AnalyticsPeriod};

async fn top_pages(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let period = AnalyticsPeriod::days(7);
    let pages = analytics.fetch_most_visited_pages(&period, 10).await?;

    for page in &pages {
        // page.path is "/pricing", page.title "Pricing", page.views 512.
        let _ = (page.path.as_str(), page.title.as_str(), page.views);
    }

    Ok(())
}
```

**Note:** the dimension is `pagePath`, the path only. `/pricing` and `/pricing?ref=x` count as one page, and the host is not part of the row.

### Top referrers

This method queries the `pageReferrer` dimension with the `screenPageViews` metric, most views first:

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, AnalyticsPeriod};

async fn top_referrers(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let period = AnalyticsPeriod::days(7);
    let referrers = analytics.fetch_top_referrers(&period, 10).await?;
    // Referrer { referrer: "https://example.com/blog", views: 900 }
    let _ = referrers;
    Ok(())
}
```

A referrer is the URL of the page that linked to yours. Google labels missing referrers as `(not set)`, and this package preserves that label.

### Top browsers

This method queries the `browser` dimension with the `screenPageViews` metric, most views first:

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, AnalyticsPeriod};

async fn top_browsers(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let period = AnalyticsPeriod::days(7);
    let browsers = analytics.fetch_top_browsers(&period, 10).await?;
    // Browser { browser: "Chrome", views: 700 }
    let _ = browsers;
    Ok(())
}
```

### Top countries

This method queries the `country` dimension with the `screenPageViews` metric, most views first. This is the dashboard's third panel:

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, AnalyticsPeriod};

async fn top_countries(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let period = AnalyticsPeriod::days(7);
    let countries = analytics.fetch_top_countries(&period, 10).await?;

    for country in &countries {
        // country.country is "Belgium", country.views 300.
        let _ = (country.country.as_str(), country.views);
    }

    Ok(())
}
```

### Top operating systems

This method queries the `operatingSystem` dimension with the `screenPageViews` metric, most views first:

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, AnalyticsPeriod};

async fn top_systems(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let period = AnalyticsPeriod::days(7);
    let systems = analytics.fetch_top_operating_systems(&period, 10).await?;
    // OperatingSystem { operating_system: "macOS", views: 250 }
    let _ = systems;
    Ok(())
}
```

### User types

This method queries the `newVsReturning` dimension with the `activeUsers` metric, most users first. It takes no row limit, because there are only a few user types:

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, AnalyticsPeriod};

async fn user_types(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let period = AnalyticsPeriod::days(7);
    let types = analytics.fetch_user_types(&period).await?;
    // UserType { user_type: "new", users: 80 }
    // UserType { user_type: "returning", users: 40 }
    let _ = types;
    Ok(())
}
```

Each row's `user_type` is `new`, `returning`, or a Google label such as `(not set)`.

## Custom Queries

`get()` is in `src/analytics.rs`, and the query types are in `src/query.rs`. It takes any metrics and dimensions, with a row limit, an offset, ordering, filters, and `keep_empty_rows`, for the questions the named reports do not cover.

### Building a query

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, AnalyticsPeriod, OrderBy, Query};

async fn custom_query(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let period = AnalyticsPeriod::days(7);
    let query = Query::new(["activeUsers", "screenPageViews"], ["country", "city"])
        .max_results(100)
        .offset(20)
        .order_by(OrderBy::metric("activeUsers", true))
        .order_by(OrderBy::dimension("city", false))
        .keep_empty_rows(true);

    let rows = analytics.get(&period, &query).await?;
    let _ = rows;
    Ok(())
}
```

Defaults are ten rows, offset zero, no ordering, no filters, and no empty rows. Each `order_by` call appends a rule in precedence order. `OrderBy::metric` and `OrderBy::dimension` take a name and a `desc` flag.

The query is validated when it runs, before any cache lookup or network request. An empty metric list, an empty name, or `max_results(0)` is an error.

### Reading rows

A row is a `ReportRow`: a map from column name to `ReportValue`. You look a column up by the metric or dimension name you asked for:

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, AnalyticsPeriod, Query};

async fn read_rows(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let period = AnalyticsPeriod::days(7);
    let query = Query::new(["activeUsers"], ["country", "date"]).max_results(100);
    let rows = analytics.get(&period, &query).await?;

    if let Some(row) = rows.first() {
        let users = row.count("activeUsers"); // Some(42)
        let country = row.text("country"); // Some("Belgium")
        let date = row.date("date"); // Some("2026-12-01")
        let _ = (users, country, date);
    }

    Ok(())
}
```

`ReportValue` has three shapes. Integer metrics become `Count(u64)`, using the `TYPE_INTEGER` in Google's `metricHeaders`. The `date` dimension becomes `Date` in `YYYY-MM-DD` form. Everything else stays `Text` with its original string, including decimal metrics such as `bounceRate`. `row.get(name)` returns the raw `ReportValue`, and `row.names()` iterates the column names.

### Filters

You set a dimension filter or a metric filter with raw GA4 `FilterExpression` JSON, exactly as the Data API expects it. A setter replaces any filter set before:

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, AnalyticsPeriod, Query};
use serde_json::json;

async fn filtered_query(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let period = AnalyticsPeriod::days(7);
    let query = Query::new(["activeUsers"], ["country"])
        .dimension_filter(json!({
            "filter": {
                "fieldName": "country",
                "stringFilter": {"matchType": "EXACT", "value": "Belgium"}
            }
        }))
        .metric_filter(json!({
            "filter": {
                "fieldName": "activeUsers",
                "numericFilter": {
                    "operation": "GREATER_THAN",
                    "value": {"int64Value": "10"}
                }
            }
        }));

    let rows = analytics.get(&period, &query).await?;
    let _ = rows;
    Ok(())
}
```

A dimension filter narrows which rows Google returns. A metric filter applies after aggregation, like a SQL `HAVING` clause, and cannot use dimensions.

## Realtime Reports

`get_realtime()` is in `src/analytics.rs`, and `MinuteRange` is in `src/query.rs`. It calls `runRealtimeReport` with the same query shape as `get()`, for the last minutes instead of a date period:

```rust
use laravel::container::Inject;
use rupirate::analytics::{Analytics, MinuteRange, Query};

async fn realtime(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let query = Query::new(["activeUsers"], ["country"]).max_results(100);
    let rows = analytics.get_realtime(&MinuteRange::create(29, 0)?, &query).await?;

    for row in &rows {
        let _ = (row.text("country"), row.count("activeUsers"));
    }

    Ok(())
}
```

`MinuteRange::create(start, end)` takes minutes ago, from 0 to 29, for standard GA4 properties. The start is the older minute, so `create(29, 0)` means the last 29 minutes up to now. A start below the end, or either minute above 29, is an error.

Realtime reports do not support offsets or empty rows. Passing either is an error before any request, and realtime responses are never cached.

## Caching

The cache lives in `src/analytics.rs`. Standard reports are cached in process memory, keyed by base URL, property id, and the full request body, so two properties or two queries never share an entry.

The default lifetime is 86,400 seconds (24 hours). At most 256 entries are kept. The oldest entry is evicted past that, so the cache cannot grow without bound, and expired entries are dropped when a new one is stored. You set the lifetime per service with `with_cache_ttl_secs`, or for the whole app with `ANALYTICS_CACHE_TTL_SECONDS`. A TTL of zero disables caching:

```rust
use rupirate::analytics::Analytics;

fn cache_settings() -> laravel::Result<()> {
    let hourly = Analytics::builder()
        .property_id("123456789")
        .access_token("your-access-token")
        .cache_ttl_secs(3600)
        .build()?;
    let uncached = Analytics::builder()
        .property_id("123456789")
        .access_token("your-access-token")
        .cache_ttl_secs(0)
        .build()?;
    let _ = (hourly, uncached);
    Ok(())
}
```

You clear the cache by hand with `analytics.clear_cache()`. Realtime reports bypass the cache entirely.

**Note:** the cache is per process. Two workers and two restarts do not share it, so the first request after a restart always hits Google.

## Authentication

Authentication is in `src/service_account.rs` and `src/analytics.rs`. You authenticate with a Google service-account JSON file or a static access token. When a service account is configured it wins over a static token.

```mermaid
flowchart LR
    SA[Service-account JSON] --> JWT[Signed JWT]
    JWT --> T[Token endpoint]
    T --> AT[Short-lived access token]
    AT --> API[GA4 Data API]
    ST[Static access token] -. only when no service account .-> API
```

### Service account

You create the credentials in the Google Cloud Console: select or create a project, enable the Google Analytics Data API, create a service account, and download a JSON key. Then you give the service account's email address the Analyst role on your GA4 property, under Property Access Management in the Analytics admin section.

Point the package at the JSON file, or paste the JSON itself:

```bash
ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON=storage/app/analytics/service-account-credentials.json
```

The value is a file path unless it starts with `{`, in which case it is the JSON itself. The package reads `client_email` and `private_key` from it, signs an RS256 JWT, and exchanges it at the token endpoint for a short-lived access token. The token is cached in memory and refreshed shortly before it expires, so a burst of reports costs one exchange.

The token endpoint is Google's `https://oauth2.googleapis.com/token` by default. The package uses `token_uri` from the JSON file when the file names one, and `ANALYTICS_TOKEN_URL` overrides both. Point the token URL at a test double to exercise the exchange offline.

**Warning:** the JSON file holds a private key. Never commit it to git, and never log it. Error messages name the failure only. The key itself never appears in one, and the config's `Debug` output redacts it.

### Static access token

When no service account is configured, the package sends `ANALYTICS_ACCESS_TOKEN` as a bearer token. You obtain the token yourself, from a service account or a user OAuth flow, and you refresh it yourself: the package does not refresh a static token.

```bash
ANALYTICS_ACCESS_TOKEN=ya29.your-access-token
```

This is the simplest setup for a quick check or a test, and the only setup that needs no JSON file.

## Error Handling

Report methods return `laravel::Result`. The failure modes are:

| Situation | Result |
|---|---|
| Property id empty or not numeric | Error naming the problem, before any request. |
| No credential configured | Error naming the env vars to set. |
| Period reversed or malformed | Error naming the bad dates, before any request. |
| Invalid query (no metrics, zero limit, empty name) | Error naming the problem, before any request. |
| Google returns an error status | Error carrying Google's status. |
| Token endpoint fails or returns no token | Error naming the failure, without the key or the token. |
| Malformed integer in a custom query response | Error naming the metric and the bad value. |

Named parsers are lenient: a missing or malformed metric in a named report parses as zero, and a missing dimension as an empty string, so a partial Google response still yields rows. Custom `get()` rows are strict instead: a value Google typed `TYPE_INTEGER` that does not parse as a count is an error, never a silent zero.

Error messages never contain the access token, the service-account private key, or a signed assertion. Requests follow no redirects, and HTTP errors report the status only, never the response body.

## Testing

You test against the framework HTTP fake, with no Google account and no network. This is the same pattern the package's own tests use:

```rust
// doccheck: skip - the HTTP fake needs a running application context.
use laravel::container::Inject;
use laravel::http::client;
use rupirate::analytics::{Analytics, AnalyticsPeriod};
use serde_json::json;

async fn fake_google(analytics: Inject<Analytics>) -> laravel::Result<()> {
    let _http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({
            "rows": [
                { "dimensionValues": [{ "value": "20261201" }],
                  "metricValues": [{ "value": "120" }, { "value": "340" }] }
            ]
        })),
    );

    let daily = analytics
        .fetch_visitors_and_page_views(&AnalyticsPeriod::days(7))
        .await?;
    assert_eq!(daily[0].visitors, 120);
    assert_eq!(daily[0].page_views, 340);

    Ok(())
}
```

You can also point `ANALYTICS_BASE_URL` at a local server that answers `runReport`, and run the package against that. The fake's `sent()` list shows every request the package made, so you can assert on the request body, for example the `limit` it sent, or that a repeated identical report sent only one request because of the cache.

To exercise the service-account exchange, fake the token endpoint too and point the package at it with `with_token_url` or `ANALYTICS_TOKEN_URL`.

## Switching Properties

`set_property_id` points a service at another GA4 property and clears the report cache, so no row from the old property is served for the new one. It validates the new id and returns an error for an empty or non-numeric one. `property_id()` reads the current id back:

```rust
use rupirate::analytics::Analytics;

fn switch_property() -> laravel::Result<()> {
    let mut analytics = Analytics::builder()
        .property_id("123456789")
        .access_token("your-access-token")
        .build()?;

    assert_eq!(analytics.property_id(), "123456789");
    analytics.set_property_id("987654321")?;
    assert_eq!(analytics.property_id(), "987654321");
    assert!(analytics.set_property_id("not-a-number").is_err());

    Ok(())
}
```

**Note:** the container singleton is shared. Switching its property affects every later user of that singleton, so build a separate service with `Analytics::builder()` when two properties are in play at once.

## Configuration

The config struct is `AnalyticsConfig` in `src/config.rs`. Every setting is an env var, read when the provider's config hook runs:

| Env var | Default | Effect |
|---|---|---|
| `ANALYTICS_PROPERTY_ID` | empty | GA4 property id, for example `123456789`. |
| `ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON` | empty | Service-account JSON: a file path, or the JSON itself when it starts with `{`. Wins over a static token. |
| `ANALYTICS_ACCESS_TOKEN` | empty | Static OAuth access token, used only when no service account is set. Never refreshed by the package. |
| `ANALYTICS_BASE_URL` | `https://analyticsdata.googleapis.com/v1beta` | Data API base URL. Override it to point at a test double. |
| `ANALYTICS_TOKEN_URL` | empty | OAuth token endpoint. Empty means Google's default, or `token_uri` from the service-account JSON. |
| `ANALYTICS_CACHE_TTL_SECONDS` | `86400` | Report cache lifetime in seconds. `0` disables caching. |
| `ANALYTICS_TIMEOUT_SECONDS` | `30` | HTTP deadline for GA4 and token requests, in seconds. |

You override the section in `src/config/` like any other config section. The access token and the service-account JSON are redacted in the config's `Debug` output.

### Building the service in code

You can also build the service in code instead of resolving the singleton. `Analytics::builder()` names each setting instead of relying on positional strings, and validates the endpoints before any request:

```rust
use rupirate::analytics::Analytics;

fn build_in_code() -> laravel::Result<Analytics> {
    Analytics::builder()
        .property_id("123456789")
        .access_token("your-access-token")
        .cache_ttl_secs(3600)
        .timeout_secs(30)
        .build()
}
```

Endpoint URLs (the base URL, the token URL, and a service account's `token_uri`) must be https, or http on loopback for a test double, with no userinfo, query, or fragment: they carry the bearer token and the signed assertion.

| Builder method | Effect |
|---|---|
| `property_id(id)` | The GA4 property id. |
| `access_token(token)` | A static access token. |
| `service_account(creds)` | Service-account credentials, parsed with `ServiceAccountCredentials::from_json_str`. |
| `base_url(url)` / `token_url(url)` | Endpoint overrides, validated at `build()`. |
| `cache_ttl_secs(secs)` | Report cache lifetime. `0` disables caching. |
| `timeout_secs(secs)` | HTTP deadline for GA4 and token requests. |
| `build()` | Validate and build the service. |

`Analytics::new(property_id, access_token, base_url)` remains supported, with `with_service_account`, `with_token_url`, `with_cache_ttl_secs`, and `with_timeout_secs` for the rest. `Analytics::from_config(&AnalyticsConfig)` is how the provider builds the singleton.

## API Reference

### Analytics

| Method | What it returns |
|---|---|
| `fetch_visitors_and_page_views(period)` | `Vec<DailyVisitors>`, oldest first. |
| `fetch_visitors_and_page_views_by_date(period)` | `Vec<DailyPageVisitors>`, split by page title. |
| `fetch_total_visitors_and_page_views(period)` | `(visitors, page_views)`, summed over the daily rows. |
| `fetch_totals(period)` / `fetch_period_totals(period)` | Distinct-user totals, as `PeriodTotals` or a tuple. |
| `fetch_most_visited_pages(period, max)` | `Vec<PageVisit>`, most views first. |
| `fetch_top_referrers(period, max)` | `Vec<Referrer>`, most views first. |
| `fetch_top_browsers(period, max)` | `Vec<Browser>`, most views first. |
| `fetch_top_countries(period, max)` | `Vec<Country>`, most views first. |
| `fetch_top_operating_systems(period, max)` | `Vec<OperatingSystem>`, most views first. |
| `fetch_user_types(period)` | `Vec<UserType>`, most users first. |
| `get(period, query)` | `Vec<ReportRow>` for a custom query. |
| `get_realtime(minutes, query)` | `Vec<ReportRow>` for the last minutes. Never cached. |
| `property_id()` / `set_property_id(id)` | Read or switch the GA4 property. Switching clears the cache. |
| `clear_cache()` | Drop every cached report. |
| `builder()` / `new(...)` / `from_config(...)` | Build a service. |

### AnalyticsPeriod

| Method | What it does |
|---|---|
| `days(n)`, `months(n)`, `years(n)` | A period ending today, counting back `n` calendar units. |
| `week()` / `month()` | The last 7 days, or the last 30 days. |
| `create(start, end)` | An explicit `YYYY-MM-DD` range, validated. |
| `new(start, end)` | An explicit range without validation. Report methods validate it. |
| `validate()` | Check both dates parse and the start is not after the end. |

The fields are `start_date` and `end_date`, both `YYYY-MM-DD` strings.

### Query and ReportRow

| Method | What it does |
|---|---|
| `Query::new(metrics, dimensions)` | Start a query. Defaults: 10 rows, offset 0, no ordering, no filters, no empty rows. |
| `max_results(n)` / `offset(n)` | Row limit (clamped to 1 to 10,000 when it runs) and rows to skip. |
| `order_by(OrderBy::metric(name, desc))` | Append a sort rule. `OrderBy::dimension` sorts on a dimension. |
| `dimension_filter(json)` / `metric_filter(json)` | Set a raw GA4 `FilterExpression`. A setter replaces the previous filter. |
| `keep_empty_rows(bool)` | Keep rows where every metric is zero. |
| `MinuteRange::create(start, end)` | A realtime range in minutes ago, 0 to 29. |
| `row.count(name)` / `row.text(name)` / `row.date(name)` | Read one column as a count, text, or date. |
| `row.get(name)` / `row.names()` | The raw `ReportValue`, or the column names. |

### Report row types

| Type | Fields |
|---|---|
| `DailyVisitors` | `date`, `visitors`, `page_views` |
| `DailyPageVisitors` | `date`, `title`, `visitors`, `page_views` |
| `PeriodTotals` | `visitors`, `page_views` |
| `PageVisit` | `path`, `title`, `views` |
| `Referrer` | `referrer`, `views` |
| `Browser` | `browser`, `views` |
| `Country` | `country`, `views` |
| `OperatingSystem` | `operating_system`, `views` |
| `UserType` | `user_type`, `users` |

Dates are `YYYY-MM-DD` strings. Counts are `u64`.

## Limitations

- The package has not been run against the live Google API. Tests use the framework HTTP fake and a local mock server, so the service-account token exchange is untested against Google.
- Most visited pages use the `pagePath` dimension (path only), so `/pricing` and `/pricing?ref=x` count as one page. The host and query string are not in the row.
- The report cache is in-process memory only. It is not shared between workers or restarts.
- Realtime reports are never cached, and they support no offset and no empty rows. Standard GA4 properties cover the last 29 minutes.
- A static access token is never refreshed by the package. Use a service account for anything long-lived.
- The package reads GA4 only. It cannot write data, manage properties, or administer users.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-analytics/LICENSE).
