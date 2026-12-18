# rupirate-backup

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Running a Backup](#running-a-backup)
  - [Running Only the Database or Only the Files](#running-only-the-database-or-only-the-files)
  - [Custom Filenames](#custom-filenames)
  - [Excluding Paths for One Run](#excluding-paths-for-one-run)
  - [Writing to a Different Destination](#writing-to-a-different-destination)
- [Database Dumps](#database-dumps)
  - [SQLite](#sqlite)
  - [MySQL and PostgreSQL](#mysql-and-postgresql)
  - [MongoDB](#mongodb)
  - [Excluding Tables from the Dump](#excluding-tables-from-the-dump)
- [Backup Destinations](#backup-destinations)
- [Excluding Files](#excluding-files)
- [Archive Encryption](#archive-encryption)
- [Verifying an Archive](#verifying-an-archive)
- [Cleaning Up Old Backups](#cleaning-up-old-backups)
  - [The Default Strategy](#the-default-strategy)
  - [Writing Your Own Strategy](#writing-your-own-strategy)
- [Monitoring Backup Health](#monitoring-backup-health)
- [Notifications](#notifications)
  - [Mail Notifications](#mail-notifications)
  - [Slack Notifications](#slack-notifications)
- [Events](#events)
- [Listing Backups](#listing-backups)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-backup` zips your app's files and a database dump into a timestamped archive, copies it to every destination you configure, prunes old archives, and tells you when a backup is missing or unhealthy. It is inspired by Spatie `spatie/laravel-backup` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

The package has five moving parts:

- `Backup` (`src/backup.rs`) runs backups, lists archives, and cleans up old ones.
- `DefaultStrategy` (`src/cleanup.rs`) decides which old archives to delete.
- `HealthReport` (`src/monitor.rs`) answers whether your backups are healthy.
- `Notifier` (`src/notifications.rs`) sends mail and Slack notifications.
- `BackupArchive` (`src/archive.rs`) reads a finished archive back, entry by entry.

You use one running example through this guide: a small shop app. Its name is `shop`, its uploads and invoices live in `storage/app`, its database is SQLite at `database/database.sqlite`, and its archives go to `storage/app/backups`. You set its name with `BACKUP_NAME=shop`, so its archives are named `shop-20261208-013000.zip`.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["backup"] }
```

```bash
# Or with cargo:
cargo add rupirate --features backup
```

Examples use the facade paths (`rupirate::backup::`). If you installed the crate directly, use `rupirate_backup::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-backup = "0.3.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-backup = { path = "../rupirate-backup" }
```

Register the provider in your application:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::backup::BackupServiceProvider);
})
```

The provider registers the `Backup` service, the `Notifier` service, and the `backup:run`, `backup:clean`, `backup:list`, and `backup:monitor` commands. The package needs no migrations and no database tables of its own.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

You run your first backup from the command line:

```console
./app backup:run
```

You see output like this:

```text
Backup complete: storage/app/backups/shop-20261208-013000.zip (42 files, 183204 bytes).
```

You list what you have with:

```console
./app backup:list
```

You schedule the three recurring commands in your app. Run the backup daily, clean up daily, and monitor daily, at different times so the monitor runs after the backup:

```rust
schedule.command("backup:clean").daily().at("01:00");
schedule.command("backup:run").daily().at("01:30");
schedule.command("backup:monitor").daily().at("03:00");
```

## Running a Backup

You run a backup with `backup:run` (`src/commands.rs`). It zips every configured source plus a database dump into one archive in the first destination, then copies the archive to the other destinations. It returns the archive path, its size, and how many files it holds.

```rust
use laravel::container::Inject;
use rupirate::backup::Backup;

async fn nightly(backup: Inject<Backup>) -> laravel::Result<()> {
    let result = backup.run()?;
    println!("Backup: {} ({} files)", result.path.display(), result.files);
    Ok(())
}
```

The result is a `BackupResult` with `path`, `size_bytes`, and `files`. The archive is written with owner-only permissions (`0600` on Unix), because it contains your database. A failed run deletes its half-written archive, so a failed backup never looks like a successful one in `backup:list`.

Two runs in the same second do not overwrite each other: the second archive gets a `-2` suffix (`shop-20261208-013000-2.zip`).

### Running Only the Database or Only the Files

You back up just the database with `--only-db`, and just the files with `--only-files`:

```console
./app backup:run --only-db
./app backup:run --only-files
```

You cannot combine the two flags; the command fails if you do. The same options exist on the `RunOptions` struct (`src/backup.rs`) when you run a backup from code:

```rust
use rupirate::backup::RunOptions;

let result = backup.run_with(&RunOptions {
    only_db: true,
    ..Default::default()
})?;
```

> [!WARNING]
> The monitor does not distinguish a full backup from a partial one. A `--only-db` archive cannot restore your files, and a `--only-files` archive cannot restore your database. Schedule full backups for recovery, and use partial backups only for extra copies.

### Custom Filenames

You name the archive with `--filename`, or append a suffix to the default name with `--filename-suffix`:

```console
./app backup:run --filename before-deploy.zip
./app backup:run --filename-suffix=-extra
```

The custom name must be a plain filename ending in `.zip`: no directories and no `..`. A suffix starting with a dash needs the `=` form, as shown above, so the argument parser does not read it as a flag. The same options exist as `filename` and `filename_suffix` on `RunOptions`.

### Excluding Paths for One Run

You leave paths out of a single run with `--exclude` (repeatable):

```console
./app backup:run --exclude storage/logs --exclude storage/debugbar
```

The paths are relative to their source root, and they match files or whole directories. The same option exists as `exclude` on `RunOptions`. Configured exclusions from `BACKUP_EXCLUDE` still apply on top.

### Writing to a Different Destination

You write one backup somewhere else with `--destination-path`:

```console
./app backup:run --destination-path=/mnt/usb/backups
```

The archive goes only to that directory for this run; the configured destinations are ignored. The same option exists as `destination_override` on `RunOptions`.

## Database Dumps

You include a database dump with `BACKUP_INCLUDE_DATABASE=true` (the default) and point the package at your database with `DATABASE_URL` (`src/database.rs`). The dump is zipped together with your files. A dump that cannot be produced fails the backup: a backup that quietly omits the database is worse than a backup that fails loudly.

### SQLite

You back up a SQLite database by pointing `DATABASE_URL` at its file:

```console
DATABASE_URL=sqlite://database/database.sqlite
```

The package copies the file and zips it as `database.sqlite`. A `:memory:` database is skipped, because there is no file to copy. A configured file that does not exist fails the backup, so a typo in the path cannot produce a database-less archive. A symlinked database file is followed, because the path comes from your own configuration.

### MySQL and PostgreSQL

You back up MySQL or PostgreSQL through their native tools, via the `rupirate-db-dumper` crate:

```console
DATABASE_URL=mysql://user:password@127.0.0.1:3306/shop
DATABASE_URL=postgres://user:password@127.0.0.1:5432/shop
```

The dump is zipped as `db-dumps/mysql-shop.sql` or `db-dumps/postgres-shop.sql`. The tools (`mysqldump`, `pg_dump`) must be installed on the machine running the backup. A missing binary or a failed connection fails the backup. Passwords travel through the `MYSQL_PWD` and `PGPASSWORD` environment variables, so they never appear in a process listing.

### MongoDB

You back up MongoDB the same way, with `mongodump`:

```console
DATABASE_URL=mongodb://127.0.0.1:27017/shop
```

The dump is zipped as `db-dumps/mongo-shop.archive`, a single-file archive you restore with `mongorestore --archive=`. The `mongodump` binary must be installed. MongoDB's tool offers no environment variable for the password, so the password travels as a `--password` argument; that is a limitation of the tool, documented in `src/database.rs`.

### Excluding Tables from the Dump

You empty tables in the archived copy with `BACKUP_EXCLUDE_TABLES` (`src/database.rs`). The default is `sessions`: a backup holding live session IDs hands out usable login cookies. The live database is never modified. The exclusion runs on a temporary copy, which is deleted after zipping.

```console
BACKUP_EXCLUDE_TABLES=sessions,cache
```

Set the value empty to archive the whole database:

```console
BACKUP_EXCLUDE_TABLES=
```

The three drivers exclude differently, because their tools differ. SQLite empties the table in the copy and keeps its structure. MySQL dumps the structure but no rows for the table. PostgreSQL omits the table entirely, because its dumper has no data-only exclusion; you recreate the empty table with migrations on restore. All three keep live sessions out of the archive, which is the point. Tables that do not exist are skipped, so the exclusion never breaks a backup of an app without that table. A table name must start with a letter or underscore and contain only letters, digits, and underscores; anything else fails the backup.

## Backup Destinations

You configure destinations with `BACKUP_DESTINATION` (`src/backup.rs`). It holds one directory, or several separated by commas:

```console
BACKUP_DESTINATION=storage/app/backups
BACKUP_DESTINATION=storage/app/backups,/mnt/nas/backups
```

The archive is written to the first destination, then copied to the rest. Every copy gets owner-only permissions (`0600` on Unix), like the original. If a copy fails, the package still tries the other destinations, then reports the failure; the archive stays on the destinations that worked.

Destinations are local directories only. A remote disk such as S3 is not supported yet; see [Limitations](#limitations). Mount the remote storage locally if you need it in this version, and keep at least one destination off the machine that runs the app. A backup that lives only on the disk it protects is not a backup strategy.

## Excluding Files

You leave paths out of every backup with `BACKUP_EXCLUDE` (`src/backup.rs`):

```console
BACKUP_EXCLUDE=logs,cache/data
```

The paths are relative to their source root, and they match files or whole directories. You add more exclusions for one run with `--exclude`; see [Excluding Paths for One Run](#excluding-paths-for-one-run).

Three exclusions always apply, whatever you configure. The destination directories are never backed up, so the archive being written cannot end up inside itself. A source that sits inside a destination is skipped with a warning, for the same reason. Symlinks are never followed, inside sources or at the top level, so a planted link cannot pull a file from outside the source tree (or the live database) into the archive.

You can also tell the package to skip files and directories it cannot read, instead of failing the whole backup:

```console
BACKUP_IGNORE_UNREADABLE_DIRS=true
```

Use this only when you know the unreadable paths hold nothing you need to restore. The default is `false`, so a permission problem fails loudly.

## Archive Encryption

You encrypt the archive with a password (`src/backup.rs`):

```console
BACKUP_ARCHIVE_PASSWORD=a-long-random-password
BACKUP_ENCRYPTION=default
```

Encryption runs only when a password is set. `BACKUP_ENCRYPTION` takes `none`, `default`, `aes128`, `aes192`, or `aes256`. `default` means AES-256. Any other value fails the backup with a clear error. A contradictory pair also fails instead of writing a plaintext archive you believe is encrypted: an explicit AES mode with an empty password, or a password with `BACKUP_ENCRYPTION=none`. The password is never written to a log or an error message.

Entry names stay visible in an encrypted archive; only the contents are encrypted. You read an archive back with `BackupArchive` (`src/archive.rs`):

```rust
use rupirate::backup::BackupArchive;

let archive = BackupArchive::open(&path);
let names = archive.entry_names()?;
let bytes = archive.read_decrypt("database.sqlite", b"a-long-random-password")?;
```

`read` and `read_decrypt` refuse entries over 512 MB instead of loading them into memory; extract a larger archive with a zip tool.

Keep the password somewhere safe, separate from the backups. A backup whose password is lost cannot be opened by anyone, including you.

## Verifying an Archive

You verify each archive right after it is written with `BACKUP_VERIFY=true` (`src/backup.rs`). The package re-opens the archive and reads every entry to the end, which checks every checksum. A truncated or corrupt archive fails the run instead of sitting undetected until the day you need it. Encrypted archives are verified with their password. An archive with zero entries fails verification, because an empty archive protects nothing.

```console
BACKUP_VERIFY=true
```

Verification reads the whole archive once more, so it costs time proportional to the archive size. Turn it on for nightly backups and off for large manual ones if the extra read is too slow.

## Cleaning Up Old Backups

You delete old backups with `backup:clean` (`src/backup.rs`). It applies the retention strategy once per destination, so a backup copied to two destinations is kept or deleted on each one independently. It returns how many archives it removed.

```console
./app backup:clean
```

### The Default Strategy

The default strategy (`src/cleanup.rs`) mirrors Spatie's `DefaultStrategy`. It works like this, newest first:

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

```console
BACKUP_KEEP_DAYS=7
BACKUP_KEEP_DAILY_DAYS=16
BACKUP_KEEP_WEEKLY_WEEKS=8
BACKUP_KEEP_MONTHLY_MONTHS=4
BACKUP_KEEP_YEARLY_YEARS=2
BACKUP_MAX_STORAGE_MB=5000
```

Setting a period to `0` skips it: with `BACKUP_KEEP_DAYS=0`, backups older than today fall straight into the daily rule. Months are calendar months, so 31 March minus one month is 28 February (29 in a leap year). Huge values are safe: the strategy saturates instead of overflowing.

### Writing Your Own Strategy

You replace the strategy by implementing `CleanupStrategy` (`src/cleanup.rs`) and passing it to `Backup::clean_with`:

```rust
use std::path::PathBuf;
use rupirate::backup::{BackupFile, CleanupStrategy};

pub struct KeepOnlyTheNewest;

impl CleanupStrategy for KeepOnlyTheNewest {
    fn backups_to_delete(&self, backups: &[BackupFile]) -> Vec<PathBuf> {
        // `backups` arrives newest first; keep the first, delete the rest.
        backups.iter().skip(1).map(|b| b.path.clone()).collect()
    }
}

let removed = backup.clean_with(&KeepOnlyTheNewest)?;
```

Your strategy receives one destination's backups at a time, newest first, and returns the paths to delete. Each `BackupFile` carries `path`, `created_at`, and `size_bytes`. Only paths the destination actually listed are ever deleted, so a strategy cannot delete files outside the backup destinations.

## Monitoring Backup Health

You check backup health with `backup:monitor` (`src/monitor.rs`). It checks every destination on its own and reports every failed check at once:

```console
./app backup:monitor
```

```text
Backups are healthy: 4 backup(s), 183204 bytes total.
```

The checks are:

| Check | Fails when | Env |
|---|---|---|
| Destination reachable | A destination directory cannot be created or is not writable | - |
| Newest backup age | The newest backup on a destination is older than the limit | `BACKUP_MONITOR_MAX_AGE_DAYS` (default 1) |
| Maximum storage | All backups on a destination together exceed the limit | `BACKUP_MONITOR_MAX_STORAGE_MB` (default 5000; `0` disables) |
| Minimum storage | All backups on a destination together are below the limit | `BACKUP_MONITOR_MIN_STORAGE_MB` (default 0; `0` disables) |

No destination configured at all is unhealthy too. A missing backup is unhealthy: a destination with no backups at all fails the "no backups found" check. The command exits with an error when the backups are unhealthy, so your scheduler or alerting catches a backup run that silently stopped. A fresh backup that is too small also fails: the minimum-size check catches a run that produced a near-empty archive.

You read the same report from code:

```rust
let report = backup.check_health();
if !report.healthy {
    for failure in &report.failures {
        println!("Unhealthy: {failure}");
    }
}
```

The report is a `HealthReport` with `healthy`, `failures`, `newest`, `total_count`, and `total_size_bytes`.

## Notifications

You get notified about backups through mail and Slack (`src/notifications.rs`). Failures and unhealthy backups are always notified when a channel is configured. Successes and healthy monitor runs are notified only when `BACKUP_NOTIFY_ON_SUCCESS=true`:

```console
BACKUP_NOTIFICATION_MAIL_TO=ops@example.com
BACKUP_SLACK_WEBHOOK_URL=https://hooks.slack.com/services/T0/B0/XXXX
BACKUP_NOTIFY_ON_SUCCESS=false
```

A notification never fails a backup. A mail server that is down or a webhook that rejects the message is logged as a warning, and the backup still reports success.

### Mail Notifications

You set the recipient with `BACKUP_NOTIFICATION_MAIL_TO`. The package sends a plain-text mail through the framework mailer, with a subject like `Backup failed` and a body naming the archive or the error. Leave the address empty to disable mail notifications. The mail is queued, so a queue worker delivers it (or the sync connection delivers it right away).

### Slack Notifications

You set the webhook with `BACKUP_SLACK_WEBHOOK_URL`. The package posts a plain-text message to the incoming webhook. The URL must start with `https://`; anything else is rejected without sending. The URL is a secret: it is never logged, and the notifier's debug output redacts it. Leave the URL empty to disable Slack notifications.

## Events

The commands dispatch events (`src/events.rs`) that your application listens for with `#[listener]`. A failing listener is logged, never allowed to turn a successful backup into a failed command.

| Event | When it fires | Fields |
|---|---|---|
| `BackupZipWasCreated` | The archive is written and copied to every destination, just before `BackupWasSuccessful` | `path` |
| `BackupWasSuccessful` | A backup finished | `path`, `files`, `size_bytes` |
| `BackupHasFailed` | A backup failed | `error` |
| `CleanupWasSuccessful` | A cleanup finished | `removed` |
| `CleanupHasFailed` | A cleanup failed | `error` |
| `HealthyBackupWasFound` | The monitor found every backup healthy | `total_count`, `total_size_bytes` |
| `UnhealthyBackupWasFound` | The monitor found an unhealthy backup | `failures` |

```rust
use laravel::event::{Event, listener};
use rupirate::backup::BackupHasFailed;

#[listener]
async fn alert_on_failed_backup(event: Event<BackupHasFailed>) -> laravel::Result<()> {
    eprintln!("Backup failed: {}", event.error);
    Ok(())
}
```

`BackupZipWasCreated` fires after the archive reaches every destination, just before `BackupWasSuccessful`; use it to record or inspect the finished archive.

## Listing Backups

You list existing backups with `backup:list` (`src/commands.rs`). It shows every archive on every destination, newest first, with its size:

```console
./app backup:list
```

```text
storage/app/backups/shop-20261208-013000.zip (183204 bytes)
storage/app/backups/shop-20261207-013000.zip (181990 bytes)
```

You list from code with `Backup::list`, which returns `BackupFile` structs (`path`, `created_at`, `size_bytes`), or `Backup::list_in` for one destination. A symlink named `x.zip` never appears in the list, so cleaning cannot follow it outside the destination.

## Configuration

You override the section in `src/config/` like any other config section. The section struct is `BackupConfig` in `src/config.rs`.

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

## Limitations

- Destinations are local directories only. Remote disks (S3 and similar) are not supported: the framework's storage disks are not wired into this crate yet. Mount remote storage locally if you need it, and keep at least one destination off the machine that runs the app.
- MySQL, PostgreSQL, and MongoDB dumps need their native CLI tools installed. A missing binary fails the backup instead of silently skipping the database.
- PostgreSQL excludes listed tables entirely; MySQL excludes only their rows and SQLite empties them in the copy. See [Excluding Tables from the Dump](#excluding-tables-from-the-dump).
- Encrypted archives hide contents but not entry names, and a lost archive password cannot be recovered.
- Only one database connection is dumped: the one `DATABASE_URL` names. Upstream supports several connections in one run; this crate does not yet.
- Multiple backup configurations (upstream `--config`) are not supported: the framework registers one config section per crate.
- Notifications cover mail and Slack only. Discord and other channels are not supported.
- Database proofs on this machine are SQLite only. PostgreSQL and MySQL dumps were tested for command building and fail-closed behavior, not against a live server, because no server runs here.
- The crate has never run in a real app.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-backup/LICENSE).
