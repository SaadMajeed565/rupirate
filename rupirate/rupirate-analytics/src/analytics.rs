//! The analytics service: Google Analytics 4 Data API reporting.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use laravel::http::client;
use laravel::time::ToSpan;
use serde_json::{json, Value};

use crate::config::AnalyticsConfig;
use crate::period::AnalyticsPeriod;
use crate::query::{MinuteRange, OrderBy, OrderByKind, Query, ReportRow, ReportValue};
use crate::service_account::{ServiceAccountCredentials, DEFAULT_TOKEN_URL};

/// Hard cap for GA4 `limit` so a typo cannot request unbounded rows.
/// The Data API returns at most 10,000 rows per request.
const MAX_REPORT_ROWS: u32 = 10_000;
/// Default HTTP deadline for GA4 API calls, in seconds.
const DEFAULT_TIMEOUT_SECS: i64 = 30;
/// Default report cache lifetime, in seconds: 24 hours, matching
/// upstream's `cache_lifetime_in_minutes` of 60 * 24.
const DEFAULT_CACHE_TTL_SECS: u64 = 86_400;
/// Maximum cached report responses held in memory. The oldest entry is
/// evicted past this, so the cache cannot grow without bound.
const MAX_CACHE_ENTRIES: usize = 256;
/// A cached access token is refreshed this far before it expires.
const TOKEN_REFRESH_SKEW: Duration = Duration::from_secs(60);

/// One day of visitors and page views.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DailyVisitors {
    /// Date in `YYYY-MM-DD`.
    pub date: String,
    pub visitors: u64,
    pub page_views: u64,
}

/// One day of visitors and page views for one page title.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DailyPageVisitors {
    /// Date in `YYYY-MM-DD`.
    pub date: String,
    pub title: String,
    pub visitors: u64,
    pub page_views: u64,
}

/// One of the most visited pages.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PageVisit {
    pub path: String,
    pub title: String,
    pub views: u64,
}

/// One top referrer: the page referrer URL and its page views.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Referrer {
    pub referrer: String,
    pub views: u64,
}

/// One top browser.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Browser {
    pub browser: String,
    pub views: u64,
}

/// One top country.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Country {
    pub country: String,
    pub views: u64,
}

/// One top operating system.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OperatingSystem {
    pub operating_system: String,
    pub views: u64,
}

/// One user type: `new` or `returning` (or a Google label such as
/// `(not set)`), with its active users.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UserType {
    pub user_type: String,
    pub users: u64,
}

/// In-memory report cache: response JSON by request key, expiring after
/// the configured TTL. Keyed by base URL, property, and the full request
/// body, so two properties or two queries never share an entry.
struct ReportCache {
    entries: HashMap<String, (Value, Instant)>,
    order: VecDeque<String>,
}

impl ReportCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&mut self, key: &str) -> Option<Value> {
        let expired = match self.entries.get(key) {
            Some((value, expires_at)) if Instant::now() < *expires_at => {
                return Some(value.clone());
            }
            Some(_) => true,
            None => false,
        };
        if expired {
            self.entries.remove(key);
        }
        None
    }

    fn insert(&mut self, key: String, value: Value, ttl: Duration) {
        let now = Instant::now();
        self.entries.retain(|_, (_, expires_at)| *expires_at > now);
        if self.entries.len() >= MAX_CACHE_ENTRIES {
            while self.entries.len() >= MAX_CACHE_ENTRIES {
                match self.order.pop_front() {
                    Some(old) => {
                        self.entries.remove(&old);
                    }
                    None => break,
                }
            }
        }
        self.order.retain(|k| k != &key);
        self.order.push_back(key.clone());
        self.entries.insert(key, (value, now + ttl));
    }
}

/// Google Analytics 4 reporting, in the shape of Spatie Analytics:
/// visitors and page views, most visited pages, top referrers, browsers,
/// countries, operating systems, user types, and custom queries.
///
/// Talks to the GA4 Data API (`runReport`) with an OAuth access token.
/// The token comes from a Google service-account JSON file when one is
/// configured (the upstream way: a signed JWT is exchanged for a
/// short-lived token, cached until shortly before expiry), or from a
/// static `ANALYTICS_ACCESS_TOKEN` otherwise. Point `base_url` at a test
/// double to run it offline.
pub struct Analytics {
    property_id: String,
    access_token: String,
    base_url: String,
    token_url: String,
    service_account: Option<ServiceAccountCredentials>,
    cache_ttl: Duration,
    timeout_secs: i64,
    cache: Mutex<ReportCache>,
    token: Mutex<Option<(String, Instant)>>,
}

