//! Events dispatched by the settings service.
//!
//! Listen to them from your app with `with_events`, like any other
//! framework event:
//!
//! ```rust,no_run
//! use laravel::Application;
//! use laravel::event::Event;
//! use rupirate_settings::events::SettingsSaved;
//!
//! async fn log_save(event: Event<SettingsSaved>) {
//!     println!("setting {} was saved", event.key);
//! }
//!
//! let _app = Application::configure()
//!     .with_events(|events, _| {
//!         events.listen(log_save);
//!     })
//!     .create();
//! ```
//!
//! Events fire only inside the application (a request, a command, or
//! `app.scope`). A `Settings` service used outside the app —
//! `Settings::in_memory()` in a plain test, for example — skips
//! dispatching instead of panicking, so the service stays usable
//! there. A listener that fails makes the write fail too, with the
//! listener's error: the setting was already stored, the failure is
//! in the reaction to it, not the write.

use laravel::event::Event;

/// Dispatched after a setting is stored, with the key that was saved.
#[derive(Debug, Clone, Event)]
pub struct SettingsSaved {
    /// The key that was stored.
    pub key: String,
}

/// Dispatched after a setting is deleted, with the key that was removed.
#[derive(Debug, Clone, Event)]
pub struct SettingsDeleted {
    /// The key that was deleted.
    pub key: String,
}

/// Dispatched after a settings group is loaded, with the group name and
/// whether the values came from the in-memory cache.
#[derive(Debug, Clone, Event)]
pub struct SettingsLoaded {
    /// The group that was loaded.
    pub group: String,
    /// Whether the values came from the in-memory cache.
    pub from_cache: bool,
}

/// Dispatch `event` when the caller runs inside the application, and do
/// nothing outside it. Returns whether the event was dispatched.
pub(crate) async fn dispatch_if_in_app<E: Send + Sync + 'static>(
    event: E,
) -> laravel::Result<bool> {
    if laravel::context::Context::current().is_none() {
        return Ok(false);
    }
    laravel::event::dispatch(event).await?;
    Ok(true)
}
