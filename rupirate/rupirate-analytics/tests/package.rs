use laravel::http::client;
use laravel::Application;
use rupirate_analytics::{
    Analytics, AnalyticsConfig, AnalyticsPeriod, AnalyticsServiceProvider, MinuteRange, OrderBy,
    Query, ServiceAccountCredentials,
};
use serde_json::json;

/// Test-only RSA key, generated for these tests. Never a real credential.
const TEST_PRIVATE_KEY: &str = "-----BEGIN PRIVATE KEY-----\nMIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQCmzHlnDJlNHEDz\nFwb42lqa92kk0flVBpqTED6lomeAPIUJgUA29F+cIA3gFd6AlmpZ7LB5cHRDPlSJ\nus3tFJpspgzmE66vJ0+UDmCmZfrDecC0HcIc7wRFDPoXYiMAsKJGfzopu08kZJym\nJTtkK1kyxIbwljqM5/GcgjmM0dYU0lttC0vX9ehjdpTUpynvDiqQCU9PDtI9yUt9\nt6O+V3O7ct+X5Ja+s9lgtgL/J5km12z/ojxWYtzHyTd08bVukCDmRVcDVHeXi9gX\nOoMbL0QqSZOCpT58JKeW0uECg0Oz7nX8lf+WAjG9XT8U14rUPxfaYx6TspudehEv\nTiyLs/9jAgMBAAECggEAK0g34IOmbBn+yJWbG4wdosS8pe9Okb+q8Kpwdy6TSPVr\nWDIP5bK39J1kvFcwa5Gce0Ut7fU+VgyghzTQJssH31WfVzyYQZ8jyTmJ3uPrlDnN\nxW9LZZKoOvrJErRGfPFYyo5NG3MdcEYjWAGlTbLp7ICOu3NgMhwl2AT6xg3VTYV1\nLO3SJvutMC3G/1PjwJJtwZ9NplbZy/TCoe4WuPU3wbzzzN+9K38esAVDbYLzuCRK\ngN0x8fjUwG2nAf3+HVUp/IYQkY44VArf/P6ecghjUPGEE6D9DUkIFiEgjUKxwDWL\nTwtDhzOeHtWAvWhfb+6lnmtDJyFZFrpApedTH+RJYQKBgQDSjUvplygvDoKWEk1/\n/IBT00/H/AaYaqyYpySWMW+kH/apL0KBjJqJTCze4FvbdXHenaGwMNeY5viPlyEP\nPkw2No5BSiII+YeDcVce1CVAtFFVGqiWVKU505UrfjWIP3JcvtxSVukbvqreSsEg\nyGEQE3i6HWL1q94ZO8CkfJf8SwKBgQDKzXUnWgkuyBFcpXbZ9hLoKxx4ozMYonNl\n385xuxcwS/Y+RO7imOj1SlZy/TDSY9731JBbQ/C+udm591SqtvmXvwnz+qr7e+rr\nfHOsSJ9LPvtUVkSaNerzTMghgT57nVIL3V/MdeAiNijbClG2XPG6JSMmjmOiz7+v\nVLVoZfJqSQKBgAR8+JJJI5UlNQln6HkC8+VViszThXx4QaebYH9HHH8eI07l7//8\n9Epa8lXp6GtcLIo3R/wOfnoG6mN9MDo39L3vGccwgls4nnfh0Z6ZnRWtAlLTF6bk\ntQTviq17qj52Q8TQWLf0nFF4FgJZC5bcTp1eHOOyvqpH+JsHGAspkL/TAoGBAKk7\nCafs2fzPtq045hS74ssaLof8p4bHCMTaHcuJ86+5s6ICo9UzBDKr9be+0B7AeC8W\nkd+Wsi51p9onKd/LEDwwjn2pj0SMA1y+XUhG0aZYyCF4W4bTt1uPlvFeiGVewjhk\nYqybMI1b5HvkAIvMw2ox00M5Tqtt8Oa+KSMU71UBAoGBAMz7l+vfgfH4dlOupJOQ\nR+0YNw/S7baDc/HjVR+bXFYaHgwGjKGc/OnsWGBVELiUNk/r+KZI1paZFQv/h2L0\ntfcvwEPNMlyf3nYxJo62dZtyADlP0fYp2p0eNn08ADX+Hb9IwRzUZBnCPBRCC6/D\nGnmON9ieRjGUNBVpBrxQkTix\n-----END PRIVATE KEY-----\n";

fn service_account_json() -> String {
    json!({
        "type": "service_account",
        "client_email": "analytics-test@example.iam.gserviceaccount.com",
        "private_key": TEST_PRIVATE_KEY,
        "token_uri": "https://oauth2.googleapis.com/token",
    })
    .to_string()
}