impl Analytics {
    pub fn new(
        property_id: impl Into<String>,
        access_token: impl Into<String>,
        base_url: impl Into<String>,
    ) -> Self {
        Self {
            property_id: property_id.into(),
            access_token: access_token.into(),
            base_url: base_url.into(),
            token_url: DEFAULT_TOKEN_URL.to_string(),
            service_account: None,
            cache_ttl: Duration::from_secs(DEFAULT_CACHE_TTL_SECS),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            cache: Mutex::new(ReportCache::new()),
            token: Mutex::new(None),
        }
    }

    /// Build from the package config: static token or service-account
    /// JSON (a file path, or the JSON itself), token URL, cache TTL, and
    /// timeout. A service account configured here wins over a static
    /// access token.
    pub fn from_config(config: &AnalyticsConfig) -> laravel::Result<Self> {
        let mut analytics = Self::new(
            config.property_id.clone(),
            config.access_token.clone(),
            config.base_url.clone(),
        )
        .with_cache_ttl_secs(config.cache_ttl_secs)
        .with_timeout_secs(config.timeout_secs);
        let sa_raw = config.service_account_credentials_json.trim();
        if !sa_raw.is_empty() {
            let json_text = if sa_raw.starts_with('{') {
                sa_raw.to_string()
            } else {
                std::fs::read_to_string(sa_raw).map_err(|e| {
                    laravel::Error::msg(format!(
                        "Analytics could not read service account credentials file '{sa_raw}': {e}"
                    ))
                })?
            };
            let creds = ServiceAccountCredentials::from_json_str(&json_text)?;
            let token_url = if !config.token_url.trim().is_empty() {
                config.token_url.clone()
            } else if let Some(uri) = &creds.token_uri {
                uri.clone()
            } else {
                DEFAULT_TOKEN_URL.to_string()
            };
            analytics = analytics
                .with_service_account(creds)
                .with_token_url(token_url);
        } else if !config.token_url.trim().is_empty() {
            analytics = analytics.with_token_url(config.token_url.clone());
        }
        Ok(analytics)
    }

    /// Use a service account for token exchange instead of a static
    /// access token.
    pub fn with_service_account(mut self, creds: ServiceAccountCredentials) -> Self {
        self.service_account = Some(creds);
        self
    }

    /// Override the OAuth token endpoint (Google's by default). Point it
    /// at a test double to exercise the token exchange offline.
    pub fn with_token_url(mut self, token_url: impl Into<String>) -> Self {
        self.token_url = token_url.into();
        self
    }

    /// How long report responses stay cached. Zero disables the cache.
    /// Capped at one year so a huge value cannot overflow the expiry
    /// arithmetic.
    pub fn with_cache_ttl_secs(mut self, secs: u64) -> Self {
        self.cache_ttl = Duration::from_secs(secs.min(31_536_000));
        self
    }

    /// HTTP deadline for GA4 and token requests, in seconds.
    pub fn with_timeout_secs(mut self, secs: u64) -> Self {
        self.timeout_secs = secs.clamp(1, 3600) as i64;
        self
    }

    fn check_configured(&self) -> laravel::Result<()> {
        if self.property_id.is_empty() {
            return Err(laravel::Error::msg(
                "Analytics property id is not configured (ANALYTICS_PROPERTY_ID)",
            ));
        }
        // GA4 property IDs are numeric. Reject anything else so a bad
        // config value cannot reshape the request URL path.
        if !self.property_id.chars().all(|c| c.is_ascii_digit()) {
            return Err(laravel::Error::msg(
                "Analytics property id must be numeric (ANALYTICS_PROPERTY_ID)",
            ));
        }
        if self.access_token.is_empty() && self.service_account.is_none() {
            return Err(laravel::Error::msg(
                "Analytics access token is not configured (ANALYTICS_ACCESS_TOKEN or ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON)",
            ));
        }
        Ok(())
    }

    /// The bearer token for the next request: the cached service-account
    /// token when one is configured (refreshed before expiry), otherwise
    /// the static access token.
    async fn access_token(&self) -> laravel::Result<String> {
        if self.service_account.is_some() {
            return self.service_account_token().await;
        }
        if !self.access_token.is_empty() {
            return Ok(self.access_token.clone());
        }
        Err(laravel::Error::msg(
            "Analytics access token is not configured (ANALYTICS_ACCESS_TOKEN or ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON)",
        ))
    }

