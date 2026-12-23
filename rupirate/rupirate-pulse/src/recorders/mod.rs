//! The recorders and cards, one type per signal.
//!
//! Recorders only sanitize and buffer; they never write to the
//! database and never fail the work they observe. Cards read
//! live framework state (queue depths, server snapshot) at
//! dashboard time. Which recorders exist is a feature choice:
//! `requests` (usage, slow routes, exceptions), `queries` (slow
//! queries), and `queues` (slow jobs, queue depths); the server
//! card is always present. Scheduled-task monitoring is the
//! `schedule` feature and lives in
//! [`scheduled_tasks`](crate::scheduled_tasks): it keeps state in
//! the database, because the scheduler and the dashboard are
//! different processes.

#[cfg(feature = "requests")]
mod exceptions;
#[cfg(feature = "queues")]
mod queues;
#[cfg(feature = "requests")]
mod requests;
mod servers;
#[cfg(feature = "queues")]
mod slow_jobs;
#[cfg(feature = "queries")]
mod slow_queries;

#[cfg(feature = "requests")]
pub use exceptions::Exceptions;
#[cfg(feature = "queues")]
pub use queues::{QueueDepth, Queues};
#[cfg(feature = "requests")]
pub use requests::{SlowRoutes, Usage};
pub use servers::{ServerSnapshot, Servers};
#[cfg(feature = "queues")]
pub use slow_jobs::SlowJobs;
#[cfg(feature = "queries")]
pub use slow_queries::SlowQueries;
