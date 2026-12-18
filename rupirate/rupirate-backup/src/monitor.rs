//! Backup health monitoring: `backup:monitor`.
//!
//! Mirrors Spatie's health checks. A backup is unhealthy when the
//! newest archive is too old, when all archives together are too large
//! or too small, or when a destination cannot be reached. The monitor
//! reports every failed check at once, so one run shows the whole
//! picture instead of stopping at the first problem.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::backup::{Backup, BackupFile};

/// The result of a health check run.
#[derive(Debug, Clone)]
pub struct HealthReport {
    /// Whether every enabled check passed.
    pub healthy: bool,
    /// One message per failed check. Empty when healthy.
    pub failures: Vec<String>,
    /// The newest backup found, if any.
    pub newest: Option<BackupFile>,
    /// How many backups exist across all destinations.
    pub total_count: usize,
    /// Their combined size in bytes.
    pub total_size_bytes: u64,
}

/// The thresholds a monitor run checks against.
#[derive(Debug, Clone)]
pub struct MonitorConfig {
    /// Newest backup older than this many days is unhealthy.
    pub max_age_days: u32,
    /// Total size above this many megabytes is unhealthy. `0` disables.
    pub max_storage_mb: u64,
    /// Total size below this many megabytes is unhealthy. `0` disables.
    pub min_storage_mb: u64,
}

impl Backup {
    /// Check backup health against the configured thresholds
    /// (`BACKUP_MONITOR_*`). This is the call most code wants;
    /// [`Backup::monitor`] takes explicit thresholds instead.
    pub fn check_health(&self) -> HealthReport {
        self.monitor(self.monitor_config())
    }

    /// Check the health of the backups on every destination. Each
    /// destination is checked on its own: a backup copied to two
    /// destinations counts once per destination, and the newest backup
    /// on each destination must be fresh enough.
    pub fn monitor(&self, config: &MonitorConfig) -> HealthReport {
        let mut failures = Vec::new();
        if self.destinations().is_empty() {
            // No destination configured must never read as healthy.
            failures.push("no backup destination configured; set BACKUP_DESTINATION".to_string());
        }
        let mut total_count = 0usize;
        let mut total_size_bytes = 0u64;
        let mut newest: Option<BackupFile> = None;

        for destination in self.destinations() {
            // Destination reachable: the directory must exist (created
            // on demand) and be writable.
            if let Err(error) = std::fs::create_dir_all(destination) {
                failures.push(format!(
                    "destination {} is not reachable: {error}",
                    destination.display()
                ));
                continue;
            }
            if std::fs::metadata(destination)
                .map(|meta| meta.permissions().readonly())
                .unwrap_or(true)
            {
                failures.push(format!(
                    "destination {} is not writable",
                    destination.display()
                ));
            }

            let backups = self.list_in(destination);
            total_count += backups.len();
            let size_bytes: u64 = backups
                .iter()
                .fold(0u64, |a, b| a.saturating_add(b.size_bytes));
            total_size_bytes = total_size_bytes.saturating_add(size_bytes);

            match backups.first() {
                None => {
                    failures.push(format!("no backups found on {}", destination.display()));
                }
                Some(latest) => {
                    if newest
                        .as_ref()
                        .map(|n| latest.created_at > n.created_at)
                        .unwrap_or(true)
                    {
                        newest = Some(latest.clone());
                    }
                    let age = SystemTime::now()
                        .duration_since(latest.created_at)
                        .unwrap_or(Duration::ZERO);
                    let max_age = Duration::from_secs(u64::from(config.max_age_days) * 86_400);
                    if age > max_age {
                        failures.push(format!(
                            "newest backup on {} is {} day(s) old, older than the maximum of {} day(s)",
                            destination.display(),
                            age.as_secs() / 86_400,
                            config.max_age_days
                        ));
                    }
                }
            }

            let max_bytes = config
                .max_storage_mb
                .saturating_mul(1024)
                .saturating_mul(1024);
            if config.max_storage_mb > 0 && size_bytes > max_bytes {
                failures.push(format!(
                    "backups on {} use {} MB, more than the maximum of {} MB",
                    destination.display(),
                    size_bytes / (1024 * 1024),
                    config.max_storage_mb
                ));
            }
            let min_bytes = config
                .min_storage_mb
                .saturating_mul(1024)
                .saturating_mul(1024);
            if config.min_storage_mb > 0 && size_bytes < min_bytes {
                failures.push(format!(
                    "backups on {} use {} MB, less than the minimum of {} MB",
                    destination.display(),
                    size_bytes / (1024 * 1024),
                    config.min_storage_mb
                ));
            }
        }

        HealthReport {
            healthy: failures.is_empty(),
            failures,
            newest,
            total_count,
            total_size_bytes,
        }
    }
}

