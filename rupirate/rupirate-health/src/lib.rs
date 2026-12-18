//! Health checks for Laravel Rust.
//!
//! The framework ships a liveness route (`/up`) that proves the
//! application boots. It deliberately does not check the
//! database, the cache, or anything else the application depends
//! on. This package is that layer, in the shape of
//! `spatie/laravel-health` rebuilt natively, one concept per type:
//!
//! - [`Health`]: the registry and runner. Checks run
//!   concurrently, each bounded by a timeout; reports are reused
//!   for a short window with concurrent callers sharing one run.
//! - [`Check`] and [`CustomCheck`]: the check contract.
//! - Built-in checks, one type each: [`DatabaseCheck`],
//!   [`CacheCheck`], [`QueueCheck`], [`DiskCheck`],
//!   [`EnvironmentCheck`], [`HttpCheck`], [`HeartbeatCheck`].
//! - [`HealthReport`], [`CheckResult`], [`Status`]: outcomes,
//!   with a public view (statuses only) and a detailed view.
//! - [`Results`]: stored history in `health_check_results`.
//! - [`Alerts`] and [`Notifier`]: transition-based alerting with
//!   a cooldown; log by default, your channel by registration.
//! - [`EndpointAuth`]: the detailed-view token gate. The
//!   endpoint itself answers statuses to everyone and details
//!   only to token holders.
//! - [`HealthConfig`] and [`HealthError`].
//!
//! Safety defaults: built-in checks report fixed generic
//! messages (raw errors are logged, never shown), custom check
//! output is sanitized and truncated, HTTP probes are allowlisted
//! with no redirects and no private IP literals by default, and
//! environment values are never reported.

pub mod alerts;
pub mod check;
pub mod checks;
pub mod commands;
pub mod config;
pub mod endpoint;
pub mod error;
pub mod health;
pub mod provider;
pub mod report;
pub mod results;
pub mod sanitize;

pub use alerts::{Alerts, FnNotifier, LogNotifier, Notifier};
pub use check::{Check, CheckContext, CustomCheck};
pub use checks::{
    validate_http_url, CacheCheck, DatabaseCheck, DiskCheck, EnvironmentCheck, HeartbeatCheck,
    HttpCheck, QueueCheck,
};
pub use config::HealthConfig;
pub use endpoint::EndpointAuth;
pub use error::HealthError;
pub use health::Health;
pub use provider::HealthServiceProvider;
pub use report::{CheckOutcome, CheckResult, HealthReport, Status};
pub use results::{Results, StoredResult};
