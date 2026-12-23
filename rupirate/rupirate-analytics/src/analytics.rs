//! The analytics service: Google Analytics 4 Data API reporting.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use laravel::http::client;
use laravel::time::ToSpan;
use serde_json::{json, Value};

use crate::config::AnalyticsConfig;
use crate::period::AnalyticsPeriod;
use crate::query::{MinuteRange, OrderBy, OrderByKind, Query, ReportRow};
use crate::reports::{
    parse_browsers, parse_countries, parse_daily_page_visitors, parse_daily_visitors,
    parse_operating_systems, parse_page_visits, parse_referrers, parse_report_rows,
    parse_user_types,
};
pub use crate::reports::{
    Browser, Country, DailyPageVisitors, DailyVisitors, OperatingSystem, PageVisit, Referrer,
    UserType,
};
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
/// Largest GA4 or token response accepted. A 10,000-row report is a
/// few megabytes; anything past this is not a report. Enforced
/// while streaming, so it caps the download itself.
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Send a request and read the body with the size cap enforced
/// as bytes arrive (the non-streaming client buffers unbounded),
/// and no protocol-level retry. Returns status and body.
async fn send_capped(
    request: client::PendingRequest,
    what: &str,
) -> laravel::Result<(u16, Vec<u8>)> {
    use laravel::stream::StreamExt as _;
    let response = request
        .configure_transport(|transport| {
            transport
                .redirect(client::reqwest::redirect::Policy::none())
                .retry(client::reqwest::retry::never())
        })
        .stream()
        .await
        .map_err(|e| Analytics::http_error(what, e))?;
    let status = response.status().as_u16();
    let mut body: Vec<u8> = Vec::new();
    let mut chunks = response.chunks();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|e| Analytics::http_error(what, e))?;
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(laravel::Error::msg(format!(
                "{what} response is larger than 16 MiB"
            )));
        }
        body.extend_from_slice(&chunk);
    }
    Ok((status, body))
}

/// Distinct totals for a whole period: active users counted once per
/// person, and total page views. The typed form of
/// `fetch_period_totals`' tuple.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PeriodTotals {
    pub visitors: u64,
    pub page_views: u64,
}

/// Builds an [`Analytics`] service with named settings instead of
/// `Analytics::new`'s three positional strings, which are easy to swap
/// by accident. `build` validates the endpoints before any request.
#[derive(Default)]
pub struct AnalyticsBuilder {
    property_id: String,
    access_token: String,
    base_url: Option<String>,
    token_url: Option<String>,
    service_account: Option<ServiceAccountCredentials>,
    cache_ttl_secs: Option<u64>,
    timeout_secs: Option<u64>,
}

impl AnalyticsBuilder {
    pub fn property_id(mut self, property_id: impl Into<String>) -> Self {
        self.property_id = property_id.into();
        self
    }