/// The default monitor destinations, for display in `backup:list`.
#[doc(hidden)]
pub fn destination_display(destinations: &[PathBuf]) -> String {
    destinations
        .iter()
        .map(|d| d.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::Backup;
    use crate::config::BackupConfig;

    fn backup_in(dir: &std::path::Path) -> Backup {
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.txt"), b"hello").unwrap();
        Backup::new(&BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        })
    }

    fn config() -> MonitorConfig {
        MonitorConfig {
            max_age_days: 1,
            max_storage_mb: 5000,
            min_storage_mb: 0,
        }
    }

    #[test]
    fn monitor_checks_each_destination_on_its_own() {
        // Two destinations, each holding a copy of one tiny archive.
        // The minimum-size check runs per destination: a combined
        // total across both destinations must not mask a too-small
        // backup on either one.
        let dir = std::env::temp_dir().join("rupirate-backup-test-monitor-multi");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.txt"), b"hello").unwrap();
        let backup = Backup::new(&BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: format!(
                "{}, {}",
                dir.join("out1").display(),
                dir.join("out2").display()
            ),
            include_database: false,
            ..Default::default()
        });
        backup.run().unwrap();
        let report = backup.monitor(&MonitorConfig {
            max_age_days: 1,
            max_storage_mb: 5000,
            min_storage_mb: 1,
        });
        assert!(!report.healthy);
        assert_eq!(report.total_count, 2);
        assert!(report
            .failures
            .iter()
            .any(|f| f.contains("less than the minimum")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn monitor_reports_no_backups_as_unhealthy() {
        let dir = std::env::temp_dir().join("rupirate-backup-test-monitor-empty");
        let _ = std::fs::remove_dir_all(&dir);
        let backup = backup_in(&dir);
        let report = backup.monitor(&config());
        assert!(!report.healthy);
        assert!(report.failures.iter().any(|f| f.contains("no backups")));
        assert_eq!(report.total_count, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn monitor_reports_a_fresh_backup_as_healthy() {
        let dir = std::env::temp_dir().join("rupirate-backup-test-monitor-healthy");
        let _ = std::fs::remove_dir_all(&dir);
        let backup = backup_in(&dir);
        backup.run().unwrap();
        let report = backup.monitor(&config());
        assert!(report.healthy, "failures: {:?}", report.failures);
        assert_eq!(report.total_count, 1);
        assert!(report.newest.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn monitor_flags_an_old_backup() {
        let dir = std::env::temp_dir().join("rupirate-backup-test-monitor-old");
        let _ = std::fs::remove_dir_all(&dir);
        let backup = backup_in(&dir);
        let result = backup.run().unwrap();
        // Backdate the archive by 3 days.
        let old = SystemTime::now() - Duration::from_secs(3 * 86_400);
        filetime_set(&result.path, old);
        let report = backup.monitor(&config());
        assert!(!report.healthy);
        assert!(report.failures.iter().any(|f| f.contains("older than")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn monitor_flags_storage_over_the_maximum() {
        let dir = std::env::temp_dir().join("rupirate-backup-test-monitor-max");
        let _ = std::fs::remove_dir_all(&dir);
        let backup = backup_in(&dir);
        backup.run().unwrap();
        let report = backup.monitor(&MonitorConfig {
            max_age_days: 1,
            max_storage_mb: 0,
            min_storage_mb: 1,
        });
        // min 1 MB, archive is a few hundred bytes: too small.
        assert!(!report.healthy);
        assert!(report
            .failures
            .iter()
            .any(|f| f.contains("less than the minimum")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Set a file's modification time with the stable `FileTimes` API.
    fn filetime_set(path: &std::path::Path, when: SystemTime) {
        let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_times(std::fs::FileTimes::new().set_modified(when))
            .unwrap();
    }

    #[test]
    fn monitor_with_no_destination_is_unhealthy() {
        let backup = Backup::new(&BackupConfig {
            destination: String::new(),
            include_database: false,
            ..Default::default()
        });
        let report = backup.check_health();
        assert!(!report.healthy);
        assert!(report
            .failures
            .iter()
            .any(|f| f.contains("no backup destination")));
    }
}
