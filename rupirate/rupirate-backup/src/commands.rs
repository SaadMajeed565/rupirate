use laravel::console::Console;
use laravel::container::Inject;

use crate::archive::BackupArchive;
use crate::backup::{Backup, RunOptions};
use crate::events::{
    BackupHasFailed, BackupWasSuccessful, BackupZipWasCreated, CleanupHasFailed,
    CleanupWasSuccessful, HealthyBackupWasFound, RestoreHasFailed, RestoreWasSuccessful,
    UnhealthyBackupWasFound,
};
use crate::notifications::Notifier;
use crate::restore::RestoreOptions;

/// Entry names come from the archive, i.e. from whoever made it:
/// strip terminal controls (ESC sequences, newlines, C1, bidi
/// overrides) before printing a listing, so a crafted name cannot
/// forge output lines or drive the operator's terminal.
fn sanitize_for_terminal(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control()
                || ('\u{7f}'..='\u{9f}').contains(&c)
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
            {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect()
}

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

/// Restore a backup archive.
///
/// The archive is verified in full before anything is written.
/// Without `--force`, a restore that would overwrite an existing
/// file is refused and writes nothing; `--dry-run` prints the plan
/// (including what would be overwritten) and writes nothing;
/// `--list` prints the archive's contents. Files go back to the
/// configured source, or to `--target` when given. A SQLite
/// database restored in place replaces the configured database
/// file; MySQL, PostgreSQL, and MongoDB dumps are extracted under
/// the target for their own tools to apply.
#[laravel::console::command("backup:restore")]
#[allow(clippy::too_many_arguments)]
pub async fn restore_backup(
    /// Path of the backup archive to restore.
    archive: String,
    /// Restore the files into this directory instead of the
    /// configured source. The live database is not touched.
    #[arg(long)]
    target: Option<String>,
    /// Overwrite existing files. Required when anything the restore
    /// would write already exists.
    #[arg(long)]
    force: bool,
    /// Verify the archive and print what would be restored, writing
    /// nothing.
    #[arg(long)]
    dry_run: bool,
    /// Restore only the database, skipping the files.
    #[arg(long)]
    only_db: bool,
    /// Restore only the files, skipping the database.
    #[arg(long)]
    only_files: bool,
    /// List the archive's contents and exit, restoring nothing.
    #[arg(long)]
    list: bool,
    /// Refuse the restore when the total uncompressed size exceeds
    /// this many bytes. Set it for archives from untrusted sources.
    #[arg(long)]
    max_total_bytes: Option<u64>,
    /// Skip mail and Slack notifications for this restore.
    #[arg(long)]
    disable_notifications: bool,
    console: &mut Console,
    backup: Inject<Backup>,
    notifier: Inject<Notifier>,
) -> laravel::Result<()> {
    let archive_path = std::path::PathBuf::from(&archive);
    if list {
        let archive_file = BackupArchive::open(&archive_path);
        let password = backup.archive_password();
        let entries = if password.is_empty() {
            archive_file.entries()
        } else {
            archive_file.entries_decrypt(password.as_bytes())
        }
        .map_err(|error| {
            laravel::Error::msg(format!(
                "cannot list {}: {error}; an encrypted archive needs BACKUP_ARCHIVE_PASSWORD set to the password it was created with",
                archive_path.display()
            ))
        })?;
        for entry in entries {
            console.line(format!(
                "{} ({} bytes)",
                sanitize_for_terminal(&entry.name),
                entry.size_bytes
            ));
        }
        return Ok(());
    }
    let options = RestoreOptions {
        target: target.map(std::path::PathBuf::from),
        overwrite: force,
        dry_run,
        only_db,
        only_files,
        password: None,
        max_total_bytes,
    };
    match backup.restore_with(&archive_path, &options) {
        Ok(result) => {
            if result.dry_run {
                for entry in &result.entries {
                    console.line(format!(
                        "Would restore {} -> {} ({} bytes)",
                        entry.name,
                        entry.destination.display(),
                        entry.size_bytes
                    ));
                }
                for conflict in &result.conflicts {
                    console.line(format!("Would overwrite: {}", conflict.display()));
                }
                console.line(format!(
                    "Dry run: {} file(s), {} bytes would be restored to {}. Nothing was written.",
                    result.files,
                    result.bytes,
                    result.target.display()
                ));
                return Ok(());
            }
            dispatch(RestoreWasSuccessful {
                path: result.archive.clone(),
                target: result.target.clone(),
                files: result.files,
                size_bytes: result.bytes,
            })
            .await;
            if !disable_notifications {
                notifier.restore_finished(&result).await;
            }
            for entry in &result.entries {
                if entry.is_database && entry.name != "database.sqlite" {
                    console.line(format!(
                        "Database dump extracted to {}. Apply it with your database tool (mysql, psql, or mongorestore).",
                        entry.destination.display()
                    ));
                }
            }
            console.line(format!(
                "Restore complete: {} file(s), {} bytes restored from {} to {}.",
                result.files,
                result.bytes,
                result.archive.display(),
                result.target.display()
            ));
            Ok(())
        }
        Err(error) => {
            let message = error.to_string();
            dispatch(RestoreHasFailed {
                error: message.clone(),
            })
            .await;
            if !disable_notifications {
                notifier.restore_failed(&message).await;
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
        console.line(format!(
            "{} ({} bytes)",
            sanitize_for_terminal(&b.path.display().to_string()),
            b.size_bytes
        ));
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
    let report = backup.check_health();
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

#[cfg(test)]
mod tests {
    use super::sanitize_for_terminal;

    #[test]
    fn security_listing_names_cannot_drive_the_terminal() {
        let evil = "a.txt\x1b[2J\r\nforged (0 bytes)\x07\u{202e}b.txt";
        let clean = sanitize_for_terminal(evil);
        assert!(!clean.chars().any(char::is_control), "{clean:?}");
        assert!(!clean.contains('\x1b') && !clean.contains('\n'));
        assert_eq!(sanitize_for_terminal("sub/b.txt"), "sub/b.txt");
    }
}
