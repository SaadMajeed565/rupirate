//! Activitylog — audit log of model changes with diffs.
//!
//! An `ActivityLogger` service records who did what to which model, with
//! the changed attributes as a diff, in the shape of Spatie Activitylog.
//! Models can also log their own creates, updates, and deletes: implement
//! [`LogsActivity`] and call the `log_model_*` helpers from the model's
//! `Created` / `Updated` / `Deleted` listeners.
//!
//! `ActivityLogger` is the entry point, not the whole API: querying
//! is [`ActivityQuery`] (`logger.query()`), retention cleanup is
//! [`ActivityCleaner`] (`logger.cleaner()`), grouping is
//! [`ActivityBatch`] (`logger.batch()`), automatic model-event
//! logging is [`ModelEventLogger`] (`logger.model_events()`), and
//! configuration is [`ActivityLoggerBuilder`]
//! (`ActivityLogger::builder()`).

pub mod activity;
pub mod batch;
pub mod builder;
pub mod cleaner;
pub mod commands;
pub mod config;
pub mod logger;
pub mod model_events;
pub mod model_logging;
pub mod provider;
pub mod query;

pub use activity::{diff, Activity};
pub use batch::ActivityBatch;
pub use builder::ActivityLoggerBuilder;
pub use cleaner::ActivityCleaner;
pub use config::ActivityLogConfig;
pub use logger::{ActivityDraft, ActivityLogger, LogEntry, MAX_PROPERTIES_BYTES};
pub use model_events::ModelEventLogger;
pub use model_logging::{db_value_to_json, LogOptions, LogsActivity};
pub use provider::ActivityLogServiceProvider;
pub use query::ActivityQuery;
