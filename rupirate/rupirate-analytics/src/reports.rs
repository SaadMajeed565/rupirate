//! Report row types and the parsers that turn GA4 `runReport`
//! responses into them.
//!
//! The named reports on [`Analytics`](crate::Analytics) return these
//! typed rows. The `parse_*` functions are public so a response you
//! fetched or stored yourself parses the same way. A malformed metric
//! in a named report reads as zero (Google sends counts as strings and
//! a non-count there is a data problem, not a reason to fail the whole
//! report); custom `get()` rows are stricter and error instead.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::query::{ReportRow, ReportValue};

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
    use serde_json::json;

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
