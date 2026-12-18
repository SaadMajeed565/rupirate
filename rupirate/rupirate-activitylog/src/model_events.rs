//! Automatic logging of model events.
//!
//! [`ModelEventLogger`] is the automatic-logging concept: a model
//! that implements [`LogsActivity`] logs its creates, updates, and
//! deletes through here, from the framework's model-event
//! listeners. Start one with [`ActivityLogger::model_events`]. The
//! flat `log_model_*` methods on the logger remain as deprecated shims.

use laravel::model::Changes;
use serde_json::{Map, Value};

use crate::activity::Activity;
use crate::logger::ActivityLogger;
use crate::model_logging::LogsActivity;

/// Logs model creates, updates, and deletes automatically, under
/// each model's [`crate::LogOptions`]. Every method returns
/// `Ok(None)` without writing when logging is off or the options
/// suppress the entry.
pub struct ModelEventLogger<'a> {
    logger: &'a ActivityLogger,
}

#[allow(deprecated)] // delegates to the flat engine methods
impl<'a> ModelEventLogger<'a> {
    pub(crate) fn new(logger: &'a ActivityLogger) -> Self {
        Self { logger }
    }

    /// Log a model's creation.
    pub async fn created<M: LogsActivity>(
        &self,
        model: &M,
        causer: Option<(&str, i64)>,
    ) -> laravel::Result<Option<Activity>> {
        self.logger.log_model_created(model, causer).await
    }

    /// Log a model's update from the framework's `Updated` changes.
    ///
    /// # Panics
    ///
    /// Panics in a queued listener, because a queued `Updated`
    /// event holds only the names of the changed columns, not
    /// their values; read the values in a listener that is not
    /// queued.
    pub async fn updated<M: LogsActivity>(
        &self,
        model: &M,
        changes: &Changes<M>,
        causer: Option<(&str, i64)>,
    ) -> laravel::Result<Option<Activity>> {
        self.logger.log_model_updated(model, changes, causer).await
    }

    /// Log a model's update from hand-built before/after maps, for
    /// callers that already have the values (for example models
    /// with JSON columns).
    pub async fn updated_with_maps<M: LogsActivity>(
        &self,
        model: &M,
        old: &Map<String, Value>,
        new: &Map<String, Value>,
        causer: Option<(&str, i64)>,
    ) -> laravel::Result<Option<Activity>> {
        self.logger
            .log_model_updated_with_maps(model, old, new, causer)
            .await
    }

    /// Log a model's deletion.
    pub async fn deleted<M: LogsActivity>(
        &self,
        model: &M,
        causer: Option<(&str, i64)>,
    ) -> laravel::Result<Option<Activity>> {
        self.logger.log_model_deleted(model, causer).await
    }
}
