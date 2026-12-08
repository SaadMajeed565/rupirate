//! Events dispatched around backups, cleanups, and monitor runs.
//!
//! Mirrors Spatie's events. Applications listen with `#[listener]`
//! and receive these structs; the backup commands dispatch them after
//! the work is done. A failing listener is logged, never allowed to
//! turn a successful backup into a failed command.

use std::path::PathBuf;

/// A backup finished and the archive is on disk.
#[derive(Debug, Clone)]
pub struct BackupWasSuccessful {
    /// Path of the finished archive (first destination).
    pub path: PathBuf,
    /// Files inside the archive.
    pub files: usize,
    /// Archive size in bytes.
    pub size_bytes: u64,
}

/// A backup failed. Dispatched with the error message; the command
/// still reports the failure itself.
#[derive(Debug, Clone)]
pub struct BackupHasFailed {
    /// What went wrong.
    pub error: String,
}

/// The zip archive was created, before it is copied to the extra
/// destinations. Listen for this to run last-minute work on the
/// archive, such as an extra encryption pass.
#[derive(Debug, Clone)]
pub struct BackupZipWasCreated {
    /// Path of the finished archive (first destination).
    pub path: PathBuf,
}

/// A cleanup finished.
#[derive(Debug, Clone)]
pub struct CleanupWasSuccessful {
    /// How many archives were deleted.
    pub removed: usize,
}

/// A cleanup failed.
#[derive(Debug, Clone)]
pub struct CleanupHasFailed {
    /// What went wrong.
    pub error: String,
}

/// The monitor found every backup healthy.
#[derive(Debug, Clone)]
pub struct HealthyBackupWasFound {
    /// How many backups exist.
    pub total_count: usize,
    /// Their combined size in bytes.
    pub total_size_bytes: u64,
}

/// The monitor found an unhealthy backup.
#[derive(Debug, Clone)]
pub struct UnhealthyBackupWasFound {
    /// One message per failed check.
    pub failures: Vec<String>,
}
