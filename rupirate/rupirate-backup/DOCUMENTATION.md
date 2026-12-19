# rupirate-backup

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Commands](#commands)
- [Running a Backup](#running-a-backup)
  - [Running only the database or only the files](#running-only-the-database-or-only-the-files)
  - [Custom filenames](#custom-filenames)
  - [Excluding paths for one run](#excluding-paths-for-one-run)
  - [Writing to a different destination](#writing-to-a-different-destination)
- [Database Dumps](#database-dumps)
  - [SQLite](#sqlite)
  - [MySQL and PostgreSQL](#mysql-and-postgresql)
  - [MongoDB](#mongodb)
  - [Excluding tables from the dump](#excluding-tables-from-the-dump)
- [Backup Destinations](#backup-destinations)
- [Excluding Files](#excluding-files)
- [Archive Encryption](#archive-encryption)
- [Verifying an Archive](#verifying-an-archive)
- [Cleaning Up Old Backups](#cleaning-up-old-backups)
  - [The default strategy](#the-default-strategy)
  - [Writing your own strategy](#writing-your-own-strategy)
- [Monitoring Backup Health](#monitoring-backup-health)
- [Notifications](#notifications)
  - [Mail notifications](#mail-notifications)
  - [Slack notifications](#slack-notifications)
- [Events](#events)
- [Listing Backups](#listing-backups)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Backup](#backup)
  - [RunOptions and result types](#runoptions-and-result-types)
  - [BackupArchive](#backuparchive)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-backup` zips your app's files and a database dump into a timestamped archive, copies it to every destination you configure, prunes old archives, and tells you when a backup is missing or unhealthy. A backup that quietly omits the database, or a run that silently stopped weeks ago, is worse than a loud failure, so this package fails loudly in both cases.

The package has five moving parts:

- `Backup` in `src/backup.rs` runs backups, lists archives, and cleans up old ones.
- `DefaultStrategy` in `src/cleanup.rs` decides which old archives to delete.
- `HealthReport` in `src/monitor.rs` answers whether your backups are healthy.
- `Notifier` in `src/notifications.rs` sends mail and Slack notifications.
- `BackupArchive` in `src/archive.rs` reads a finished archive back, entry by entry.

One run flows like this:

```mermaid
flowchart LR
    S[Source files] --> Z[Zip archive]
    D[Database dump] --> Z
    Z --> F[First destination]
    F --> O[Other destinations]
    F --> M[backup:monitor]
    F --> C[backup:clean]
```

This guide uses one example throughout: a small shop app. Its name is `shop`, its uploads and invoices live in `storage/app`, its database is SQLite at `database/database.sqlite`, and its archives go to `storage/app/backups`. You set its name with `BACKUP_NAME=shop`, so its archives are named `shop-20261208-013000.zip`. Swap in your own paths. The flow stays the same.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["backup"] }
```

```bash
# Or with cargo:
cargo add rupirate --features backup
```

Or install the crate directly:

```toml
[dependencies]
rupirate-backup = "0.3.1"
```

Examples in this guide use the facade paths (`rupirate::backup::...`). If you installed the crate directly, use `rupirate_backup::...` instead. Everything else is identical.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::backup::BackupServiceProvider;

fn register_provider() {
    Application::configure().with_providers(|providers| {
        providers.add(BackupServiceProvider);
    });
}
```

The provider registers the `Backup` service, the `Notifier` service, and the four commands. The package needs no migrations and no database tables of its own.

## Getting Started

Set the shop's configuration in your environment:

```bash
BACKUP_NAME=shop
BACKUP_SOURCES=storage/app
BACKUP_DESTINATION=storage/app/backups
DATABASE_URL=sqlite://database/database.sqlite
```

You run your first backup from the command line:

```bash
cargo run -- backup:run
# Backup complete: storage/app/backups/shop-20261208-013000.zip (42 files, 183204 bytes).
```

You list what you have, and you check its health:

```bash
cargo run -- backup:list
# storage/app/backups/shop-20261208-013000.zip (183204 bytes)

cargo run -- backup:monitor
# Backups are healthy: 1 backup(s), 183204 bytes total.
```

Schedule the three recurring commands in your app's scheduler or cron. Run the backup daily, clean up daily, and monitor daily, at different times so the monitor runs after the backup. For example, clean at 01:00, run at 01:30, and monitor at 03:00.

## Commands

The commands live in `src/commands.rs` and are registered by the provider:

| Command | What it does |
|---|---|
| `backup:run` | Zip the sources and the database dump into a new archive on every destination. |
| `backup:clean` | Delete old archives by the retention strategy, once per destination. |
| `backup:list` | List every archive on every destination, newest first, with sizes. |
| `backup:monitor` | Check backup health. Exits with an error when unhealthy. |

`backup:run` takes these flags:

| Flag | Effect |
|---|---|
| `--only-db` | Back up only the database, skipping the files. |
| `--only-files` | Back up only the files, skipping the database. |
| `--filename <name>` | Name the archive. A plain filename ending in `.zip`. |
| `--filename-suffix <suffix>` | Append a suffix to the default name, before `.zip`. |
| `--exclude <path>` | Leave a path out of this run. Repeatable. |
| `--destination-path <dir>` | Write to this directory instead of the configured destinations. |
| `--disable-notifications` | Skip mail and Slack notifications for this run. |

## Running a Backup

`backup:run` zips every configured source plus a database dump into one archive in the first destination, then copies the archive to the other destinations. You run the same backup from code by injecting the `Backup` service:

```rust
use laravel::container::Inject;
use rupirate::backup::Backup;

async fn nightly(backup: Inject<Backup>) -> laravel::Result<()> {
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

The result is a `BackupResult` with `path`, `size_bytes`, and `files`. The archive is written with owner-only permissions (`0600` on Unix), because it contains your database. A failed run deletes its half-written archive, so a failed backup never looks like a successful one in `backup:list`.

Two runs in the same second do not overwrite each other. The second archive gets a `-2` suffix, as in `shop-20261208-013000-2.zip`.

### Running only the database or only the files

You back up just the database with `--only-db`, and just the files with `--only-files`:

```bash
cargo run -- backup:run --only-db
cargo run -- backup:run --only-files
```

You cannot combine the two flags. The command fails if you do. The same options exist on the `RunOptions` struct in `src/backup.rs` when you run a backup from code:

```rust
use laravel::container::Inject;
use rupirate::backup::{Backup, RunOptions};

async fn database_only(backup: Inject<Backup>) -> laravel::Result<()> {
    let result = backup.run_with(&RunOptions {
        only_db: true,
        ..Default::default()
    })?;
    println!("Database backup: {}", result.path.display());
    Ok(())
}
```

**Warning:** the monitor does not distinguish a full backup from a partial one. An `--only-db` archive cannot restore your files, and an `--only-files` archive cannot restore your database. Schedule full backups for recovery, and use partial backups only for extra copies.

### Custom filenames

You name the archive with `--filename`, or append a suffix to the default name with `--filename-suffix`:

```bash
cargo run -- backup:run --filename before-deploy.zip
cargo run -- backup:run --filename-suffix=-extra
```

The custom name must be a plain filename ending in `.zip`: no directories and no `..`. A suffix starting with a dash needs the `=` form, as shown above, so the argument parser does not read it as a flag. The same options exist as `filename` and `filename_suffix` on `RunOptions`:

```rust
use laravel::container::Inject;
use rupirate::backup::{Backup, RunOptions};

async fn named_backup(backup: Inject<Backup>) -> laravel::Result<()> {
    let result = backup.run_with(&RunOptions {
        filename: Some("before-deploy.zip".to_string()),
        ..Default::default()
    })?;
    assert!(result.path.ends_with("before-deploy.zip"));
    Ok(())
}
```

### Excluding paths for one run

You leave paths out of a single run with `--exclude`, which you can repeat:

```bash
cargo run -- backup:run --exclude storage/logs --exclude storage/debugbar
```

The paths are relative to their source root, and they match files or whole directories. The same option exists as `exclude` on `RunOptions`. Configured exclusions from `BACKUP_EXCLUDE` still apply on top.

### Writing to a different destination

You write one backup somewhere else with `--destination-path`:

```bash
cargo run -- backup:run --destination-path=/mnt/usb/backups
```

The archive goes only to that directory for this run. The configured destinations are ignored. The same option exists as `destination_override` on `RunOptions`.

## Database Dumps

You include a database dump with `BACKUP_INCLUDE_DATABASE=true`, the default, and point the package at your database with `DATABASE_URL`. The dump code is in `src/database.rs`. The dump is zipped together with your files. A dump that cannot be produced fails the backup: a backup that quietly omits the database is worse than a backup that fails loudly.

### SQLite

You back up a SQLite database by pointing `DATABASE_URL` at its file:

```bash
DATABASE_URL=sqlite://database/database.sqlite
```

The package copies the file and zips it as `database.sqlite`. A `:memory:` database is skipped, because there is no file to copy. A configured file that does not exist fails the backup, so a typo in the path cannot produce a database-less archive. A symlinked database file is followed, because the path comes from your own configuration.

### MySQL and PostgreSQL

You back up MySQL or PostgreSQL through their native tools:

```bash
DATABASE_URL=mysql://user:password@127.0.0.1:3306/shop
DATABASE_URL=postgres://user:password@127.0.0.1:5432/shop
```

The dump is zipped as `db-dumps/mysql-shop.sql` or `db-dumps/postgres-shop.sql`. The tools (`mysqldump`, `pg_dump`) must be installed on the machine running the backup. A missing binary or a failed connection fails the backup. Passwords travel through the `MYSQL_PWD` and `PGPASSWORD` environment variables, so they never appear in a process listing.

### MongoDB

You back up MongoDB the same way, with `mongodump`:

```bash
DATABASE_URL=mongodb://127.0.0.1:27017/shop
```

The dump is zipped as `db-dumps/mongo-shop.archive`, a single-file archive you restore with `mongorestore --archive=`. The `mongodump` binary must be installed. MongoDB's tool offers no environment variable for the password, so the password travels as a `--password` argument. That is a limitation of the tool, documented in `src/database.rs`.

### Excluding tables from the dump

You empty tables in the archived copy with `BACKUP_EXCLUDE_TABLES`. The default is `sessions`: a backup holding live session ids hands out usable login cookies. The live database is never modified. The exclusion runs on a temporary copy, which is deleted after zipping.

```bash
BACKUP_EXCLUDE_TABLES=sessions,cache
```

Set the value empty to archive the whole database:

```bash
BACKUP_EXCLUDE_TABLES=
```

The three drivers exclude differently, because their tools differ. SQLite empties the table in the copy and keeps its structure. MySQL dumps the structure but no rows for the table. PostgreSQL omits the table entirely, because its dumper has no data-only exclusion. You recreate the empty table with migrations on restore. All three keep live sessions out of the archive, which is the point. Tables that do not exist are skipped, so the exclusion never breaks a backup of an app without that table. A table name must start with a letter or underscore and contain only letters, digits, and underscores. Anything else fails the backup.

## Backup Destinations

You configure destinations with `BACKUP_DESTINATION`. It holds one directory, or several separated by commas:

```bash
BACKUP_DESTINATION=storage/app/backups
BACKUP_DESTINATION=storage/app/backups,/mnt/nas/backups
```

The archive is written to the first destination, then copied to the rest. Every copy gets owner-only permissions (`0600` on Unix), like the original. If a copy fails, the package still tries the other destinations, then reports the failure. The archive stays on the destinations that worked.

Destinations are local directories only. A remote disk such as S3 is not supported. Mount the remote storage locally if you need it, and keep at least one destination off the machine that runs the app. A backup that lives only on the disk it protects is not a backup strategy.

## Excluding Files

You leave paths out of every backup with `BACKUP_EXCLUDE`:

```bash
BACKUP_EXCLUDE=logs,cache/data
```

The paths are relative to their source root, and they match files or whole directories. You add more exclusions for one run with `--exclude`. See [Excluding paths for one run](#excluding-paths-for-one-run).

Three exclusions always apply, whatever you configure. The destination directories are never backed up, so the archive being written cannot end up inside itself. A source that sits inside a destination is skipped with a warning, for the same reason. Symlinks are never followed, inside sources or at the top level, so a planted link cannot pull a file from outside the source tree, or the live database, into the archive.

You can also tell the package to skip files and directories it cannot read, instead of failing the whole backup:

```bash
BACKUP_IGNORE_UNREADABLE_DIRS=true
```

Use this only when you know the unreadable paths hold nothing you need to restore. The default is `false`, so a permission problem fails loudly.

## Archive Encryption

You encrypt the archive with a password:

```bash
BACKUP_ARCHIVE_PASSWORD=a-long-random-password
BACKUP_ENCRYPTION=default
```

Encryption runs only when a password is set. `BACKUP_ENCRYPTION` takes `none`, `default`, `aes128`, `aes192`, or `aes256`. `default` means AES-256. Any other value fails the backup with a clear error. A contradictory pair also fails instead of writing a plaintext archive you believe is encrypted: an explicit AES mode with an empty password, or a password with `BACKUP_ENCRYPTION=none`. The password is never written to a log or an error message.

Entry names stay visible in an encrypted archive. Only the contents are encrypted. You read an archive back with `BackupArchive` in `src/archive.rs`:

```rust
use std::path::Path;
use rupirate::backup::BackupArchive;

fn read_the_database(path: &Path) -> laravel::Result<Vec<u8>> {
    let archive = BackupArchive::open(path);
    let names = archive.entry_names()?;
    assert!(names.iter().any(|name| name == "database.sqlite"));
    archive.read_decrypt("database.sqlite", b"a-long-random-password")
}
```

`read` and `read_decrypt` refuse entries over 512 MB instead of loading them into memory. Extract a larger archive with a zip tool.

**Warning:** keep the password somewhere safe, separate from the backups. A backup whose password is lost cannot be opened by anyone, including you.

## Verifying an Archive

You verify each archive right after it is written with `BACKUP_VERIFY=true`. The package re-opens the archive and reads every entry to the end, which checks every checksum. A truncated or corrupt archive fails the run instead of sitting undetected until the day you need it. Encrypted archives are verified with their password. An archive with zero entries fails verification, because an empty archive protects nothing.

```bash
BACKUP_VERIFY=true
```

Verification reads the whole archive once more, so it costs time proportional to the archive size. Turn it on for nightly backups, and off for large manual ones if the extra read is too slow.

## Cleaning Up Old Backups

You delete old backups with `backup:clean`. It applies the retention strategy once per destination, so a backup copied to two destinations is kept or deleted on each one independently:

```bash
cargo run -- backup:clean
# Deleted 3 old backup(s).
```

You run the same cleanup from code with `backup.clean()`, which returns how many archives it removed.

### The default strategy

The default strategy is `DefaultStrategy` in `src/cleanup.rs`. It works like this, newest first:

| Rule | What happens |
|---|---|
| 1 | The newest backup is never deleted, whatever its size or age. |
| 2 | All backups are kept for `BACKUP_KEEP_DAYS` days (default 7). |
| 3 | After that, one backup per day is kept for `BACKUP_KEEP_DAILY_DAYS` days (default 16). |
| 4 | After that, one backup per week is kept for `BACKUP_KEEP_WEEKLY_WEEKS` weeks (default 8). |
| 5 | After that, one backup per month is kept for `BACKUP_KEEP_MONTHLY_MONTHS` months (default 4). |
| 6 | After that, one backup per year is kept for `BACKUP_KEEP_YEARLY_YEARS` years (default 2). |
| 7 | After that, the oldest backups are deleted until total storage is under `BACKUP_MAX_STORAGE_MB` megabytes (default 5000; `0` disables the cap). |

You tune the numbers in the environment:

```bash
BACKUP_KEEP_DAYS=7
BACKUP_KEEP_DAILY_DAYS=16
BACKUP_KEEP_WEEKLY_WEEKS=8
BACKUP_KEEP_MONTHLY_MONTHS=4
BACKUP_KEEP_YEARLY_YEARS=2
BACKUP_MAX_STORAGE_MB=5000
```

Setting a period to `0` skips it: with `BACKUP_KEEP_DAYS=0`, backups older than today fall straight into the daily rule. Months are calendar months, so 31 March minus one month is 28 February (29 in a leap year). Huge values are safe. The strategy saturates instead of overflowing.

### Writing your own strategy

You replace the strategy by implementing `CleanupStrategy` in `src/cleanup.rs` and passing it to `Backup::clean_with`:

```rust
use std::path::PathBuf;

use laravel::container::Inject;
use rupirate::backup::{Backup, BackupFile, CleanupStrategy};

pub struct KeepOnlyTheNewest;

impl CleanupStrategy for KeepOnlyTheNewest {
    fn backups_to_delete(&self, backups: &[BackupFile]) -> Vec<PathBuf> {
        // Backups arrive newest first. Keep the first, delete the rest.
        backups.iter().skip(1).map(|backup| backup.path.clone()).collect()
    }
}

async fn clean_with_own_strategy(backup: Inject<Backup>) -> laravel::Result<()> {
    let removed = backup.clean_with(&KeepOnlyTheNewest)?;
    println!("Deleted {removed} old backup(s).");
    Ok(())
}
```

Your strategy receives one destination's backups at a time, newest first, and returns the paths to delete. Each `BackupFile` carries `path`, `created_at`, and `size_bytes`. Only paths the destination actually listed are ever deleted, so a strategy cannot delete files outside the backup destinations.

## Monitoring Backup Health

You check backup health with `backup:monitor`. The checks are in `src/monitor.rs`. It checks every destination on its own and reports every failed check at once:

```bash
cargo run -- backup:monitor
# Backups are healthy: 4 backup(s), 183204 bytes total.
```

The checks are:

| Check | Fails when | Env var |
|---|---|---|
| Destination reachable | A destination directory cannot be created or is not writable. | none |
| Newest backup age | The newest backup on a destination is older than the limit. | `BACKUP_MONITOR_MAX_AGE_DAYS` (default 1) |
| Maximum storage | All backups on a destination together exceed the limit. | `BACKUP_MONITOR_MAX_STORAGE_MB` (default 5000; `0` disables) |
| Minimum storage | All backups on a destination together are below the limit. | `BACKUP_MONITOR_MIN_STORAGE_MB` (default 0; `0` disables) |

No destination configured at all is unhealthy too, and so is a destination with no backups at all. The command exits with an error when the backups are unhealthy, so your scheduler or alerting catches a backup run that silently stopped. A fresh backup that is too small also fails: the minimum-size check catches a run that produced a near-empty archive.

You read the same report from code:

```rust
use laravel::container::Inject;
use rupirate::backup::Backup;

async fn check_health(backup: Inject<Backup>) -> laravel::Result<()> {
    let report = backup.check_health();
    if report.healthy {
        println!(
            "Backups are healthy: {} backup(s), {} bytes total.",
            report.total_count, report.total_size_bytes
        );
    } else {
        for failure in &report.failures {
            println!("Unhealthy: {failure}");
        }
    }
    Ok(())
}
```

The report is a `HealthReport` with `healthy`, `failures`, `newest`, `total_count`, and `total_size_bytes`. A backup copied to two destinations counts once per destination, and the newest backup on each destination must be fresh enough. `backup.monitor(&MonitorConfig)` runs the same checks with limits you supply in code.

## Notifications

You get notified about backups through mail and Slack. The notifier is in `src/notifications.rs`. Failures and unhealthy backups are always notified when a channel is configured. Successes, cleanups, and healthy monitor runs are notified only when `BACKUP_NOTIFY_ON_SUCCESS=true`:

```bash
BACKUP_NOTIFICATION_MAIL_TO=ops@example.com
BACKUP_SLACK_WEBHOOK_URL=https://hooks.slack.com/services/T0/B0/XXXX
BACKUP_NOTIFY_ON_SUCCESS=false
```

A notification never fails a backup. A mail server that is down or a webhook that rejects the message is logged as a warning, and the backup still reports success. One run can skip notifications with `--disable-notifications`.

### Mail notifications

You set the recipient with `BACKUP_NOTIFICATION_MAIL_TO`. The package sends a plain-text mail through the framework mailer, with a subject like `Backup failed` and a body naming the archive or the error. Leave the address empty to disable mail notifications. The mail is queued, so a queue worker delivers it, or the sync connection delivers it right away.

### Slack notifications

You set the webhook with `BACKUP_SLACK_WEBHOOK_URL`. The package posts a plain-text message to the incoming webhook. The URL must start with `https://`. Anything else is rejected without sending. The URL is a secret: it is never logged, and the notifier's debug output redacts it. Leave the URL empty to disable Slack notifications.

## Events

The commands dispatch events, in `src/events.rs`, that your application listens for with `#[listener]`. A failing listener is logged, never allowed to turn a successful backup into a failed command.

| Event | When it fires | Fields |
|---|---|---|
| `BackupZipWasCreated` | The archive is written and copied to every destination, just before `BackupWasSuccessful`. | `path` |
| `BackupWasSuccessful` | A backup finished. | `path`, `files`, `size_bytes` |
| `BackupHasFailed` | A backup failed. | `error` |
| `CleanupWasSuccessful` | A cleanup finished. | `removed` |
| `CleanupHasFailed` | A cleanup failed. | `error` |
| `HealthyBackupWasFound` | The monitor found every backup healthy. | `total_count`, `total_size_bytes` |
| `UnhealthyBackupWasFound` | The monitor found an unhealthy backup. | `failures` |

```rust
use laravel::event::{listener, Event};
use rupirate::backup::BackupHasFailed;

#[listener]
async fn alert_on_failed_backup(event: Event<BackupHasFailed>) -> laravel::Result<()> {
    eprintln!("Backup failed: {}", event.error);
    Ok(())
}
```

`BackupZipWasCreated` fires after the archive reaches every destination, just before `BackupWasSuccessful`. Use it to record or inspect the finished archive.

**Note:** events fire from the commands. Calling `backup.run()` from your own code returns the result directly and dispatches no events or notifications.

## Listing Backups

You list existing backups with `backup:list`. It shows every archive on every destination, newest first, with its size:

```bash
cargo run -- backup:list
# storage/app/backups/shop-20261208-013000.zip (183204 bytes)
# storage/app/backups/shop-20261207-013000.zip (181990 bytes)
```

You list from code with `Backup::list`, which returns `BackupFile` structs, or `Backup::list_in` for one destination:

```rust
use laravel::container::Inject;
use rupirate::backup::Backup;

async fn list_backups(backup: Inject<Backup>) -> laravel::Result<()> {
    for file in backup.list() {
        println!("{} ({} bytes)", file.path.display(), file.size_bytes);
    }
    Ok(())
}
```

A symlink named `x.zip` never appears in the list, so cleaning cannot follow it outside the destination.

## Configuration

The config struct is `BackupConfig` in `src/config.rs`. Every setting is an env var, read when the provider's config hook runs. You override the section in `src/config/` like any other config section.

| Env var | Default | Effect |
|---|---|---|
| `BACKUP_NAME` | `backup` | Archive filename prefix. |
| `BACKUP_SOURCES` | `storage/app` | Comma-separated paths to include, relative to the app base or absolute. |
| `BACKUP_EXCLUDE` | empty | Comma-separated paths inside the sources to leave out. |
| `BACKUP_DESTINATION` | `storage/app/backups` | Comma-separated directories archives are written to. |
| `BACKUP_KEEP_DAYS` | `7` | Keep all backups for this many days. |
| `BACKUP_KEEP_DAILY_DAYS` | `16` | Then keep one backup per day for this many days. |
| `BACKUP_KEEP_WEEKLY_WEEKS` | `8` | Then one per week for this many weeks. |
| `BACKUP_KEEP_MONTHLY_MONTHS` | `4` | Then one per month for this many months. |
| `BACKUP_KEEP_YEARLY_YEARS` | `2` | Then one per year for this many years. |
| `BACKUP_MAX_STORAGE_MB` | `5000` | Then delete the oldest until under this many MB. `0` disables the cap. |
| `BACKUP_COMPRESSION_LEVEL` | `9` | Deflate level for the zip archive, 0 to 9. |
| `BACKUP_ARCHIVE_PASSWORD` | empty | AES archive password. Empty disables encryption. |
| `BACKUP_ENCRYPTION` | `default` | `none`, `default`, `aes128`, `aes192`, or `aes256`. `default` means AES-256. Only applies when a password is set. |
| `BACKUP_VERIFY` | `false` | Re-open the archive and check every entry's checksum after writing. |
| `BACKUP_TEMP_DIR` | empty | Directory for temporary dump files. Empty uses the system temp directory. |
| `BACKUP_IGNORE_UNREADABLE_DIRS` | `false` | Skip unreadable files and directories instead of failing. |
| `BACKUP_INCLUDE_DATABASE` | `true` | Include a database dump. |
| `BACKUP_EXCLUDE_TABLES` | `sessions` | Tables whose rows are emptied in the archived copy. Empty archives the whole database. |
| `DATABASE_URL` | empty | The database to dump. |
| `BACKUP_MONITOR_MAX_AGE_DAYS` | `1` | Newest backup older than this many days is unhealthy. |
| `BACKUP_MONITOR_MAX_STORAGE_MB` | `5000` | Total size above this many MB is unhealthy. `0` disables the check. |
| `BACKUP_MONITOR_MIN_STORAGE_MB` | `0` | Total size below this many MB is unhealthy. `0` disables the check. |
| `BACKUP_NOTIFICATION_MAIL_TO` | empty | Mail address notified about backups. Empty disables mail. |
| `BACKUP_SLACK_WEBHOOK_URL` | empty | Slack incoming-webhook URL notified about backups. Empty disables Slack. |
| `BACKUP_NOTIFY_ON_SUCCESS` | `false` | Also notify about successes, cleanups, and healthy monitor runs. |

## API Reference

### Backup

| Method | What it does |
|---|---|
| `run()` | Run a full backup with the configured settings. Returns a `BackupResult`. |
| `run_with(&RunOptions)` | Run a backup with per-run options. |
| `list()` / `list_in(destination)` | Existing archives, newest first, on every destination or one. |
| `clean()` | Delete old archives by the default strategy. Returns how many were removed. |
| `clean_with(&strategy)` | Delete old archives by your own `CleanupStrategy`. |
| `cleanup_strategy()` | The `DefaultStrategy` built from the config. |
| `check_health()` | The `HealthReport` for the configured monitor limits. |
| `monitor(&MonitorConfig)` | The `HealthReport` for limits you supply. |
| `sources()` / `destination()` / `destinations()` | The configured source and destination paths. |
| `keep_days()` / `monitor_config()` | The configured retention and monitor limits. |
| `Backup::backup_filename(name, at)` | The archive name for a point in time, such as `shop-20261208-013000.zip`. |
| `Backup::new(&BackupConfig)` | Build a service from config. This is how the provider registers the singleton. |

### RunOptions and result types

| Type | Fields |
|---|---|
| `RunOptions` | `only_db`, `only_files`, `filename`, `filename_suffix`, `exclude`, `destination_override`. Start from `RunOptions::default()`. |
| `BackupResult` | `path`, `size_bytes`, `files`. |
| `BackupFile` | `path`, `created_at`, `size_bytes`. |
| `HealthReport` | `healthy`, `failures`, `newest`, `total_count`, `total_size_bytes`. |
| `MonitorConfig` | `max_age_days`, `max_storage_mb`, `min_storage_mb`. |

`CleanupStrategy` is the trait your own strategy implements, with one method, `backups_to_delete(&[BackupFile]) -> Vec<PathBuf>`. `DefaultStrategy` is the built-in strategy. `dump_database` and `sqlite_path` in `src/database.rs` expose the dump step and the SQLite path parsing on their own.

### BackupArchive

| Method | What it does |
|---|---|
| `BackupArchive::open(path)` | Open an archive for reading. |
| `path()` | The archive path. |
| `entry_names()` | Every entry name in the archive. |
| `read(name)` | One entry's bytes. Refuses entries over 512 MB. |
| `read_decrypt(name, password)` | One encrypted entry's bytes. Refuses entries over 512 MB. |

The free functions `zip_entry_names`, `zip_entry_bytes`, and `zip_entry_bytes_decrypt` do the same work without the struct, and remain as deprecated shims.

## Limitations

- Destinations are local directories only. Remote disks such as S3 are not supported. Mount remote storage locally if you need it, and keep at least one destination off the machine that runs the app.
- MySQL, PostgreSQL, and MongoDB dumps need their native CLI tools installed. A missing binary fails the backup instead of silently skipping the database.
- PostgreSQL excludes listed tables entirely. MySQL excludes only their rows and SQLite empties them in the copy. See [Excluding tables from the dump](#excluding-tables-from-the-dump).
- Encrypted archives hide contents but not entry names, and a lost archive password cannot be recovered.
- Only one database is dumped: the one `DATABASE_URL` names. Several connections in one run are not supported.
- There is one backup configuration. Several named configurations are not supported.
- Notifications cover mail and Slack only. Other channels are not supported.
- The database paths are verified on SQLite. MySQL, PostgreSQL, and MongoDB dumps are tested for command building and fail-closed behavior, not against live servers.
- Events and notifications fire from the commands. Calling `backup.run()` from your own code dispatches neither.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-backup/LICENSE).
