//! A custom GA4 report query, and the rows it returns.
//!
//! `Query` is the Rust shape of upstream's `Analytics::get()` arguments:
//! metrics, dimensions, a row limit, an offset, ordering, dimension and
//! metric filters, and `keep_empty_rows`. Filters are raw GA4
//! `FilterExpression` JSON values, exactly as the Data API expects them.

use std::collections::BTreeMap;

use serde_json::Value;

/// One value in a report row. GA4 returns every value as a string; the
/// row parser turns the response's own `metricHeaders` types into counts
/// where Google says the metric is `TYPE_INTEGER`, reformats the `date`
/// dimension as `YYYY-MM-DD`, and leaves everything else as text.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ReportValue {
    Count(u64),
    Date(String),
    Text(String),
}

/// One row of a custom `get()` / `get_realtime()` report: column name to
/// value, in column order. Look a column up by the metric or dimension
/// name you asked for.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReportRow {
    values: BTreeMap<String, ReportValue>,
}

impl ReportRow {
    pub fn new(values: BTreeMap<String, ReportValue>) -> Self {
        Self { values }
    }

    pub fn get(&self, name: &str) -> Option<&ReportValue> {
        self.values.get(name)
    }

    /// The column as a count, when it parsed as one.
    pub fn count(&self, name: &str) -> Option<u64> {
        match self.values.get(name) {
            Some(ReportValue::Count(n)) => Some(*n),
            _ => None,
        }
    }

    /// The column as text: a `Text` value, or a `Date` value.
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.values.get(name) {
            Some(ReportValue::Text(s)) | Some(ReportValue::Date(s)) => Some(s),
            _ => None,
        }
    }

    /// The column as a `YYYY-MM-DD` date, when it is one.
    pub fn date(&self, name: &str) -> Option<&str> {
        match self.values.get(name) {
            Some(ReportValue::Date(s)) => Some(s),
            _ => None,
        }
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(|k| k.as_str())
    }
}

/// One sort rule for a `Query`: a metric or a dimension, ascending or
/// descending. Each `order_by` call on a query appends a rule, in
/// precedence order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderBy {
    pub kind: OrderByKind,
    pub name: String,
    pub desc: bool,
}

/// Whether an `OrderBy` sorts on a metric or a dimension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrderByKind {
    Metric,
    Dimension,
}

impl OrderBy {
    pub fn metric(name: impl Into<String>, desc: bool) -> Self {
        Self {
            kind: OrderByKind::Metric,
            name: name.into(),
            desc,
        }
    }

    pub fn dimension(name: impl Into<String>, desc: bool) -> Self {
        Self {
            kind: OrderByKind::Dimension,
            name: name.into(),
            desc,
        }
    }
}

/// A custom GA4 report: metrics and dimensions to fetch, how many rows,
/// where to start, how to sort, and optional filters.
///
/// Defaults are ten rows, offset zero, no ordering, no filters, and no
/// empty rows, matching upstream. Validation runs when the query
/// executes, before any cache lookup or network request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub metrics: Vec<String>,
    pub dimensions: Vec<String>,
    pub max_results: u32,
    pub offset: u32,
    pub order_bys: Vec<OrderBy>,
    pub dimension_filter: Option<Value>,
    pub metric_filter: Option<Value>,
    pub keep_empty_rows: bool,
}

impl Query {
    pub fn new(
        metrics: impl IntoIterator<Item = impl Into<String>>,
        dimensions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            metrics: metrics.into_iter().map(Into::into).collect(),
            dimensions: dimensions.into_iter().map(Into::into).collect(),
            max_results: 10,
            offset: 0,
            order_bys: Vec::new(),
            dimension_filter: None,
            metric_filter: None,
            keep_empty_rows: false,
        }
    }

    pub fn max_results(mut self, max_results: u32) -> Self {
        self.max_results = max_results;
        self
    }

    pub fn offset(mut self, offset: u32) -> Self {
        self.offset = offset;
        self
    }

    pub fn order_by(mut self, order_by: OrderBy) -> Self {
        self.order_bys.push(order_by);
        self
    }

    /// A GA4 `FilterExpression` object, e.g.
    /// `{"filter": {"fieldName": "country", "stringFilter": {"matchType":
    /// "EXACT", "value": "Belgium"}}}`. Replaces any filter set before.
    pub fn dimension_filter(mut self, filter: Value) -> Self {
        self.dimension_filter = Some(filter);
        self
    }

    /// A GA4 `FilterExpression` object applied after aggregation, like a
    /// SQL `HAVING` clause. Replaces any filter set before.
    pub fn metric_filter(mut self, filter: Value) -> Self {
        self.metric_filter = Some(filter);
        self
    }

    pub fn keep_empty_rows(mut self, keep: bool) -> Self {
        self.keep_empty_rows = keep;
        self
    }

    pub(crate) fn validate(&self) -> laravel::Result<()> {
        if self.metrics.is_empty() {
            return Err(laravel::Error::msg(
                "Analytics query needs at least one metric",
            ));
        }
        if self.max_results == 0 {
            return Err(laravel::Error::msg(
                "Analytics query max_results must be at least 1",
            ));
        }
        for name in self.metrics.iter().chain(self.dimensions.iter()) {
            if name.trim().is_empty() {
                return Err(laravel::Error::msg(
                    "Analytics query metric and dimension names must not be empty",
                ));
            }
        }
        for order_by in &self.order_bys {
            if order_by.name.trim().is_empty()
                || order_by.name.len() > 128
                || !order_by
                    .name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.'))
            {
                return Err(laravel::Error::msg(
                    "Analytics query order_by name is not a GA4 field name",
                ));
            }
        }
        // The Data API accepts at most 10 metrics and 9 dimensions per
        // report. Reject locally instead of spending a request on a
        // certain 400, and reject duplicates, which Google also refuses.
        if self.metrics.len() > 10 {
            return Err(laravel::Error::msg(
                "Analytics query accepts at most 10 metrics",
            ));
        }
        if self.dimensions.len() > 9 {
            return Err(laravel::Error::msg(
                "Analytics query accepts at most 9 dimensions",
            ));
        }
        for names in [&self.metrics, &self.dimensions] {
            let mut seen = std::collections::HashSet::new();
            for name in names {
                if !seen.insert(name) {
                    return Err(laravel::Error::msg(format!(
                        "Analytics query names '{name}' twice"
                    )));
                }
                // GA4 field names are identifiers, optionally namespaced
                // with a colon (`customEvent:plan`). Anything else is a
                // typo or an attempt to reshape the request.
                if name.len() > 128
                    || !name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.'))
                {
                    return Err(laravel::Error::msg(
                        "Analytics query field name is not a GA4 field name",
                    ));
                }
            }
        }
        for filter in [&self.dimension_filter, &self.metric_filter]
            .into_iter()
            .flatten()
        {
            if !filter.is_object() {
                return Err(laravel::Error::msg(
                    "Analytics query filters must be GA4 FilterExpression objects",
                ));
            }
        }
        Ok(())
    }
}

