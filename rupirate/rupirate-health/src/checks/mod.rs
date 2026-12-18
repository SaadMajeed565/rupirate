//! The built-in checks, one type per concept.
//!
//! Every built-in uses fixed generic messages: a raw driver error
//! can carry a DSN, a host, or a credential, and none of that
//! belongs in a report. The underlying error is logged instead.

mod cache;
mod database;
mod disk;
mod environment;
mod heartbeat;
mod http;
mod queue;

pub use cache::CacheCheck;
pub use database::DatabaseCheck;
pub use disk::DiskCheck;
pub use environment::EnvironmentCheck;
pub use heartbeat::HeartbeatCheck;
pub use http::{validate_http_url, HttpCheck};
pub use queue::QueueCheck;