/// Minimal test application: testing env, GA4 credentials, and the
/// analytics provider.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("ANALYTICS_PROPERTY_ID", "123456789")
        .with_env("ANALYTICS_ACCESS_TOKEN", "test-token")
        .with_providers(|providers| {
            providers.add(AnalyticsServiceProvider);
        })
        .create()
}

fn ga4_fake() -> client::HttpFake {
    client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({
            "rows": [
                { "dimensionValues": [{ "value": "20261201" }],
                  "metricValues": [{ "value": "120" }, { "value": "340" }] },
                { "dimensionValues": [{ "value": "20261202" }],
                  "metricValues": [{ "value": "98" }, { "value": "210" }] },
            ],
        })),
    )
}

fn ga4_requests(http: &client::HttpFake) -> Vec<client::Request> {
    http.sent()
        .into_iter()
        .filter(|r| r.url().contains("analyticsdata.googleapis.com"))
        .collect()
}

#[laravel::test(app = create)]
async fn fetch_visitors_and_page_views_via_fake(app: Application) {
    let _http = ga4_fake();

    let analytics = app.resolve::<Analytics>().await;
    let rows = analytics
        .fetch_visitors_and_page_views(&AnalyticsPeriod::days(7))
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].date, "2026-12-01");
    assert_eq!(rows[0].visitors, 120);
    assert_eq!(rows[0].page_views, 340);

    let (visitors, page_views) = analytics
        .fetch_total_visitors_and_page_views(&AnalyticsPeriod::days(7))
        .await
        .unwrap();
    assert_eq!((visitors, page_views), (218, 550));
}

#[laravel::test(app = create)]
async fn fetch_pages_and_referrers_via_fake(app: Application) {
    let _http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({
            "rows": [
                { "dimensionValues": [{ "value": "/pricing" }, { "value": "Pricing" }],
                  "metricValues": [{ "value": "512" }] },
            ],
        })),
    );

    let analytics = app.resolve::<Analytics>().await;
    let pages = analytics
        .fetch_most_visited_pages(&AnalyticsPeriod::month(), 10)
        .await
        .unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].path, "/pricing");
    assert_eq!(pages[0].views, 512);
}

#[laravel::test(app = create)]
async fn fetch_referrers_via_fake(app: Application) {
    let _http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({
            "rows": [
                { "dimensionValues": [{ "value": "https://example.com/blog" }],
                  "metricValues": [{ "value": "900" }] },
                { "dimensionValues": [{ "value": "https://news.example.org/" }],
                  "metricValues": [{ "value": "120" }] },
            ],
        })),
    );

    let analytics = app.resolve::<Analytics>().await;
    let referrers = analytics
        .fetch_top_referrers(&AnalyticsPeriod::days(30), 10)
        .await
        .unwrap();
    assert_eq!(referrers.len(), 2);
    assert_eq!(referrers[0].referrer, "https://example.com/blog");
    assert_eq!(referrers[0].views, 900);
}

#[laravel::test(app = create)]
async fn fetch_browsers_countries_systems_and_user_types_via_fake(app: Application) {
    let _http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({
            "rows": [
                { "dimensionValues": [{ "value": "Chrome" }],
                  "metricValues": [{ "value": "700" }] },
            ],
        })),
    );

    let analytics = app.resolve::<Analytics>().await;
    let period = AnalyticsPeriod::days(7);
    let browsers = analytics.fetch_top_browsers(&period, 10).await.unwrap();
    assert_eq!(browsers[0].browser, "Chrome");
    assert_eq!(browsers[0].views, 700);

    // The same fake rows parse as countries, systems, and user types.
    let countries = analytics.fetch_top_countries(&period, 10).await.unwrap();
    assert_eq!(countries[0].country, "Chrome");
    let systems = analytics
        .fetch_top_operating_systems(&period, 10)
        .await
        .unwrap();
    assert_eq!(systems[0].operating_system, "Chrome");
    let types = analytics.fetch_user_types(&period).await.unwrap();
    assert_eq!(types[0].user_type, "Chrome");
    assert_eq!(types[0].users, 700);
}

