//! Backup: app and database backups to local disk.
//!
//! A `Backup` service zips the configured source paths (plus a database
//! dump) into a timestamped archive, copies it to every destination,
//! prunes old archives with a daily, weekly, monthly, and yearly
//! retention strategy, and restores an archive back: verified in
//! full first, and never overwriting existing files without an
//! explicit confirmation.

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
pub mod restore;

#[allow(deprecated)]
pub use archive::{
    zip_entry_bytes, zip_entry_bytes_decrypt, zip_entry_names, ArchiveEntry, BackupArchive,
};
pub use backup::{Backup, BackupFile, BackupResult, RunOptions};
pub use cleanup::{CleanupStrategy, DefaultStrategy};
pub use config::BackupConfig;
pub use database::{dump_database, sqlite_path, DatabaseDump};
pub use events::{
    BackupHasFailed, BackupWasSuccessful, BackupZipWasCreated, CleanupHasFailed,
    CleanupWasSuccessful, HealthyBackupWasFound, RestoreHasFailed, RestoreWasSuccessful,
    UnhealthyBackupWasFound,
};
pub use monitor::{HealthReport, MonitorConfig};
pub use notifications::{BackupMail, NotificationKind, Notifier};
pub use provider::BackupServiceProvider;
pub use restore::{RestoreEntry, RestoreOptions, RestoreResult};
