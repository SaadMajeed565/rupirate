# rupirate-backup

App and database backups to local disk, for Laravel Rust.

You zip your app's files and a database dump into a timestamped archive, copy it to every destination, prune old archives with Spatie's retention strategy, and check backup health with `backup:monitor`. It is inspired by Spatie `spatie/laravel-backup` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- Zip archives of your files plus a database dump (SQLite, MySQL, PostgreSQL, MongoDB).
- Multiple local destinations: the archive is written once, then copied to the rest.
- Spatie's default cleanup strategy: keep all, then daily, weekly, monthly, yearly, plus a storage cap; the newest backup is never deleted.
- `backup:monitor` health checks: newest backup age, total size limits, destination reachable.
- AES-256 archive encryption with `BACKUP_ARCHIVE_PASSWORD`, and optional post-write verification.
- Events for success, failure, and health, with mail and Slack notifications.
- `backup:run` flags: `--only-db`, `--only-files`, `--filename`, `--filename-suffix`, `--exclude`, `--destination-path`, `--disable-notifications`.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["backup"] }
```

```bash
# Or with cargo:
cargo add rupirate --features backup
```

Examples use the facade paths (`rupirate::backup::`). If you installed the crate directly, use `rupirate_backup::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-backup = "0.2.1"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-backup = { path = "../rupirate-backup" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::backup::BackupServiceProvider);
})
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use laravel::container::Inject;
use rupirate::backup::Backup;

async fn nightly_backup(backup: Inject<Backup>) -> laravel::Result<()> {
    let result = backup.run()?;
    println!("Backup: {} ({} files)", result.path.display(), result.files);
    Ok(())
}
```

Schedule it in your app (a daily cron calling `./app backup:run`,
a daily `./app backup:clean`, and a daily `./app backup:monitor`).

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `BACKUP_NAME` | `backup` | Archive filename prefix |
| `BACKUP_SOURCES` | `storage/app` | Comma-separated paths to include |
| `BACKUP_EXCLUDE` | _(empty)_ | Comma-separated paths inside sources to leave out |
| `BACKUP_DESTINATION` | `storage/app/backups` | Comma-separated directories archives are written to |
| `BACKUP_KEEP_DAYS` | `7` | Keep all backups for this many days |
| `BACKUP_KEEP_DAILY_DAYS` | `16` | Then keep one backup per day for this many days |
| `BACKUP_KEEP_WEEKLY_WEEKS` | `8` | Then one per week for this many weeks |
| `BACKUP_KEEP_MONTHLY_MONTHS` | `4` | Then one per month for this many months |
| `BACKUP_KEEP_YEARLY_YEARS` | `2` | Then one per year for this many years |
| `BACKUP_MAX_STORAGE_MB` | `5000` | Then delete oldest until under this many MB (`0` disables) |
| `BACKUP_COMPRESSION_LEVEL` | `9` | Deflate level for the zip archive, 0-9 |
| `BACKUP_ARCHIVE_PASSWORD` | _(empty)_ | AES archive password (empty disables encryption) |
| `BACKUP_ENCRYPTION` | `default` | `none`, `default`, `aes128`, `aes192`, `aes256` |
| `BACKUP_VERIFY` | `false` | Re-open the archive and check every entry after writing |
| `BACKUP_TEMP_DIR` | _(empty)_ | Directory for temporary dump files |
| `BACKUP_IGNORE_UNREADABLE_DIRS` | `false` | Skip unreadable files instead of failing |
| `BACKUP_INCLUDE_DATABASE` | `true` | Include a database dump |
| `BACKUP_EXCLUDE_TABLES` | `sessions` | Tables whose rows are emptied in the archived copy |
| `DATABASE_URL` | _(empty)_ | Database to dump |
| `BACKUP_MONITOR_MAX_AGE_DAYS` | `1` | Newest backup older than this is unhealthy |
| `BACKUP_MONITOR_MAX_STORAGE_MB` | `5000` | Total size above this is unhealthy (`0` disables) |
| `BACKUP_MONITOR_MIN_STORAGE_MB` | `0` | Total size below this is unhealthy (`0` disables) |
| `BACKUP_NOTIFICATION_MAIL_TO` | _(empty)_ | Mail address notified about backups |
| `BACKUP_SLACK_WEBHOOK_URL` | _(empty)_ | Slack incoming-webhook URL notified about backups |
| `BACKUP_NOTIFY_ON_SUCCESS` | `false` | Also notify about successes and healthy monitor runs |

## Documentation

Full guide: [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-backup/DOCUMENTATION.md).

## Limitations

- Destinations are local directories only; remote disks (S3 and similar) are not supported yet.
- MySQL, PostgreSQL, and MongoDB dumps need their native CLI tools (`mysqldump`, `pg_dump`, `mongodump`) installed; a missing binary fails the backup.
- PostgreSQL excludes listed tables entirely (no data-only exclusion in the dumper); MySQL and SQLite empty only their rows.
- Encrypted archives hide contents but not entry names, and a lost archive password cannot be recovered.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-backup/LICENSE).