#[laravel::test(app = create)]
async fn fetch_visitors_by_date_and_period_totals_via_fake(app: Application) {
    let _http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({
            "rows": [
                { "dimensionValues": [{ "value": "20261201" }, { "value": "Pricing" }],
                  "metricValues": [{ "value": "120" }, { "value": "340" }] },
                { "dimensionValues": [{ "value": "20261202" }, { "value": "Home" }],
                  "metricValues": [{ "value": "98" }, { "value": "210" }] },
            ],
        })),
    );

    let analytics = app.resolve::<Analytics>().await;
    let rows = analytics
        .fetch_visitors_and_page_views_by_date(&AnalyticsPeriod::days(7))
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].date, "2026-12-01");
    assert_eq!(rows[0].title, "Pricing");
    assert_eq!(rows[0].visitors, 120);

    // Period totals read the first row's metrics (no date dimension).
    let (users, views) = analytics
        .fetch_period_totals(&AnalyticsPeriod::days(7))
        .await
        .unwrap();
    assert_eq!((users, views), (120, 340));
}

#[laravel::test(app = create)]
async fn generic_get_with_filter_and_order_via_fake(app: Application) {
    let http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({
            "dimensionHeaders": [{ "name": "country" }],
            "metricHeaders": [{ "name": "activeUsers", "type": "TYPE_INTEGER" }],
            "rows": [
                { "dimensionValues": [{ "value": "Belgium" }],
                  "metricValues": [{ "value": "42" }] },
            ],
        })),
    );

    let analytics = app.resolve::<Analytics>().await;
    let query = Query::new(["activeUsers"], ["country"])
        .max_results(100)
        .offset(20)
        .order_by(OrderBy::metric("activeUsers", true))
        .dimension_filter(json!({
            "filter": {"fieldName": "country", "stringFilter": {"matchType": "EXACT", "value": "Belgium"}}
        }))
        .keep_empty_rows(true);
    let rows = analytics
        .get(&AnalyticsPeriod::days(7), &query)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].text("country"), Some("Belgium"));
    assert_eq!(rows[0].count("activeUsers"), Some(42));

    let sent = ga4_requests(&http);
    assert_eq!(sent.len(), 1);
    let body = sent[0].data();
    assert_eq!(body["limit"], "100");
    assert_eq!(body["offset"], "20");
    assert_eq!(body["keepEmptyRows"], true);
    assert_eq!(body["dimensionFilter"]["filter"]["fieldName"], "country");
    assert_eq!(body["orderBys"][0]["metric"]["metricName"], "activeUsers");
    assert_eq!(body["orderBys"][0]["desc"], true);
}

#[laravel::test(app = create)]
async fn realtime_report_via_fake(app: Application) {
    let http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({
            "dimensionHeaders": [{ "name": "country" }],
            "metricHeaders": [{ "name": "activeUsers", "type": "TYPE_INTEGER" }],
            "rows": [
                { "dimensionValues": [{ "value": "Belgium" }],
                  "metricValues": [{ "value": "7" }] },
            ],
        })),
    );

    let analytics = app.resolve::<Analytics>().await;
    let rows = analytics
        .get_realtime(
            &MinuteRange::create(29, 0).unwrap(),
            &Query::new(["activeUsers"], ["country"]),
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].count("activeUsers"), Some(7));

    let sent = ga4_requests(&http);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].url().contains("runRealtimeReport"));
    assert_eq!(sent[0].data()["minuteRanges"][0]["startMinute"], 29);
    assert_eq!(sent[0].data()["minuteRanges"][0]["endMinute"], 0);
}

#[laravel::test(app = create)]
async fn realtime_rejects_offset_and_empty_rows_without_a_request(app: Application) {
    let http = ga4_fake();
    let analytics = app.resolve::<Analytics>().await;
    let err = analytics
        .get_realtime(
            &MinuteRange::create(29, 0).unwrap(),
            &Query::new(["activeUsers"], ["country"]).offset(5),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("offset"));
    let err = analytics
        .get_realtime(
            &MinuteRange::create(29, 0).unwrap(),
            &Query::new(["activeUsers"], ["country"]).keep_empty_rows(true),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("keep_empty_rows"));
    assert!(ga4_requests(&http).is_empty());
}

#[laravel::test(app = create)]
async fn identical_reports_are_cached_and_cache_can_be_disabled(app: Application) {
    let _app = app;
    let http = ga4_fake();
    let analytics = Analytics::new(
        "123456789",
        "test-token",
        "https://analyticsdata.googleapis.com/v1beta",
    );
    let period = AnalyticsPeriod::days(7);
    analytics
        .fetch_visitors_and_page_views(&period)
        .await
        .unwrap();
    analytics
        .fetch_visitors_and_page_views(&period)
        .await
        .unwrap();
    assert_eq!(ga4_requests(&http).len(), 1);

    // A different period is a different cache key.
    analytics
        .fetch_visitors_and_page_views(&AnalyticsPeriod::days(30))
        .await
        .unwrap();
    assert_eq!(ga4_requests(&http).len(), 2);
}

