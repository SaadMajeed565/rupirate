//! Activitylog — audit log of model changes with diffs.
//!
//! An `ActivityLogger` service records who did what to which model, with
//! the changed attributes as a diff, in the shape of Spatie Activitylog.
//! Models can also log their own creates, updates, and deletes: implement
//! [`LogsActivity`] and call the `log_model_*` helpers from the model's
//! `Created` / `Updated` / `Deleted` listeners.

pub mod activity;
pub mod commands;
pub mod config;
pub mod logger;
pub mod model_logging;
pub mod provider;

pub use activity::{diff, Activity};
pub use config::ActivityLogConfig;
pub use logger::{ActivityDraft, ActivityLogger, LogEntry};
pub use model_logging::{db_value_to_json, LogOptions, LogsActivity};
pub use provider::ActivityLogServiceProvider;