    /// A static OAuth access token. Ignored when a service account is
    /// set, which wins.
    pub fn access_token(mut self, access_token: impl Into<String>) -> Self {
        self.access_token = access_token.into();
        self
    }

    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = Some(base_url.into());
        self
    }

    pub fn token_url(mut self, token_url: impl Into<String>) -> Self {
        self.token_url = Some(token_url.into());
        self
    }

    pub fn service_account(mut self, creds: ServiceAccountCredentials) -> Self {
        self.service_account = Some(creds);
        self
    }

    pub fn cache_ttl_secs(mut self, secs: u64) -> Self {
        self.cache_ttl_secs = Some(secs);
        self
    }

    pub fn timeout_secs(mut self, secs: u64) -> Self {
        self.timeout_secs = Some(secs);
        self
    }

    pub fn build(self) -> laravel::Result<Analytics> {
        let mut analytics = Analytics::new(
            self.property_id,
            self.access_token,
            self.base_url
                .unwrap_or_else(|| "https://analyticsdata.googleapis.com/v1beta".to_string()),
        );
        if let Some(creds) = self.service_account {
            analytics = analytics.with_service_account(creds);
        }
        if let Some(token_url) = self.token_url {
            analytics = analytics.with_token_url(token_url);
        }
        if let Some(secs) = self.cache_ttl_secs {
            analytics = analytics.with_cache_ttl_secs(secs);
        }
        if let Some(secs) = self.timeout_secs {
            analytics = analytics.with_timeout_secs(secs);
        }
        analytics.check_configured()?;
        Ok(analytics)
    }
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

    /// Start building a service with named settings. Prefer this over
    /// `new` when setting more than the basics.
    pub fn builder() -> AnalyticsBuilder {
        AnalyticsBuilder::default()
    }

    /// The GA4 property this service reports on.
    pub fn property_id(&self) -> &str {
        &self.property_id
    }

    /// Point the service at another GA4 property, in the shape of
    /// upstream's `setPropertyId`. The report cache is cleared, so no
    /// row from the old property can be served for the new one.
    pub fn set_property_id(&mut self, property_id: impl Into<String>) -> laravel::Result<()> {
        let property_id = property_id.into();
        if property_id.is_empty() || !property_id.chars().all(|c| c.is_ascii_digit()) {
            return Err(laravel::Error::msg("Analytics property id must be numeric"));
        }
        self.property_id = property_id;
        self.clear_cache();
        Ok(())
    }

    /// Drop every cached report response.
    pub fn clear_cache(&self) {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.entries.clear();
        cache.order.clear();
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
                // Regular files only (a FIFO would block the boot),
                // read with a hard cap instead of trusting metadata:
                // the file can grow between a size check and a read.
                use std::io::Read as _;
                let metadata = std::fs::metadata(sa_raw).map_err(|e| {
                    laravel::Error::msg(format!(
                        "Analytics could not read service account credentials file '{sa_raw}': {e}"
                    ))
                })?;
                if !metadata.is_file() {
                    return Err(laravel::Error::msg(
                        "Analytics service account credentials path is not a regular file",
                    ));
                }
                let file = std::fs::File::open(sa_raw).map_err(|e| {
                    laravel::Error::msg(format!(
                        "Analytics could not read service account credentials file '{sa_raw}': {e}"
                    ))
                })?;
                let mut text = String::new();
                file.take(crate::service_account::MAX_CREDENTIALS_BYTES as u64 + 1)
                    .read_to_string(&mut text)
                    .map_err(|e| {
                        laravel::Error::msg(format!(
                            "Analytics could not read service account credentials file '{sa_raw}': {e}"
                        ))
                    })?;
                if text.len() > crate::service_account::MAX_CREDENTIALS_BYTES {
                    return Err(laravel::Error::msg(
                        "Analytics service account credentials file is larger than 1 MiB",
                    ));
                }
                text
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
        crate::endpoint::validate_endpoint_url(&self.base_url, "Analytics base URL")?;
        if self.service_account.is_some() {
            crate::endpoint::validate_endpoint_url(&self.token_url, "Analytics token URL")?;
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
            let guard = self.token.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((token, expires_at)) = guard.as_ref() {
                if Instant::now() < *expires_at {
                    return Ok(token.clone());
                }
            }
        }
        let creds = self
            .service_account
            .as_ref()
            .ok_or_else(|| laravel::Error::msg("Analytics service account is not configured"))?;
        let assertion = creds.assertion(&self.token_url)?;
        let (status, body) = send_capped(
            client::post(&self.token_url)
                .redact_url()
                .timeout(self.timeout_secs.seconds())
                .form([
                    ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                    ("assertion", assertion.as_str()),
                ]),
            "Analytics token request",
        )
        .await?;
        if !(200..300).contains(&status) {
            return Err(laravel::Error::msg(format!(
                "Analytics token request failed with HTTP {status}"
            )));
        }
        let body: Value = serde_json::from_slice(&body)
            .map_err(|_| laravel::Error::msg("Analytics token endpoint did not return JSON"))?;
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
        // Refresh before expiry, but never so early that a short-lived
        // token is stale the moment it arrives (which would exchange
        // on every report).
        let lifetime = Duration::from_secs(expires_in);
        let skew = TOKEN_REFRESH_SKEW.min(lifetime / 2);
        let expires_at = Instant::now() + lifetime - skew;
        {
            let mut guard = self.token.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some((token.to_string(), expires_at));
        }
        Ok(token.to_string())
    }

    /// Turn a framework HTTP error into a package error that carries no
    /// response body and no URL. The framework's status error embeds a
    /// summary of the body, and a hostile or misconfigured endpoint
    /// could echo the bearer token or the signed assertion back in
    /// that body, straight into the caller's logs.
    fn http_error(what: &str, error: client::Error) -> laravel::Error {
        if let Some(response) = error.response() {
            return laravel::Error::msg(format!(
                "{what} failed with HTTP {}",
                response.status().as_u16()
            ));
        }
        if error.is_timeout() {
            return laravel::Error::msg(format!("{what} timed out"));
        }
        laravel::Error::msg(format!("{what} could not be completed"))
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
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
    }

    fn store_report(&self, key: String, value: Value) {
        if self.cache_ttl.is_zero() {
            return;
        }
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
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
        let (status, body) = send_capped(
            client::post(url)
                .redact_url()
                .token(&token)
                .timeout(self.timeout_secs.seconds())
                .json(body),
            "Analytics report request",
        )
        .await?;
        if !(200..300).contains(&status) {
            return Err(laravel::Error::msg(format!(
                "Analytics report request failed with HTTP {status}"
            )));
        }
        serde_json::from_slice::<Value>(&body)
            .map_err(|_| laravel::Error::msg("Analytics report response is not JSON"))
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
            daily
                .iter()
                .fold(0u64, |total, d| total.saturating_add(d.visitors)),
            daily
                .iter()
                .fold(0u64, |total, d| total.saturating_add(d.page_views)),
        ))
    }

    /// Distinct totals for the whole period in one row: active users
    /// counted once per person, and total page views. Unlike the summed
    /// daily rows, this does not double-count repeat visitors.
    pub async fn fetch_period_totals(
        &self,
        period: &AnalyticsPeriod,
    ) -> laravel::Result<(u64, u64)> {
        let totals = self.fetch_totals(period).await?;
        Ok((totals.visitors, totals.page_views))
    }

    /// [`fetch_period_totals`](Self::fetch_period_totals) as a typed
    /// [`PeriodTotals`] instead of a tuple.
    pub async fn fetch_totals(&self, period: &AnalyticsPeriod) -> laravel::Result<PeriodTotals> {
        period.validate()?;
        let body = json!({
            "dateRanges": Self::date_ranges(period),
            "metrics": [{ "name": "activeUsers" }, { "name": "screenPageViews" }],
        });
        let report = self.run_report(body).await?;
        let rows = parse_daily_visitors(&report);
        Ok(rows
            .first()
            .map(|r| PeriodTotals {
                visitors: r.visitors,
                page_views: r.page_views,
            })
            .unwrap_or(PeriodTotals {
                visitors: 0,
                page_views: 0,
            }))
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
        minutes.validate()?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_validates_endpoints_and_property() {
        assert!(Analytics::builder()
            .property_id("123456789")
            .access_token("token")
            .build()
            .is_ok());
        // Plaintext remote base URL would carry the bearer token in
        // the clear.
        assert!(Analytics::builder()
            .property_id("123456789")
            .access_token("token")
            .base_url("http://example.com/v1beta")
            .build()
            .is_err());
        assert!(Analytics::builder()
            .property_id("123456789")
            .access_token("token")
            .base_url("http://127.0.0.1:8080/v1beta")
            .build()
            .is_ok());
        assert!(Analytics::builder()
            .property_id("123/../admin")
            .access_token("token")
            .build()
            .is_err());
    }

    #[test]
    fn set_property_id_validates_and_clears_cache() {
        let mut analytics = Analytics::new("111", "token", "https://example.com/v1beta");
        analytics.store_report("k".into(), json!({ "rows": [] }));
        assert!(analytics.cached_report("k").is_some());
        analytics.set_property_id("222").unwrap();
        assert_eq!(analytics.property_id(), "222");
        assert!(analytics.cached_report("k").is_none());
        assert!(analytics.set_property_id("").is_err());
        assert!(analytics.set_property_id("22a").is_err());
        assert_eq!(analytics.property_id(), "222");
    }

    #[test]
    fn poisoned_cache_lock_recovers_instead_of_panicking() {
        let analytics = Analytics::new("111", "token", "https://example.com/v1beta");
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = analytics.cache.lock().unwrap();
            panic!("poison the lock");
        }));
        analytics.clear_cache();
        assert!(analytics.cached_report("k").is_none());
    }
}