#[laravel::test(app = create)]
async fn disabled_cache_sends_every_request(app: Application) {
    let _app = app;
    let http = ga4_fake();
    let nocache = Analytics::new(
        "123456789",
        "test-token",
        "https://analyticsdata.googleapis.com/v1beta",
    )
    .with_cache_ttl_secs(0);
    let period = AnalyticsPeriod::days(7);
    nocache
        .fetch_visitors_and_page_views(&period)
        .await
        .unwrap();
    nocache
        .fetch_visitors_and_page_views(&period)
        .await
        .unwrap();
    assert_eq!(ga4_requests(&http).len(), 2);
}

#[laravel::test(app = create)]
async fn max_results_is_clamped_to_the_api_cap(app: Application) {
    let http = ga4_fake();
    let analytics = app.resolve::<Analytics>().await;
    let period = AnalyticsPeriod::days(7);
    analytics
        .fetch_most_visited_pages(&period, 0)
        .await
        .unwrap();
    analytics
        .fetch_most_visited_pages(&period, 99_999)
        .await
        .unwrap();
    let sent = ga4_requests(&http);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].data()["limit"], "1");
    assert_eq!(sent[1].data()["limit"], "10000");
}

#[laravel::test(app = create)]
async fn service_account_token_is_fetched_once_and_reused(app: Application) {
    let _app = app;
    let http = client::fake()
        .with(
            "token.test/*",
            client::response().json(json!({
                "access_token": "sa-token-123",
                "expires_in": 3600,
                "token_type": "Bearer",
            })),
        )
        .with(
            "analyticsdata.googleapis.com/*",
            client::response().json(json!({
                "rows": [
                    { "dimensionValues": [{ "value": "20261201" }],
                      "metricValues": [{ "value": "5" }, { "value": "9" }] },
                ],
            })),
        );
    let creds = ServiceAccountCredentials::from_json_str(&service_account_json()).unwrap();
    let analytics = Analytics::new(
        "123456789",
        "",
        "https://analyticsdata.googleapis.com/v1beta",
    )
    .with_service_account(creds)
    .with_token_url("https://token.test/token");
    let period = AnalyticsPeriod::days(7);
    let rows = analytics
        .fetch_visitors_and_page_views(&period)
        .await
        .unwrap();
    assert_eq!(rows[0].visitors, 5);
    // A second, different query reuses the cached token.
    analytics.fetch_top_browsers(&period, 10).await.unwrap();

    let token_requests: Vec<_> = http
        .sent()
        .into_iter()
        .filter(|r| r.url().contains("token.test"))
        .collect();
    assert_eq!(token_requests.len(), 1);
    // The token exchange posts a JWT-bearer grant, not the raw key.
    let body = String::from_utf8_lossy(token_requests[0].body());
    assert!(body.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer"));
    assert!(body.contains("assertion="));
    assert!(!body.contains("PRIVATE KEY"));

    // The GA4 request carries the exchanged token, not a static one.
    let recorded = http.recorded();
    let ga4 = recorded
        .iter()
        .find(|(r, _)| r.url().contains("analyticsdata.googleapis.com"))
        .unwrap();
    assert_eq!(ga4.0.header("authorization"), Some("Bearer sa-token-123"));
}

#[laravel::test(app = create)]
async fn service_account_wins_over_a_static_token(app: Application) {
    let _app = app;
    let http = client::fake()
        .with(
            "token.test/*",
            client::response().json(json!({
                "access_token": "sa-token-123",
                "expires_in": 3600,
                "token_type": "Bearer",
            })),
        )
        .with(
            "analyticsdata.googleapis.com/*",
            client::response().json(json!({ "rows": [] })),
        );
    let creds = ServiceAccountCredentials::from_json_str(&service_account_json()).unwrap();
    let analytics = Analytics::new(
        "123456789",
        "static-token",
        "https://analyticsdata.googleapis.com/v1beta",
    )
    .with_service_account(creds)
    .with_token_url("https://token.test/token");
    analytics
        .fetch_visitors_and_page_views(&AnalyticsPeriod::days(7))
        .await
        .unwrap();
    assert_eq!(
        http.sent()
            .iter()
            .filter(|r| r.url().contains("token.test"))
            .count(),
        1
    );
}

#[laravel::test(app = create)]
async fn service_account_from_config_inline_and_from_file(app: Application) {
    let _app = app;
    let config = AnalyticsConfig {
        property_id: "123456789".into(),
        access_token: "".into(),
        base_url: "https://analyticsdata.googleapis.com/v1beta".into(),
        service_account_credentials_json: service_account_json(),
        token_url: "".into(),
        cache_ttl_secs: 86400,
        timeout_secs: 30,
    };
    let analytics = Analytics::from_config(&config).unwrap();
    // Inline JSON carries its own token_uri.
    let _ = analytics;

    // From a file path.
    let path = std::env::temp_dir().join("rupirate-analytics-test-sa.json");
    std::fs::write(&path, service_account_json()).unwrap();
    let mut file_config = config.clone();
    file_config.service_account_credentials_json = path.to_string_lossy().to_string();
    assert!(Analytics::from_config(&file_config).is_ok());
    std::fs::remove_file(&path).unwrap();

    // Missing file, bad JSON, and missing fields all fail at config time.
    let mut bad = config.clone();
    bad.service_account_credentials_json = "/no/such/sa.json".into();
    assert!(Analytics::from_config(&bad).is_err());
    bad.service_account_credentials_json = "not json".into();
    assert!(Analytics::from_config(&bad).is_err());
    bad.service_account_credentials_json =
        r#"{"client_email": "a@b.c", "private_key": "not a pem key"}"#.into();
    match Analytics::from_config(&bad) {
        Ok(_) => panic!("bad private key was accepted"),
        Err(e) => assert!(!e.to_string().contains("not a pem key")),
    }
}

#[laravel::test(app = create)]
async fn token_endpoint_failures_surface_without_leaking(app: Application) {
    let _app = app;
    let _http = client::fake()
        .with(
            "token.test/*",
            client::response().status(500).json(json!({
                "error": "internal",
            })),
        )
        .with(
            "analyticsdata.googleapis.com/*",
            client::response().json(json!({ "rows": [] })),
        );
    let creds = ServiceAccountCredentials::from_json_str(&service_account_json()).unwrap();
    let analytics = Analytics::new(
        "123456789",
        "",
        "https://analyticsdata.googleapis.com/v1beta",
    )
    .with_service_account(creds)
    .with_token_url("https://token.test/token");
    let err = analytics
        .fetch_visitors_and_page_views(&AnalyticsPeriod::days(7))
        .await
        .unwrap_err();
    assert!(!err.to_string().contains("PRIVATE KEY"));
    assert!(!err.to_string().contains("MIIEvg"));
}

#[laravel::test(app = create)]
async fn ga4_error_status_is_an_error_not_empty_rows(app: Application) {
    let _http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().status(403).json(json!({
            "error": { "code": 403, "message": "The caller does not have permission", "status": "PERMISSION_DENIED" },
        })),
    );
    let analytics = app.resolve::<Analytics>().await;
    let err = analytics
        .fetch_visitors_and_page_views(&AnalyticsPeriod::days(7))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("403"));
    // The access token never appears in an error message.
    assert!(!err.to_string().contains("test-token"));
}

