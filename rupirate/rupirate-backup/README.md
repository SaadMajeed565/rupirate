# rupirate-backup

[![crates.io](https://img.shields.io/crates/v/rupirate-backup.svg)](https://crates.io/crates/rupirate-backup)
[![downloads](https://img.shields.io/crates/d/rupirate-backup.svg)](https://crates.io/crates/rupirate-backup)
[![license](https://img.shields.io/crates/l/rupirate-backup.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-backup/LICENSE)
[![docs.rs](https://docs.rs/rupirate-backup/badge.svg)](https://docs.rs/rupirate-backup)

App and database backups to local disk, for Laravel Rust. You zip your app's files and a database dump into a timestamped archive, copy it to every destination, prune old archives with a retention strategy that thins daily, weekly, monthly, and yearly, check backup health with `backup:monitor` so a silently stopped backup run gets caught, and restore an archive back with `backup:restore`: verified in full first, and never overwriting existing files without an explicit `--force`.

## Features

- Zip archives of your files plus a database dump (SQLite, MySQL, PostgreSQL, MongoDB), written with owner-only permissions.
- Multiple local destinations: the archive is written once, then copied to the rest.
- Retention cleanup: keep all, then one per day, per week, per month, per year, plus a storage cap. The newest backup is never deleted.
- `backup:monitor` health checks: newest backup age, total size limits, destination reachable, with a failing exit code when unhealthy.
- AES archive encryption with `BACKUP_ARCHIVE_PASSWORD` (AES-256 by default), and optional post-write verification of every checksum.
- Live session ids kept out of the archive: `sessions` table rows are emptied in the archived copy by default.
- Events for success, failure, cleanup, and health, with mail and Slack notifications.
- `backup:run` flags: `--only-db`, `--only-files`, `--filename`, `--filename-suffix`, `--exclude`, `--destination-path`, `--disable-notifications`.
- Restore with `backup:restore`: the archive is verified entry by entry before anything is written, existing files are refused without `--force`, and `--list` and `--dry-run` show the contents and the plan while writing nothing. Files and the SQLite database restore in place or to a `--target` directory; MySQL, PostgreSQL, and MongoDB dumps are extracted for their own tools to apply.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["backup"] }
```

```bash
# Or with cargo:
cargo add rupirate --features backup
```

Or install the crate directly:

```toml
[dependencies]
rupirate-backup = "0.4.0"
```

Examples use the facade paths (`rupirate::backup::...`). If you installed the crate directly, use `rupirate_backup::...` instead.

Register the provider in your application:

```rust
use laravel::Application;
use rupirate::backup::BackupServiceProvider;

fn register_provider() {
    Application::configure().with_providers(|providers| {
        providers.add(BackupServiceProvider);
    });
}
```

The provider registers the `Backup` and `Notifier` services and the `backup:run`, `backup:restore`, `backup:clean`, `backup:list`, and `backup:monitor` commands. The package needs no migrations and no database tables of its own.

## Quick Start

This example is a small shop app. Its uploads live in `storage/app`, its database is SQLite, and its archives go to `storage/app/backups`:

```bash
BACKUP_NAME=shop
BACKUP_SOURCES=storage/app
BACKUP_DESTINATION=storage/app/backups
DATABASE_URL=sqlite://database/database.sqlite
```

```bash
cargo run -- backup:run
# Backup complete: storage/app/backups/shop-20261208-013000.zip (42 files, 183204 bytes).

cargo run -- backup:list
# storage/app/backups/shop-20261208-013000.zip (183204 bytes)

cargo run -- backup:monitor
# Backups are healthy: 1 backup(s), 183204 bytes total.
```

You restore that archive the same way. A dry run shows the plan and writes nothing, and replacing existing files takes an explicit `--force`:

```bash
cargo run -- backup:restore storage/app/backups/shop-20261208-013000.zip --dry-run
cargo run -- backup:restore storage/app/backups/shop-20261208-013000.zip --force
# Restore complete: 42 file(s), 512340 bytes restored from storage/app/backups/shop-20261208-013000.zip to storage/app.
```

You run the same backup from code by injecting the service:

```rust
use laravel::container::Inject;
use rupirate::backup::Backup;

async fn nightly_backup(backup: Inject<Backup>) -> laravel::Result<()> {
    let result = backup.run()?;
    println!(
        "Backup: {} ({} files, {} bytes)",
        result.path.display(),
        result.files,
        result.size_bytes
    );
    Ok(())
}
```

Schedule `backup:run`, `backup:clean`, and `backup:monitor` daily in your app's scheduler or cron, with the monitor after the backup.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `BACKUP_NAME` | `backup` | Archive filename prefix. |
| `BACKUP_SOURCES` | `storage/app` | Comma-separated paths to include. |
| `BACKUP_EXCLUDE` | empty | Comma-separated paths inside the sources to leave out. |
| `BACKUP_DESTINATION` | `storage/app/backups` | Comma-separated directories archives are written to. |
| `BACKUP_KEEP_DAYS` | `7` | Keep all backups for this many days. |
| `BACKUP_KEEP_DAILY_DAYS` | `16` | Then keep one backup per day for this many days. |
| `BACKUP_KEEP_WEEKLY_WEEKS` | `8` | Then one per week for this many weeks. |
| `BACKUP_KEEP_MONTHLY_MONTHS` | `4` | Then one per month for this many months. |
| `BACKUP_KEEP_YEARLY_YEARS` | `2` | Then one per year for this many years. |
| `BACKUP_MAX_STORAGE_MB` | `5000` | Then delete the oldest until under this many MB. `0` disables the cap. |
| `BACKUP_COMPRESSION_LEVEL` | `9` | Deflate level for the zip archive, 0 to 9. `0` stores entries uncompressed. |
| `BACKUP_ARCHIVE_PASSWORD` | empty | AES archive password. Empty disables encryption. |
| `BACKUP_ENCRYPTION` | `default` | `none`, `default`, `aes128`, `aes192`, or `aes256`. |
| `BACKUP_VERIFY` | `false` | Re-open the archive and check every entry after writing. |
| `BACKUP_TEMP_DIR` | empty | Directory for temporary dump files. Empty uses the system temp directory. |
| `BACKUP_IGNORE_UNREADABLE_DIRS` | `false` | Skip unreadable files instead of failing. |
| `BACKUP_INCLUDE_DATABASE` | `true` | Include a database dump. |
| `BACKUP_EXCLUDE_TABLES` | `sessions` | Tables whose rows are emptied in the archived copy. |
| `DATABASE_URL` | empty | The database to dump. |
| `BACKUP_MONITOR_MAX_AGE_DAYS` | `1` | Newest backup older than this is unhealthy. |
| `BACKUP_MONITOR_MAX_STORAGE_MB` | `5000` | Total size above this is unhealthy. `0` disables the check. |
| `BACKUP_MONITOR_MIN_STORAGE_MB` | `0` | Total size below this is unhealthy. `0` disables the check. |
| `BACKUP_NOTIFICATION_MAIL_TO` | empty | Mail address notified about backups. |
| `BACKUP_SLACK_WEBHOOK_URL` | empty | Slack incoming-webhook URL notified about backups. |
| `BACKUP_NOTIFY_ON_SUCCESS` | `false` | Also notify about successes and healthy monitor runs. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-backup/DOCUMENTATION.md) for the full guide: running backups, restoring them, database dumps, destinations, encryption, cleanup, monitoring, notifications, events, and the API reference.

## Limitations

- Destinations are local directories only. Remote disks such as S3 are not supported. Mount remote storage locally, and keep at least one destination off the machine that runs the app.
- MySQL, PostgreSQL, and MongoDB dumps need their native CLI tools (`mysqldump`, `pg_dump`, `mongodump`) installed. A missing binary fails the backup.
- PostgreSQL excludes listed tables entirely. MySQL and SQLite empty only their rows.
- Encrypted archives hide contents but not entry names, and a lost archive password cannot be recovered.
- Restore merges into the target and never deletes files the archive does not hold. A SQLite database restores in place; MySQL, PostgreSQL, and MongoDB dumps are extracted for `mysql`, `psql`, or `mongorestore` to apply, not applied to a live server by this package. With several configured sources, restore needs an explicit `--target`, because the archive does not record which source each file came from.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-backup/LICENSE).
