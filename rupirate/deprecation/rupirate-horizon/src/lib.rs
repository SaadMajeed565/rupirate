//! Deprecated: use `rupirate-pulse` instead.
//!
//! Queue monitoring merged into
//! [`rupirate-pulse`](https://crates.io/crates/rupirate-pulse)
//! 0.2.0 as its `queues` feature: one dashboard for performance and
//! queue operations. This final 0.2.0 release is a re-export shim
//! over the queue-only pulse install; the old `Horizon*` names are
//! deprecated aliases of the `Pulse*` names. The old metrics
//! vocabulary (`MetricBucket`, `ThroughputPoint`, `Totals`,
//! `summarize`) was unified into pulse aggregates and is not
//! re-exported; see the pulse documentation.
//!
//! ```toml
//! # Before
//! rupirate-horizon = "0.2"
//!
//! # After (queue-only; drop default-features = false for the full dashboard)
//! rupirate-pulse = { version = "0.2", default-features = false, features = ["queues"] }
//! ```
//!
//! Through the facade, `pulse_queues` replaces `horizon`.

#[deprecated(
    since = "0.2.0",
    note = "rupirate-horizon merged into rupirate-pulse 0.2.0 (queues feature); use rupirate_pulse"
)]
pub use rupirate_pulse::{
    escape, payload_shape, scrub_error, DashboardAuth, FailedJob, FailedJobs, QueueDepth, Queues,
    SupervisorPool, Supervisors, WatchedQueue,
};

#[deprecated(since = "0.2.0", note = "use rupirate_pulse::PulseConfig")]
pub use rupirate_pulse::PulseConfig as HorizonConfig;

#[deprecated(since = "0.2.0", note = "use rupirate_pulse::PulseError")]
pub use rupirate_pulse::PulseError as HorizonError;

#[deprecated(since = "0.2.0", note = "use rupirate_pulse::Pulse")]
pub use rupirate_pulse::Pulse as Horizon;

#[deprecated(since = "0.2.0", note = "use rupirate_pulse::PulseServiceProvider")]
pub use rupirate_pulse::PulseServiceProvider as HorizonServiceProvider;

#[deprecated(since = "0.2.0", note = "use rupirate_pulse::require_pulse_token")]
pub use rupirate_pulse::require_pulse_token as require_horizon_token;