#[laravel::test(app = create)]
async fn unconfigured_analytics_errors(_app: Application) {
    let analytics = Analytics::new("", "", "https://analyticsdata.googleapis.com/v1beta");
    let err = analytics
        .fetch_visitors_and_page_views(&AnalyticsPeriod::week())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not configured"));
}

#[laravel::test(app = create)]
async fn non_numeric_property_id_is_rejected(_app: Application) {
    let analytics = Analytics::new(
        "../evil",
        "token",
        "https://analyticsdata.googleapis.com/v1beta",
    );
    let err = analytics
        .fetch_visitors_and_page_views(&AnalyticsPeriod::week())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("must be numeric"));
}

#[laravel::test(app = create)]
async fn extreme_timeouts_and_ttls_do_not_panic(app: Application) {
    let _app = app;
    let _http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({ "rows": [] })),
    );
    // Hostile values must clamp, never overflow the expiry arithmetic.
    let analytics = Analytics::new(
        "123456789",
        "test-token",
        "https://analyticsdata.googleapis.com/v1beta",
    )
    .with_cache_ttl_secs(u64::MAX)
    .with_timeout_secs(u64::MAX);
    analytics
        .fetch_visitors_and_page_views(&AnalyticsPeriod::days(7))
        .await
        .unwrap();
}

#[laravel::test(app = create)]
async fn reversed_period_fails_before_any_request(app: Application) {
    let http = ga4_fake();
    let analytics = app.resolve::<Analytics>().await;
    let period = AnalyticsPeriod::new("2026-12-07", "2026-12-01");
    let err = analytics
        .fetch_visitors_and_page_views(&period)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("start date"));
    assert!(ga4_requests(&http).is_empty());
}
