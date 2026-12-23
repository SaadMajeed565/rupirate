//! Application performance and queue-operations dashboard for
//! Laravel Rust.
//!
//! The framework exports OpenTelemetry traces and structured logs,
//! runs queues on database, Redis, SQS, cloud, sync, and custom
//! drivers, dispatches a `JobProcessed` event for every attempt,
//! counts queue depths, and stores failed jobs in a table. What it
//! does not provide is the in-app observability layer: no
//! aggregated metrics store, no dashboard, no supervisor
//! configuration, and no public failed-jobs reader. This package
//! is that layer, as one dashboard with one concept per type:
//!
//! - [`Pulse`]: the entry point and bounded recording buffer.
//!   Recording is fail-open: it never blocks, never writes on the
//!   request path (a background loop flushes), and drops with a
//!   counter past capacity.
//! - Recorders, one per signal: `Usage`, `SlowRoutes`,
//!   `SlowQueries`, `SlowJobs`, `Exceptions` (feature-gated, see
//!   below). Attach the `record_pulse` middleware for requests; slow
//!   queries and jobs hook the framework query listener and job
//!   events.
//! - Queue operations (the `queues` feature): [`JobMetrics`]
//!   throughput, outcomes, and runtimes per minute; [`Queues`]
//!   depths and oldest-pending age from the framework counts;
//!   [`FailedJobs`] inspection with redacted payloads, deletion,
//!   and opt-in retry; [`Supervisors`] worker pools rendered as
//!   the `queue:work` commands your process manager runs. The
//!   framework has no supervisor process or worker registry, so
//!   pulse reports recent activity as activity and does not invent
//!   worker state. There is no Redis assumption: metrics live
//!   in the application database.
//! - Scheduled-task monitoring (the `schedule` feature):
//!   [`ScheduledTasks`] records each task's last run, duration,
//!   and outcome from the framework scheduler events, and judges
//!   it against its expected schedule. The framework exposes no
//!   schedule registry a package can enumerate, so tasks register
//!   explicitly; that registration is what makes a task that
//!   never fires report as missed instead of absent. Unregistered
//!   tasks appear after their first run, learned from their
//!   events.
//! - Cards: queue depths and a live [`Servers`] snapshot.
//! - [`Aggregates`]: minute-bucket storage with pruning, so
//!   storage is bounded by keys times minutes kept.
//! - [`DashboardAuth`] and [`require_pulse_token`]: the one
//!   dashboard gate. The dashboard is off by default and refuses
//!   everyone until a token is set.
//! - [`PulseConfig`] and [`PulseError`].
//!
//! Which recorders compile is a feature choice, all on by
//! default: `requests` (middleware, usage, slow routes,
//! exceptions), `queries` (slow queries), `queues` (slow jobs
//! and the queue operations above), and `schedule` (scheduled-
//! task monitoring). A queue-only install is
//! `default-features = false, features = ["queues"]` and records
//! no routes or queries.
//!
//! Recorded values are sanitized before storage: paths collapse
//! identifiers to `{id}`, SQL is fingerprinted so literals
//! vanish, query bindings are never read, exception messages are
//! off by default, failed-job payloads show shape only, and
//! dashboard rendering escapes every key.
//!
//! Boundaries with sibling packages: dependency health belongs to
//! rupirate-health; external marketing analytics to
//! rupirate-analytics. Pulse keeps the running app's own signals.

pub mod aggregates;
pub mod commands;
pub mod config;
#[cfg(feature = "schedule")]
pub mod cron;
pub mod dashboard;
pub mod error;
#[cfg(feature = "queues")]
pub mod failed_jobs;
#[cfg(feature = "queues")]
pub mod job_metrics;
#[cfg(feature = "requests")]
pub mod middleware;
pub mod provider;
pub mod pulse;
pub mod recorders;
pub mod sanitize;
#[cfg(feature = "schedule")]
pub mod scheduled_tasks;
#[cfg(feature = "queues")]
pub mod supervisors;

pub use aggregates::{AggregateBucket, Aggregates, KeyTotals, PendingEntry, Summary};
pub use config::{is_identifier, PulseConfig, WatchedQueue};
pub use dashboard::{escape, require_pulse_token, DashboardAuth};
pub use error::PulseError;
#[cfg(feature = "queues")]
pub use failed_jobs::{payload_shape, scrub_error, FailedJob, FailedJobs};
#[cfg(feature = "queues")]
pub use job_metrics::{
    summarize_queue_metrics, JobMetricBucket, JobMetrics, QueueSummary, QueueTotals,
    ThroughputPoint,
};
#[cfg(feature = "requests")]
pub use middleware::record_pulse;
pub use provider::PulseServiceProvider;
pub use pulse::Pulse;
#[cfg(feature = "queries")]
pub use recorders::SlowQueries;
#[cfg(feature = "requests")]
pub use recorders::{Exceptions, SlowRoutes, Usage};
#[cfg(feature = "queues")]
pub use recorders::{QueueDepth, Queues, SlowJobs};
pub use recorders::{ServerSnapshot, Servers};
#[cfg(feature = "schedule")]
pub use scheduled_tasks::{MonitorTask, ScheduledTask, ScheduledTasks, TaskState};
#[cfg(feature = "queues")]
pub use supervisors::{SupervisorPool, Supervisors};
