//! Analytics — Google Analytics 4 reporting.
//!
//! An `Analytics` service in the shape of Spatie Analytics: visitors and
//! page views per day, most visited pages, top referrers, browsers,
//! countries, operating systems, user types, and custom queries, fetched
//! from the GA4 Data API. Authenticates with a Google service-account
//! JSON file (signed JWT grant) or a static access token.

pub mod analytics;
pub mod config;
pub(crate) mod endpoint;
pub mod period;
pub mod provider;
pub mod query;
pub mod reports;
pub mod service_account;

pub use analytics::{Analytics, AnalyticsBuilder, PeriodTotals};
pub use config::AnalyticsConfig;
pub use period::AnalyticsPeriod;
pub use provider::AnalyticsServiceProvider;
pub use query::{MinuteRange, OrderBy, OrderByKind, Query, ReportRow, ReportValue};
pub use reports::{
    Browser, Country, DailyPageVisitors, DailyVisitors, OperatingSystem, PageVisit, Referrer,
    UserType,
};
pub use service_account::ServiceAccountCredentials;