    async fn service_account_token(&self) -> laravel::Result<String> {
        {
            let guard = self.token.lock().unwrap();
            if let Some((token, expires_at)) = guard.as_ref() {
                if Instant::now() + TOKEN_REFRESH_SKEW < *expires_at {
                    return Ok(token.clone());
                }
            }
        }
        let creds = self
            .service_account
            .as_ref()
            .ok_or_else(|| laravel::Error::msg("Analytics service account is not configured"))?;
        let assertion = creds.assertion(&self.token_url)?;
        let response = client::post(&self.token_url)
            .timeout(self.timeout_secs.seconds())
            .form([
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", assertion.as_str()),
            ])
            .send()
            .await
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
        let response = response
            .ensure_successful()
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
        let body: Value = response
            .json()
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
        let token = body
            .get("access_token")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                laravel::Error::msg("Analytics token endpoint did not return an access_token")
            })?;
        let expires_in = body
            .get("expires_in")
            .and_then(|v| v.as_u64())
            .unwrap_or(3600)
            .clamp(60, 86_400);
        let expires_at = Instant::now() + Duration::from_secs(expires_in);
        {
            let mut guard = self.token.lock().unwrap();
            *guard = Some((token.to_string(), expires_at));
        }
        Ok(token.to_string())
    }

    fn cache_key(&self, body: &Value) -> String {
        format!(
            "{}\n{}\n{}",
            self.base_url.trim_end_matches('/'),
            self.property_id,
            serde_json::to_string(body).unwrap_or_default()
        )
    }

    fn cached_report(&self, key: &str) -> Option<Value> {
        if self.cache_ttl.is_zero() {
            return None;
        }
        self.cache.lock().unwrap().get(key)
    }

    fn store_report(&self, key: String, value: Value) {
        if self.cache_ttl.is_zero() {
            return;
        }
        self.cache
            .lock()
            .unwrap()
            .insert(key, value, self.cache_ttl);
    }

    async fn post_report(&self, endpoint: &str, body: Value) -> laravel::Result<Value> {
        let token = self.access_token().await?;
        let url = format!(
            "{}/properties/{}:{}",
            self.base_url.trim_end_matches('/'),
            self.property_id,
            endpoint
        );
        let response = client::post(url)
            .token(&token)
            .timeout(self.timeout_secs.seconds())
            .json(body)
            .send()
            .await
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
        let response = response
            .ensure_successful()
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
        response
            .json::<Value>()
            .map_err(|e| laravel::Error::msg(e.to_string()))
    }

    /// A standard `runReport` request, served from the report cache when
    /// the same query ran within the TTL.
    async fn run_report(&self, body: Value) -> laravel::Result<Value> {
        self.check_configured()?;
        let key = self.cache_key(&body);
        if let Some(cached) = self.cached_report(&key) {
            return Ok(cached);
        }
        let report = self.post_report("runReport", body).await?;
        self.store_report(key, report.clone());
        Ok(report)
    }

    /// A `runRealtimeReport` request. Realtime data is never cached:
    /// freshness matters more than saving a request.
    async fn run_realtime_report(&self, body: Value) -> laravel::Result<Value> {
        self.check_configured()?;
        self.post_report("runRealtimeReport", body).await
    }

    fn date_ranges(period: &AnalyticsPeriod) -> Value {
        json!([{ "startDate": period.start_date, "endDate": period.end_date }])
    }

    /// Visitors and page views per day in the period.
    pub async fn fetch_visitors_and_page_views(
        &self,
        period: &AnalyticsPeriod,
    ) -> laravel::Result<Vec<DailyVisitors>> {
        period.validate()?;
        let body = json!({
            "dateRanges": Self::date_ranges(period),
            "dimensions": [{ "name": "date" }],
            "metrics": [{ "name": "activeUsers" }, { "name": "screenPageViews" }],
        });
        let report = self.run_report(body).await?;
        Ok(parse_daily_visitors(&report))
    }

    /// Visitors and page views per day and page title in the period.
    pub async fn fetch_visitors_and_page_views_by_date(
        &self,
        period: &AnalyticsPeriod,
    ) -> laravel::Result<Vec<DailyPageVisitors>> {
        period.validate()?;
        let body = json!({
            "dateRanges": Self::date_ranges(period),
            "dimensions": [{ "name": "date" }, { "name": "pageTitle" }],
            "metrics": [{ "name": "activeUsers" }, { "name": "screenPageViews" }],
            "orderBys": [{ "dimension": { "dimensionName": "date" }, "desc": false }],
        });
        let report = self.run_report(body).await?;
        Ok(parse_daily_page_visitors(&report))
    }

    /// Total visitors and page views in the period, summed over the daily
    /// rows. Note daily active users are not additive: the same person
    /// visiting on two days counts twice here. Use
    /// `fetch_period_totals` for distinct users across the whole period.
    pub async fn fetch_total_visitors_and_page_views(
        &self,
        period: &AnalyticsPeriod,
    ) -> laravel::Result<(u64, u64)> {
        let daily = self.fetch_visitors_and_page_views(period).await?;
        Ok((
            daily.iter().map(|d| d.visitors).sum(),
            daily.iter().map(|d| d.page_views).sum(),
        ))
    }

    /// Distinct totals for the whole period in one row: active users
    /// counted once per person, and total page views. Unlike the summed
    /// daily rows, this does not double-count repeat visitors.
    pub async fn fetch_period_totals(
        &self,
        period: &AnalyticsPeriod,
    ) -> laravel::Result<(u64, u64)> {
        period.validate()?;
        let body = json!({
            "dateRanges": Self::date_ranges(period),
            "metrics": [{ "name": "activeUsers" }, { "name": "screenPageViews" }],
        });
        let report = self.run_report(body).await?;
        let rows = parse_daily_visitors(&report);
        Ok(rows
            .first()
            .map(|r| (r.visitors, r.page_views))
            .unwrap_or((0, 0)))
    }

    /// The most visited pages in the period, most views first.
    pub async fn fetch_most_visited_pages(
        &self,
        period: &AnalyticsPeriod,
        max_results: u32,
    ) -> laravel::Result<Vec<PageVisit>> {
        period.validate()?;
        let limit = max_results.clamp(1, MAX_REPORT_ROWS);
        let body = json!({
            "dateRanges": Self::date_ranges(period),
            "dimensions": [{ "name": "pagePath" }, { "name": "pageTitle" }],
            "metrics": [{ "name": "screenPageViews" }],
            "orderBys": [{ "metric": { "metricName": "screenPageViews" }, "desc": true }],
            "limit": limit.to_string(),
        });
        let report = self.run_report(body).await?;
        Ok(parse_page_visits(&report))
    }

    /// The top referrers in the period, most page views first.
    pub async fn fetch_top_referrers(
        &self,
        period: &AnalyticsPeriod,
        max_results: u32,
    ) -> laravel::Result<Vec<Referrer>> {
        period.validate()?;
        let limit = max_results.clamp(1, MAX_REPORT_ROWS);
        let body = json!({
            "dateRanges": Self::date_ranges(period),
            "dimensions": [{ "name": "pageReferrer" }],
            "metrics": [{ "name": "screenPageViews" }],
            "orderBys": [{ "metric": { "metricName": "screenPageViews" }, "desc": true }],
            "limit": limit.to_string(),
        });
        let report = self.run_report(body).await?;
        Ok(parse_referrers(&report))
    }

    /// The top browsers in the period, most page views first.
    pub async fn fetch_top_browsers(
        &self,
        period: &AnalyticsPeriod,
        max_results: u32,
    ) -> laravel::Result<Vec<Browser>> {
        period.validate()?;
        let limit = max_results.clamp(1, MAX_REPORT_ROWS);
        let body = json!({
            "dateRanges": Self::date_ranges(period),
            "dimensions": [{ "name": "browser" }],
            "metrics": [{ "name": "screenPageViews" }],
            "orderBys": [{ "metric": { "metricName": "screenPageViews" }, "desc": true }],
            "limit": limit.to_string(),
        });
        let report = self.run_report(body).await?;
        Ok(parse_browsers(&report))
    }

    /// The top countries in the period, most page views first.
    pub async fn fetch_top_countries(
        &self,
        period: &AnalyticsPeriod,
        max_results: u32,
    ) -> laravel::Result<Vec<Country>> {
        period.validate()?;
        let limit = max_results.clamp(1, MAX_REPORT_ROWS);
        let body = json!({
            "dateRanges": Self::date_ranges(period),
            "dimensions": [{ "name": "country" }],
            "metrics": [{ "name": "screenPageViews" }],
            "orderBys": [{ "metric": { "metricName": "screenPageViews" }, "desc": true }],
            "limit": limit.to_string(),
        });
        let report = self.run_report(body).await?;
        Ok(parse_countries(&report))
    }

    /// The top operating systems in the period, most page views first.
    pub async fn fetch_top_operating_systems(
        &self,
        period: &AnalyticsPeriod,
        max_results: u32,
    ) -> laravel::Result<Vec<OperatingSystem>> {
        period.validate()?;
        let limit = max_results.clamp(1, MAX_REPORT_ROWS);
        let body = json!({
            "dateRanges": Self::date_ranges(period),
            "dimensions": [{ "name": "operatingSystem" }],
            "metrics": [{ "name": "screenPageViews" }],
            "orderBys": [{ "metric": { "metricName": "screenPageViews" }, "desc": true }],
            "limit": limit.to_string(),
        });
        let report = self.run_report(body).await?;
        Ok(parse_operating_systems(&report))
    }

    /// New vs returning users in the period. Each row's `user_type` is
    /// `new`, `returning`, or a Google label such as `(not set)`.
    pub async fn fetch_user_types(
        &self,
        period: &AnalyticsPeriod,
    ) -> laravel::Result<Vec<UserType>> {
        period.validate()?;
        let body = json!({
            "dateRanges": Self::date_ranges(period),
            "dimensions": [{ "name": "newVsReturning" }],
            "metrics": [{ "name": "activeUsers" }],
            "orderBys": [{ "metric": { "metricName": "activeUsers" }, "desc": true }],
        });
        let report = self.run_report(body).await?;
        Ok(parse_user_types(&report))
    }

    /// Any other GA4 query: metrics and dimensions you name, with a row
    /// limit, offset, ordering, filters, and `keep_empty_rows`, in the
    /// shape of upstream's `Analytics::get()`. Rows are keyed by the
    /// metric and dimension names you asked for; integer metrics come
    /// back as counts, `date` as a `YYYY-MM-DD` date, the rest as text.
    /// A malformed integer metric in the response is an error, never a
    /// silent zero.
    pub async fn get(
        &self,
        period: &AnalyticsPeriod,
        query: &Query,
    ) -> laravel::Result<Vec<ReportRow>> {
        period.validate()?;
        query.validate()?;
        let limit = query.max_results.clamp(1, MAX_REPORT_ROWS);
        let mut body = json!({
            "dateRanges": Self::date_ranges(period),
            "metrics": query.metrics.iter().map(|m| json!({ "name": m })).collect::<Vec<_>>(),
            "dimensions": query.dimensions.iter().map(|d| json!({ "name": d })).collect::<Vec<_>>(),
            "limit": limit.to_string(),
            "offset": query.offset.to_string(),
            "keepEmptyRows": query.keep_empty_rows,
        });
        if !query.order_bys.is_empty() {
            body["orderBys"] = json!(query
                .order_bys
                .iter()
                .map(order_by_json)
                .collect::<Vec<_>>());
        }
        if let Some(filter) = &query.dimension_filter {
            body["dimensionFilter"] = filter.clone();
        }
        if let Some(filter) = &query.metric_filter {
            body["metricFilter"] = filter.clone();
        }
        let report = self.run_report(body).await?;
        parse_report_rows(&report, &query.dimensions, &query.metrics)
    }

    /// A realtime report for the last minutes: same query shape as
    /// `get()`, but against `runRealtimeReport`. Offsets and empty rows
    /// are not supported by the realtime endpoint and are rejected.
    /// Realtime responses are never cached.
    pub async fn get_realtime(
        &self,
        minutes: &MinuteRange,
        query: &Query,
    ) -> laravel::Result<Vec<ReportRow>> {
        query.validate()?;
        if query.offset != 0 {
            return Err(laravel::Error::msg(
                "Analytics realtime reports do not support an offset",
            ));
        }
        if query.keep_empty_rows {
            return Err(laravel::Error::msg(
                "Analytics realtime reports do not support keep_empty_rows",
            ));
        }
        let limit = query.max_results.clamp(1, MAX_REPORT_ROWS);
        let mut body = json!({
            "minuteRanges": [{ "startMinute": minutes.start_minute, "endMinute": minutes.end_minute }],
            "metrics": query.metrics.iter().map(|m| json!({ "name": m })).collect::<Vec<_>>(),
            "dimensions": query.dimensions.iter().map(|d| json!({ "name": d })).collect::<Vec<_>>(),
            "limit": limit.to_string(),
        });
        if !query.order_bys.is_empty() {
            body["orderBys"] = json!(query
                .order_bys
                .iter()
                .map(order_by_json)
                .collect::<Vec<_>>());
        }
        if let Some(filter) = &query.dimension_filter {
            body["dimensionFilter"] = filter.clone();
        }
        if let Some(filter) = &query.metric_filter {
            body["metricFilter"] = filter.clone();
        }
        let report = self.run_realtime_report(body).await?;
        parse_report_rows(&report, &query.dimensions, &query.metrics)
    }
}

