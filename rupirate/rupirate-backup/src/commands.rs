use laravel::console::Console;
use laravel::container::Inject;

use crate::backup::{Backup, RunOptions};
use crate::events::{
    BackupHasFailed, BackupWasSuccessful, BackupZipWasCreated, CleanupHasFailed,
    CleanupWasSuccessful, HealthyBackupWasFound, UnhealthyBackupWasFound,
};
use crate::notifications::Notifier;

/// Run a backup now.
///
/// Flags mirror Spatie's `backup:run`: `--only-db` backs up just the
/// database, `--only-files` just the files, `--filename` names the
/// archive, `--filename-suffix` appends to the default name,
/// `--exclude` leaves paths out of this run, `--destination-path`
/// overrides the configured destinations, and
/// `--disable-notifications` skips mail and Slack for this run.
#[laravel::console::command("backup:run")]
pub async fn run_backup(
    /// Back up only the database, skipping the files.
    #[arg(long)]
    only_db: bool,
    /// Back up only the files, skipping the database.
    #[arg(long)]
    only_files: bool,
    /// Custom archive filename, e.g. `my-backup.zip`.
    #[arg(long)]
    filename: Option<String>,
    /// Suffix appended to the default filename before `.zip`.
    #[arg(long)]
    filename_suffix: Option<String>,
    /// Extra paths to exclude from this run (repeatable).
    #[arg(long)]
    exclude: Vec<String>,
    /// Write the archive to this directory instead of the configured
    /// destinations.
    #[arg(long)]
    destination_path: Option<String>,
    /// Skip mail and Slack notifications for this run.
    #[arg(long)]
    disable_notifications: bool,
    console: &mut Console,
    backup: Inject<Backup>,
    notifier: Inject<Notifier>,
) -> laravel::Result<()> {
    let options = RunOptions {
        only_db,
        only_files,
        filename,
        filename_suffix,
        exclude,
        destination_override: destination_path.map(std::path::PathBuf::from),
    };
    match backup.run_with(&options) {
        Ok(result) => {
            dispatch(BackupZipWasCreated {
                path: result.path.clone(),
            })
            .await;
            dispatch(BackupWasSuccessful {
                path: result.path.clone(),
                files: result.files,
                size_bytes: result.size_bytes,
            })
            .await;
            if !disable_notifications {
                notifier.backup_finished(&result).await;
            }
            console.line(format!(
                "Backup complete: {} ({} files, {} bytes).",
                result.path.display(),
                result.files,
                result.size_bytes
            ));
            Ok(())
        }
        Err(error) => {
            let message = error.to_string();
            dispatch(BackupHasFailed {
                error: message.clone(),
            })
            .await;
            if !disable_notifications {
                notifier.backup_failed(&message).await;
            }
            Err(error)
        }
    }
}

/// Delete backups older than the configured retention.
#[laravel::console::command("backup:clean")]
pub async fn clean_backups(
    console: &mut Console,
    backup: Inject<Backup>,
    notifier: Inject<Notifier>,
) -> laravel::Result<()> {
    match backup.clean() {
        Ok(removed) => {
            dispatch(CleanupWasSuccessful { removed }).await;
            notifier.cleanup_finished(removed).await;
            console.line(format!("Deleted {removed} old backup(s)."));
            Ok(())
        }
        Err(error) => {
            let message = error.to_string();
            dispatch(CleanupHasFailed {
                error: message.clone(),
            })
            .await;
            notifier.cleanup_failed(&message).await;
            Err(error)
        }
    }
}

/// List existing backups.
#[laravel::console::command("backup:list")]
pub async fn list_backups(console: &mut Console, backup: Inject<Backup>) -> laravel::Result<()> {
    let backups = backup.list();
    if backups.is_empty() {
        console.line("No backups found.");
    }
    for b in backups {
        console.line(format!("{} ({} bytes)", b.path.display(), b.size_bytes));
    }
    Ok(())
}

/// Check backup health: the newest backup must be fresh enough and
/// total storage within its limits. Prints every failed check and
/// fails the command when the backups are unhealthy, so a scheduler
/// or alerting can catch a silently stopped backup run.
#[laravel::console::command("backup:monitor")]
pub async fn monitor_backups(
    console: &mut Console,
    backup: Inject<Backup>,
    notifier: Inject<Notifier>,
) -> laravel::Result<()> {
    let report = backup.monitor(backup.monitor_config());
    if report.healthy {
        dispatch(HealthyBackupWasFound {
            total_count: report.total_count,
            total_size_bytes: report.total_size_bytes,
        })
        .await;
        notifier.monitor_finished(&report).await;
        console.line(format!(
            "Backups are healthy: {} backup(s), {} bytes total.",
            report.total_count, report.total_size_bytes
        ));
        Ok(())
    } else {
        let failures = report.failures.clone();
        dispatch(UnhealthyBackupWasFound {
            failures: failures.clone(),
        })
        .await;
        notifier.monitor_finished(&report).await;
        for failure in &failures {
            console.line(format!("Unhealthy: {failure}"));
        }
        Err(laravel::Error::msg(format!(
            "unhealthy backup: {}",
            failures.join("; ")
        )))
    }
}

/// Dispatch an event, logging instead of failing when a listener
/// errors. The backup already happened; a listener must not rewrite
/// that fact.
async fn dispatch<E: Send + Sync + 'static>(event: E) {
    if let Err(error) = laravel::event::dispatch(event).await {
        log::warn!("backup event listener failed: {error}");
    }
}
