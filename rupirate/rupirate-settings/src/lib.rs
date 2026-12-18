//! Settings — a typed, cached key-value store for Laravel Rust.
//!
//! The spatie/laravel-settings idea, in Rust: settings live in a database
//! table as JSON, are read through a typed API, and are cached in memory
//! so a hot setting costs no query.
//!
//! Install the provider in your app:
//!
//! ```rust,no_run
//! use laravel::Application;
//! use rupirate_settings::SettingsServiceProvider;
//!
//! Application::configure().with_providers(|providers| {
//!     providers.add(SettingsServiceProvider);
//! });
//! ```
//!
//! Or use the in-memory store directly (handy in tests):
//!
//! ```rust
//! # tokio::runtime::Runtime::new().unwrap().block_on(async {
//! use rupirate_settings::Settings;
//!
//! let settings = Settings::in_memory();
//! settings.set("site.name", "Acme").await.unwrap();
//! assert_eq!(
//!     settings.get::<String>("site.name").await.unwrap(),
//!     Some("Acme".into())
//! );
//! # });
//! ```

pub mod commands;
pub mod config;
pub mod encrypted;
pub mod events;
pub mod groups;
pub mod migrator;
pub mod provider;
pub mod settings;
pub mod stores;

pub use config::SettingsConfig;
pub use events::{SettingsDeleted, SettingsLoaded, SettingsSaved};
pub use groups::SettingsGroup;
pub use migrator::{GroupMigrator, SettingsMigrator};
pub use provider::SettingsServiceProvider;
pub use settings::{validate_key, Settings, SettingsError, MAX_VALUE_BYTES};
#[cfg(feature = "redis")]
pub use stores::RedisStore;
pub use stores::{DatabaseStore, MemoryStore, SettingsStore};