fn order_by_json(order_by: &OrderBy) -> Value {
    match order_by.kind {
        OrderByKind::Metric => json!({
            "metric": { "metricName": order_by.name },
            "desc": order_by.desc,
        }),
        OrderByKind::Dimension => json!({
            "dimension": { "dimensionName": order_by.name },
            "desc": order_by.desc,
        }),
    }
}

/// GA4 reports dates as `YYYYMMDD`; present them as `YYYY-MM-DD`.
fn ga_date(value: &str) -> String {
    if value.len() == 8 && value.bytes().all(|b| b.is_ascii_digit()) {
        format!("{}-{}-{}", &value[0..4], &value[4..6], &value[6..8])
    } else {
        value.to_string()
    }
}

fn metric(row: &Value, index: usize) -> u64 {
    metric_raw(row, index).parse().unwrap_or(0)
}

fn metric_raw(row: &Value, index: usize) -> &str {
    row.get("metricValues")
        .and_then(|m| m.get(index))
        .and_then(|v| v.get("value"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
}

fn dimension(row: &Value, index: usize) -> String {
    row.get("dimensionValues")
        .and_then(|m| m.get(index))
        .and_then(|v| v.get("value"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn rows_of(report: &Value) -> &[Value] {
    report
        .get("rows")
        .and_then(|r| r.as_array())
        .map(|rows| rows.as_slice())
        .unwrap_or(&[])
}

/// Parse a `runReport` response with `date` + `activeUsers` +
/// `screenPageViews` into daily rows. A response with no dimensions
/// (period totals) parses the same way: one row, no date.
pub fn parse_daily_visitors(report: &Value) -> Vec<DailyVisitors> {
    rows_of(report)
        .iter()
        .map(|row| DailyVisitors {
            date: ga_date(&dimension(row, 0)),
            visitors: metric(row, 0),
            page_views: metric(row, 1),
        })
        .collect()
}

/// Parse a `runReport` response with `date` + `pageTitle` +
/// `activeUsers` + `screenPageViews` into daily per-title rows.
pub fn parse_daily_page_visitors(report: &Value) -> Vec<DailyPageVisitors> {
    rows_of(report)
        .iter()
        .map(|row| DailyPageVisitors {
            date: ga_date(&dimension(row, 0)),
            title: dimension(row, 1),
            visitors: metric(row, 0),
            page_views: metric(row, 1),
        })
        .collect()
}

/// Parse a `runReport` response with `pagePath` + `pageTitle` +
/// `screenPageViews` into page rows.
pub fn parse_page_visits(report: &Value) -> Vec<PageVisit> {
    rows_of(report)
        .iter()
        .map(|row| PageVisit {
            path: dimension(row, 0),
            title: dimension(row, 1),
            views: metric(row, 0),
        })
        .collect()
}

/// Parse a `runReport` response with `pageReferrer` + `screenPageViews`
/// into referrer rows.
pub fn parse_referrers(report: &Value) -> Vec<Referrer> {
    rows_of(report)
        .iter()
        .map(|row| Referrer {
            referrer: dimension(row, 0),
            views: metric(row, 0),
        })
        .collect()
}

/// Parse a `runReport` response with `browser` + `screenPageViews` into
/// browser rows.
pub fn parse_browsers(report: &Value) -> Vec<Browser> {
    rows_of(report)
        .iter()
        .map(|row| Browser {
            browser: dimension(row, 0),
            views: metric(row, 0),
        })
        .collect()
}

/// Parse a `runReport` response with `country` + `screenPageViews` into
/// country rows.
pub fn parse_countries(report: &Value) -> Vec<Country> {
    rows_of(report)
        .iter()
        .map(|row| Country {
            country: dimension(row, 0),
            views: metric(row, 0),
        })
        .collect()
}

/// Parse a `runReport` response with `operatingSystem` +
/// `screenPageViews` into operating system rows.
pub fn parse_operating_systems(report: &Value) -> Vec<OperatingSystem> {
    rows_of(report)
        .iter()
        .map(|row| OperatingSystem {
            operating_system: dimension(row, 0),
            views: metric(row, 0),
        })
        .collect()
}

/// Parse a `runReport` response with `newVsReturning` + `activeUsers`
/// into user type rows.
pub fn parse_user_types(report: &Value) -> Vec<UserType> {
    rows_of(report)
        .iter()
        .map(|row| UserType {
            user_type: dimension(row, 0),
            users: metric(row, 0),
        })
        .collect()
}

fn header_names(report: &Value, key: &str) -> Vec<String> {
    report
        .get(key)
        .and_then(|h| h.as_array())
        .map(|headers| {
            headers
                .iter()
                .filter_map(|h| h.get("name").and_then(|n| n.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Parse a custom `get()` / `get_realtime()` response into rows keyed by
/// column name. Column names come from the response headers when Google
/// sends them, falling back to the names the query asked for. Integer
/// metrics use the header's `TYPE_INTEGER`; a value that does not parse
/// as a count is an error.
pub fn parse_report_rows(
    report: &Value,
    dimensions: &[String],
    metrics: &[String],
) -> laravel::Result<Vec<ReportRow>> {
    let dim_names = {
        let names = header_names(report, "dimensionHeaders");
        if names.is_empty() {
            dimensions.to_vec()
        } else {
            names
        }
    };
    let metric_names = {
        let names = header_names(report, "metricHeaders");
        if names.is_empty() {
            metrics.to_vec()
        } else {
            names
        }
    };
    let metric_is_integer: Vec<bool> = report
        .get("metricHeaders")
        .and_then(|h| h.as_array())
        .map(|headers| {
            headers
                .iter()
                .map(|h| h.get("type").and_then(|t| t.as_str()) == Some("TYPE_INTEGER"))
                .collect()
        })
        .unwrap_or_else(|| vec![false; metric_names.len()]);
    let mut out = Vec::new();
    for row in rows_of(report) {
        let mut values = BTreeMap::new();
        for (index, name) in dim_names.iter().enumerate() {
            let raw = dimension(row, index);
            let value = if name == "date" {
                ReportValue::Date(ga_date(&raw))
            } else {
                ReportValue::Text(raw)
            };
            values.insert(name.clone(), value);
        }
        for (index, name) in metric_names.iter().enumerate() {
            let raw = metric_raw(row, index);
            let is_integer = metric_is_integer.get(index).copied().unwrap_or(false);
            let value = if is_integer {
                match raw.parse::<u64>() {
                    Ok(n) => ReportValue::Count(n),
                    Err(_) => {
                        return Err(laravel::Error::msg(format!(
                            "Analytics report returned a non-integer value for metric '{name}': '{raw}'"
                        )));
                    }
                }
            } else {
                ReportValue::Text(raw.to_string())
            };
            values.insert(name.clone(), value);
        }
        out.push(ReportRow::new(values));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn daily_report() -> Value {
        json!({
            "rows": [
                { "dimensionValues": [{ "value": "20261201" }],
                  "metricValues": [{ "value": "120" }, { "value": "340" }] },
                { "dimensionValues": [{ "value": "20261202" }],
                  "metricValues": [{ "value": "98" }, { "value": "210" }] },
            ],
            "rowCount": 2,
        })
    }

    #[test]
    fn parses_daily_visitors_and_reformats_dates() {
        let rows = parse_daily_visitors(&daily_report());
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0],
            DailyVisitors {
                date: "2026-12-01".into(),
                visitors: 120,
                page_views: 340
            }
        );
        assert_eq!(
            rows[1],
            DailyVisitors {
                date: "2026-12-02".into(),
                visitors: 98,
                page_views: 210
            }
        );
    }

    #[test]
    fn empty_report_parses_to_no_rows() {
        assert!(parse_daily_visitors(&json!({})).is_empty());
        assert!(parse_page_visits(&json!({ "rows": [] })).is_empty());
        assert!(parse_referrers(&json!({})).is_empty());
    }

    #[test]
    fn parses_page_visits_and_referrers() {
        let pages = parse_page_visits(&json!({ "rows": [
            { "dimensionValues": [{ "value": "/pricing" }, { "value": "Pricing" }],
              "metricValues": [{ "value": "512" }] },
        ]}));
        assert_eq!(
            pages,
            vec![PageVisit {
                path: "/pricing".into(),
                title: "Pricing".into(),
                views: 512
            }]
        );

        let referrers = parse_referrers(&json!({ "rows": [
            { "dimensionValues": [{ "value": "https://example.com/blog" }],
              "metricValues": [{ "value": "900" }] },
        ]}));
        assert_eq!(
            referrers,
            vec![Referrer {
                referrer: "https://example.com/blog".into(),
                views: 900
            }]
        );
    }

    #[test]
    fn parses_browsers_countries_systems_and_user_types() {
        let browsers = parse_browsers(&json!({ "rows": [
            { "dimensionValues": [{ "value": "Chrome" }],
              "metricValues": [{ "value": "700" }] },
        ]}));
        assert_eq!(
            browsers,
            vec![Browser {
                browser: "Chrome".into(),
                views: 700
            }]
        );

        let countries = parse_countries(&json!({ "rows": [
            { "dimensionValues": [{ "value": "Belgium" }],
              "metricValues": [{ "value": "300" }] },
        ]}));
        assert_eq!(
            countries,
            vec![Country {
                country: "Belgium".into(),
                views: 300
            }]
        );

        let systems = parse_operating_systems(&json!({ "rows": [
            { "dimensionValues": [{ "value": "macOS" }],
              "metricValues": [{ "value": "250" }] },
        ]}));
        assert_eq!(
            systems,
            vec![OperatingSystem {
                operating_system: "macOS".into(),
                views: 250
            }]
        );

        let types = parse_user_types(&json!({ "rows": [
            { "dimensionValues": [{ "value": "new" }],
              "metricValues": [{ "value": "80" }] },
            { "dimensionValues": [{ "value": "returning" }],
              "metricValues": [{ "value": "40" }] },
        ]}));
        assert_eq!(
            types,
            vec![
                UserType {
                    user_type: "new".into(),
                    users: 80
                },
                UserType {
                    user_type: "returning".into(),
                    users: 40
                },
            ]
        );
    }

    #[test]
    fn parses_daily_page_visitors() {
        let rows = parse_daily_page_visitors(&json!({ "rows": [
            { "dimensionValues": [{ "value": "20261201" }, { "value": "Pricing" }],
              "metricValues": [{ "value": "120" }, { "value": "340" }] },
        ]}));
        assert_eq!(
            rows,
            vec![DailyPageVisitors {
                date: "2026-12-01".into(),
                title: "Pricing".into(),
                visitors: 120,
                page_views: 340
            }]
        );
    }

    #[test]
    fn malformed_metrics_fall_back_to_zero_in_named_parsers() {
        let rows = parse_daily_visitors(&json!({ "rows": [
            { "dimensionValues": [{ "value": "20261201" }],
              "metricValues": [{ "value": "abc" }, { "value": "-5" }] },
        ]}));
        assert_eq!(rows[0].visitors, 0);
        assert_eq!(rows[0].page_views, 0);
    }

    #[test]
    fn generic_rows_use_header_types_and_reject_bad_integers() {
        let report = json!({
            "dimensionHeaders": [{ "name": "date" }, { "name": "country" }],
            "metricHeaders": [
                { "name": "activeUsers", "type": "TYPE_INTEGER" },
                { "name": "bounceRate", "type": "TYPE_FLOAT" },
            ],
            "rows": [
                { "dimensionValues": [{ "value": "20261201" }, { "value": "Belgium" }],
                  "metricValues": [{ "value": "120" }, { "value": "0.42" }] },
            ],
        });
        let rows = parse_report_rows(
            &report,
            &["date".into(), "country".into()],
            &["activeUsers".into(), "bounceRate".into()],
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].date("date"), Some("2026-12-01"));
        assert_eq!(rows[0].text("country"), Some("Belgium"));
        assert_eq!(rows[0].count("activeUsers"), Some(120));
        assert_eq!(rows[0].text("bounceRate"), Some("0.42"));

        let bad = json!({
            "metricHeaders": [{ "name": "activeUsers", "type": "TYPE_INTEGER" }],
            "rows": [
                { "dimensionValues": [], "metricValues": [{ "value": "many" }] },
            ],
        });
        assert!(parse_report_rows(&bad, &[], &["activeUsers".into()]).is_err());
    }

    #[test]
    fn generic_rows_fall_back_to_requested_names_without_headers() {
        let report = json!({ "rows": [
            { "dimensionValues": [{ "value": "Belgium" }],
              "metricValues": [{ "value": "300" }] },
        ]});
        let rows =
            parse_report_rows(&report, &["country".into()], &["screenPageViews".into()]).unwrap();
        assert_eq!(rows[0].text("country"), Some("Belgium"));
        // No header type info: the metric stays text, not a count.
        assert_eq!(rows[0].text("screenPageViews"), Some("300"));
        assert_eq!(rows[0].count("screenPageViews"), None);
    }

    #[test]
    fn ga_date_passes_through_non_ga_dates() {
        assert_eq!(ga_date("2026-12-01"), "2026-12-01");
        assert_eq!(ga_date("today"), "today");
        assert_eq!(ga_date("20261201"), "2026-12-01");
    }
}