/// A minute range for a realtime report, in minutes ago. GA4 standard
/// properties keep realtime data for minutes 0 through 29. The start is
/// the older minute, so `create(29, 0)` means the last 29 minutes up to
/// now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinuteRange {
    pub start_minute: u32,
    pub end_minute: u32,
}

impl MinuteRange {
    pub fn create(start_minute: u32, end_minute: u32) -> laravel::Result<Self> {
        let range = Self {
            start_minute,
            end_minute,
        };
        range.validate()?;
        Ok(range)
    }

    /// The fields are public, so `get_realtime` runs this too: a range
    /// built by hand gets the same checks as one from `create`.
    pub(crate) fn validate(&self) -> laravel::Result<()> {
        let (start_minute, end_minute) = (self.start_minute, self.end_minute);
        if start_minute > 29 || end_minute > 29 {
            return Err(laravel::Error::msg(
                "Analytics realtime minute range must be within 0..=29 minutes",
            ));
        }
        if start_minute < end_minute {
            return Err(laravel::Error::msg(
                "Analytics realtime minute range start must be at least the end (the start is the older minute)",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn query_defaults_match_upstream() {
        let query = Query::new(["activeUsers"], ["country"]);
        assert_eq!(query.max_results, 10);
        assert_eq!(query.offset, 0);
        assert!(!query.keep_empty_rows);
        assert!(query.validate().is_ok());
    }

    #[test]
    fn query_validation_rejects_empty_metrics_and_zero_limit() {
        assert!(Query::new(Vec::<String>::new(), ["country"])
            .validate()
            .is_err());
        assert!(Query::new(["activeUsers"], Vec::<String>::new())
            .max_results(0)
            .validate()
            .is_err());
        assert!(Query::new([""], ["country"]).validate().is_err());
        assert!(Query::new(["activeUsers"], ["country"])
            .order_by(OrderBy::metric("", true))
            .validate()
            .is_err());
    }

    #[test]
    fn minute_range_validation() {
        assert!(MinuteRange::create(29, 0).is_ok());
        assert!(MinuteRange::create(0, 0).is_ok());
        assert!(MinuteRange::create(30, 0).is_err());
        assert!(MinuteRange::create(0, 30).is_err());
        // The start is the older minute: it must be at least the end.
        assert!(MinuteRange::create(0, 5).is_err());
        // Hand-built ranges validate the same way.
        assert!(MinuteRange {
            start_minute: 99,
            end_minute: 0
        }
        .validate()
        .is_err());
    }

    #[test]
    fn report_row_accessors() {
        let mut values = BTreeMap::new();
        values.insert("activeUsers".into(), ReportValue::Count(42));
        values.insert("date".into(), ReportValue::Date("2026-12-01".into()));
        values.insert("country".into(), ReportValue::Text("Belgium".into()));
        let row = ReportRow::new(values);
        assert_eq!(row.count("activeUsers"), Some(42));
        assert_eq!(row.date("date"), Some("2026-12-01"));
        assert_eq!(row.text("country"), Some("Belgium"));
        assert_eq!(row.count("country"), None);
        assert_eq!(row.text("activeUsers"), None);
        assert_eq!(row.get("missing"), None);
        let _ = json!({"filter": "unused"});
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn audit_order_by_name_is_validated_like_fields() {
        assert!(Query::new(["activeUsers"], ["country"])
            .order_by(OrderBy::metric("x; DROP", true))
            .validate()
            .is_err());
        assert!(Query::new(["activeUsers"], ["country"])
            .order_by(OrderBy::dimension(&"x".repeat(10_000), false))
            .validate()
            .is_err());
        assert!(Query::new([&"x".repeat(10_000)], ["country"])
            .validate()
            .is_err());
    }
}
