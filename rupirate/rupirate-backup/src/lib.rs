//! Backup — app and database backups to local disk.
//!
//! A `Backup` service zips the configured source paths (plus a database
//! dump) into a timestamped archive, copies it to every destination,
//! and prunes old archives with Spatie's default retention strategy,
//! in the shape of Spatie Backup.

pub mod archive;
pub mod backup;
pub mod cleanup;
pub mod commands;
pub mod config;
pub mod database;
pub mod events;
pub mod monitor;
pub mod notifications;
pub mod provider;

#[allow(deprecated)]
pub use archive::{zip_entry_bytes, zip_entry_bytes_decrypt, zip_entry_names, BackupArchive};
pub use backup::{Backup, BackupFile, BackupResult, RunOptions};
pub use cleanup::{CleanupStrategy, DefaultStrategy};
pub use config::BackupConfig;
pub use database::{dump_database, sqlite_path, DatabaseDump};
pub use events::{
    BackupHasFailed, BackupWasSuccessful, BackupZipWasCreated, CleanupHasFailed,
    CleanupWasSuccessful, HealthyBackupWasFound, UnhealthyBackupWasFound,
};
pub use monitor::{HealthReport, MonitorConfig};
pub use notifications::{BackupMail, NotificationKind, Notifier};
pub use provider::BackupServiceProvider;
