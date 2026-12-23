use laravel::config::Section;

/// Configuration for the backup package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct BackupConfig {
    /// Name of the application, used as the archive filename prefix.
    #[env("BACKUP_NAME", default = "backup")]
    pub name: String,

    /// Comma-separated paths (relative to the app base, or absolute) to
    /// include in the backup.
    #[env("BACKUP_SOURCES", default = "storage/app")]
    pub sources: String,

    /// Comma-separated relative paths inside the sources to leave out of
    /// the backup (files or whole directories, e.g. `logs, cache/data`).
    #[env("BACKUP_EXCLUDE", default = "")]
    pub exclude: String,

    /// Comma-separated directories backup archives are written to. The
    /// archive is written to the first destination, then copied to the
    /// rest, so one backup can live on a local disk and a mounted
    /// network drive at once.
    #[env("BACKUP_DESTINATION", default = "storage/app/backups")]
    pub destination: String,

    /// Keep all backups for this many days. Older backups are thinned
    /// out by the daily/weekly/monthly/yearly rules below instead of
    /// being deleted outright, like Spatie's default cleanup strategy.
    /// The newest backup is never deleted.
    #[env("BACKUP_KEEP_DAYS", default = 7)]
    pub keep_days: u32,

    /// After the keep-all period, keep one backup per day for this many
    /// days.
    #[env("BACKUP_KEEP_DAILY_DAYS", default = 16)]
    pub keep_daily_days: u32,

    /// After the daily period, keep one backup per week for this many
    /// weeks.
    #[env("BACKUP_KEEP_WEEKLY_WEEKS", default = 8)]
    pub keep_weekly_weeks: u32,

    /// After the weekly period, keep one backup per month for this many
    /// months.
    #[env("BACKUP_KEEP_MONTHLY_MONTHS", default = 4)]
    pub keep_monthly_months: u32,

    /// After the monthly period, keep one backup per year for this many
    /// years.
    #[env("BACKUP_KEEP_YEARLY_YEARS", default = 2)]
    pub keep_yearly_years: u32,

    /// After the retention rules, keep deleting the oldest backups until
    /// total storage is under this many megabytes. `0` disables the cap.
    #[env("BACKUP_MAX_STORAGE_MB", default = 5000)]
    pub max_storage_mb: u64,

    /// Deflate compression level for the zip archive, 0-9.
    /// `0` stores entries uncompressed.
    #[env("BACKUP_COMPRESSION_LEVEL", default = 9)]
    pub compression_level: u32,

    /// Password for AES archive encryption. Empty disables encryption.
    /// Entry names stay visible in an encrypted archive; only the
    /// contents are encrypted. Keep this password somewhere safe: a
    /// backup whose password is lost cannot be opened.
    #[env("BACKUP_ARCHIVE_PASSWORD", default = "")]
    pub archive_password: String,

    /// Encryption algorithm for the archive: `none`, `default`,
    /// `aes128`, `aes192`, `aes256`. `default` means AES-256. Only
    /// applies when a password is set.
    #[env("BACKUP_ENCRYPTION", default = "default")]
    pub encryption: String,

    /// Re-open the archive after writing it and check every entry's
    /// checksum before reporting success.
    #[env("BACKUP_VERIFY", default = false)]
    pub verify: bool,

    /// Directory for temporary files (database dump copies). Empty uses
    /// the system temporary directory.
    #[env("BACKUP_TEMP_DIR", default = "")]
    pub temp_dir: String,

    /// Skip directories and files that cannot be read instead of
    /// failing the whole backup.
    #[env("BACKUP_IGNORE_UNREADABLE_DIRS", default = false)]
    pub ignore_unreadable: bool,

    /// Include a database dump in the backup. SQLite is copied from its
    /// file; MySQL, PostgreSQL and MongoDB are dumped with their native
    /// CLI tools through the `rupirate-db-dumper` crate.
    #[env("BACKUP_INCLUDE_DATABASE", default = true)]
    pub include_database: bool,

    /// Comma-separated tables whose rows are deleted from the archived
    /// database copy (default `sessions`: a backup holding live session
    /// IDs hands out usable login cookies). The live database is never
    /// modified — the exclusion runs on a temporary copy. Empty disables
    /// the exclusion and archives the whole database.
    #[env("BACKUP_EXCLUDE_TABLES", default = "sessions")]
    pub exclude_tables: String,

    /// Database URL, used to locate the database for the dump.
    #[env("DATABASE_URL", default = "")]
    pub database_url: String,

    /// Newest backup older than this many days makes `backup:monitor`
    /// report the backup unhealthy.
    #[env("BACKUP_MONITOR_MAX_AGE_DAYS", default = 1)]
    pub monitor_max_age_days: u32,

    /// Total backup size above this many megabytes makes
    /// `backup:monitor` report the backup unhealthy. `0` disables the
    /// check.
    #[env("BACKUP_MONITOR_MAX_STORAGE_MB", default = 5000)]
    pub monitor_max_storage_mb: u64,

    /// Total backup size below this many megabytes makes
    /// `backup:monitor` report the backup unhealthy. `0` disables the
    /// check.
    #[env("BACKUP_MONITOR_MIN_STORAGE_MB", default = 0)]
    pub monitor_min_storage_mb: u64,

    /// Mail address notified about backups (failures always, successes
    /// only when `BACKUP_NOTIFY_ON_SUCCESS` is set). Empty disables mail
    /// notifications.
    #[env("BACKUP_NOTIFICATION_MAIL_TO", default = "")]
    pub notification_mail_to: String,

    /// Slack incoming-webhook URL notified about backups. Empty
    /// disables Slack notifications.
    #[env("BACKUP_SLACK_WEBHOOK_URL", default = "")]
    pub slack_webhook_url: String,

    /// Also notify about successful backups and cleanups, and about
    /// healthy monitor runs. Failures and unhealthy backups are always
    /// notified when a channel is configured.
    #[env("BACKUP_NOTIFY_ON_SUCCESS", default = false)]
    pub notify_on_success: bool,
}
