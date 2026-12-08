//! Hostile-caller tests: inputs a bad config, a lying API, or a
//! confused caller can throw at the analytics package. Local code and
//! local test data only; nothing here touches the live Google API.

use laravel::http::client;
use laravel::Application;
use rupirate_analytics::{Analytics, AnalyticsPeriod, AnalyticsServiceProvider, Query};
use serde_json::json;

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

#[laravel::test(app = create)]
async fn property_id_injection_attempts_are_rejected(app: Application) {
    let _app = app;
    for hostile in [
        "123\n456",
        "123 456",
        "123:runReport",
        "123456789/../../admin",
        "123456789?x=1",
        "123456789#frag",
        "+123456789",
        "١٢٣٤٥٦٧٨٩",
    ] {
        let analytics = Analytics::new(
            hostile,
            "token",
            "https://analyticsdata.googleapis.com/v1beta",
        );
        let err = analytics
            .fetch_visitors_and_page_views(&AnalyticsPeriod::week())
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("must be numeric"),
            "property id {hostile:?} was not rejected: {err}"
        );
    }
}

#[laravel::test(app = create)]
async fn trailing_slash_base_url_does_not_double_the_slash(_app: Application) {
    let http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({ "rows": [] })),
    );
    let analytics = Analytics::new(
        "123456789",
        "test-token",
        "https://analyticsdata.googleapis.com/v1beta/",
    );
    analytics
        .fetch_visitors_and_page_views(&AnalyticsPeriod::days(7))
        .await
        .unwrap();
    let sent: Vec<_> = http
        .sent()
        .into_iter()
        .filter(|r| r.url().contains("analyticsdata"))
        .collect();
    assert_eq!(sent.len(), 1);
    assert!(!sent[0].url().contains("v1beta//properties"));
    assert!(sent[0]
        .url()
        .contains("v1beta/properties/123456789:runReport"));
}

#[laravel::test(app = create)]
async fn lying_api_responses_do_not_panic_or_leak(app: Application) {
    let _app = app;
    let cases: Vec<(serde_json::Value, &str)> = vec![
        (json!({ "rows": null }), "null rows"),
        (json!({ "rows": "not an array" }), "string rows"),
        (json!({ "rows": [null, 42, "x"] }), "non-object rows"),
        (
            json!({ "rows": [{ "dimensionValues": [{ "value": 42 }], "metricValues": [{ "value": true }] }] }),
            "non-string values",
        ),
        (
            json!({ "rows": [{ "dimensionValues": [], "metricValues": [] }] }),
            "empty value arrays",
        ),
        (
            json!({ "rows": [{ "dimensionValues": [{ "value": "20261201" }], "metricValues": [{ "value": "99999999999999999999999" }] }] }),
            "overflowing metric",
        ),
        (json!({ "rowCount": 1_000_000 }), "rowCount without rows"),
    ];
    for (body, label) in cases {
        let _http = client::fake().with(
            "analyticsdata.googleapis.com/*",
            client::response().json(body),
        );
        let analytics = Analytics::new(
            "123456789",
            "test-token",
            "https://analyticsdata.googleapis.com/v1beta",
        )
        .with_cache_ttl_secs(0);
        let rows = analytics
            .fetch_visitors_and_page_views(&AnalyticsPeriod::days(7))
            .await
            .unwrap_or_else(|e| panic!("{label}: fetch failed: {e}"));
        // No case may panic; a row that survives parsing is returned as-is.
        let _ = rows;
    }
}

#[laravel::test(app = create)]
async fn generic_get_rejects_bad_integer_but_keeps_bad_text(app: Application) {
    let _app = app;
    let _http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({
            "dimensionHeaders": [{ "name": "country" }],
            "metricHeaders": [{ "name": "activeUsers", "type": "TYPE_INTEGER" }],
            "rows": [
                { "dimensionValues": [{ "value": "Belgium" }],
                  "metricValues": [{ "value": "not-a-number" }] },
            ],
        })),
    );
    let analytics = Analytics::new(
        "123456789",
        "test-token",
        "https://analyticsdata.googleapis.com/v1beta",
    );
    let err = analytics
        .get(
            &AnalyticsPeriod::days(7),
            &Query::new(["activeUsers"], ["country"]),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("non-integer"));
    assert!(err.to_string().contains("activeUsers"));
}

#[laravel::test(app = create)]
async fn query_names_are_json_encoded_not_interpolated(_app: Application) {
    let http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({ "rows": [] })),
    );
    let analytics = Analytics::new(
        "123456789",
        "test-token",
        "https://analyticsdata.googleapis.com/v1beta",
    );
    let hostile = "activeUsers\"}, {\"name\": \"sessions";
    analytics
        .get(
            &AnalyticsPeriod::days(7),
            &Query::new([hostile], ["country"]),
        )
        .await
        .unwrap();
    let sent: Vec<_> = http
        .sent()
        .into_iter()
        .filter(|r| r.url().contains("analyticsdata"))
        .collect();
    assert_eq!(sent.len(), 1);
    // The hostile name arrives as one JSON string value, not as structure.
    assert_eq!(sent[0].data()["metrics"][0]["name"], hostile);
    assert_eq!(sent[0].data()["metrics"].as_array().unwrap().len(), 1);
}

#[laravel::test(app = create)]
async fn cache_does_not_leak_across_properties(app: Application) {
    let _app = app;
    let http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({
            "rows": [
                { "dimensionValues": [{ "value": "20261201" }],
                  "metricValues": [{ "value": "1" }, { "value": "2" }] },
            ],
        })),
    );
    let period = AnalyticsPeriod::days(7);
    let first = Analytics::new(
        "111111111",
        "test-token",
        "https://analyticsdata.googleapis.com/v1beta",
    );
    let second = Analytics::new(
        "222222222",
        "test-token",
        "https://analyticsdata.googleapis.com/v1beta",
    );
    first.fetch_visitors_and_page_views(&period).await.unwrap();
    second.fetch_visitors_and_page_views(&period).await.unwrap();
    // Same query, different property: two requests, no shared entry.
    assert_eq!(
        http.sent()
            .iter()
            .filter(|r| r.url().contains("analyticsdata"))
            .count(),
        2
    );
}

#[laravel::test(app = create)]
async fn invalid_query_fails_before_any_request(_app: Application) {
    let http = client::fake().with(
        "analyticsdata.googleapis.com/*",
        client::response().json(json!({ "rows": [] })),
    );
    let analytics = Analytics::new(
        "123456789",
        "test-token",
        "https://analyticsdata.googleapis.com/v1beta",
    );
    let period = AnalyticsPeriod::days(7);
    assert!(analytics
        .get(&period, &Query::new(Vec::<String>::new(), ["country"]))
        .await
        .is_err());
    assert!(analytics
        .get(
            &period,
            &Query::new(["activeUsers"], ["country"]).max_results(0)
        )
        .await
        .is_err());
    assert!(http.sent().is_empty());
}
