//! The backup service: zip the app's files (and its database dump)
//! into a timestamped archive, copy it to every destination, and
//! prune old archives with the default cleanup strategy.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Utc};
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipWriter};

use crate::cleanup::{CleanupStrategy, DefaultStrategy};
use crate::config::BackupConfig;
use crate::database::dump_database;
use crate::monitor::MonitorConfig;

#[allow(deprecated)]
pub use crate::archive::{zip_entry_bytes, zip_entry_bytes_decrypt, zip_entry_names};

/// One finished backup archive.
#[derive(Debug, Clone)]
pub struct BackupResult {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub files: usize,
}

/// One existing backup archive on disk.
#[derive(Debug, Clone)]
pub struct BackupFile {
    pub path: PathBuf,
    pub created_at: SystemTime,
    pub size_bytes: u64,
}

/// Options for a single `backup:run`, from the command's flags.
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    /// Back up only the database, skipping the files.
    pub only_db: bool,
    /// Back up only the files, skipping the database.
    pub only_files: bool,
    /// Custom archive filename, e.g. `my-backup.zip`. Must be a plain
    /// filename: no directories, no `..`.
    pub filename: Option<String>,
    /// Suffix appended to the default filename before `.zip`, e.g.
    /// `-extra`.
    pub filename_suffix: Option<String>,
    /// Extra paths to exclude from this run, on top of the configured
    /// exclusions.
    pub exclude: Vec<String>,
    /// Write the archive to this directory instead of the configured
    /// destinations.
    pub destination_override: Option<PathBuf>,
}

/// Create timestamped zip backups of the application.
pub struct Backup {
    name: String,
    sources: Vec<PathBuf>,
    exclude: Vec<String>,
    destinations: Vec<PathBuf>,
    keep_days: u32,
    keep_daily_days: u32,
    keep_weekly_weeks: u32,
    keep_monthly_months: u32,
    keep_yearly_years: u32,
    max_storage_mb: u64,
    compression_level: u32,
    archive_password: String,
    encryption: String,
    verify: bool,
    temp_dir: PathBuf,
    ignore_unreadable: bool,
    include_database: bool,
    database_url: String,
    exclude_tables: Vec<String>,
    monitor_config: MonitorConfig,
}

impl Backup {
    pub fn new(config: &BackupConfig) -> Self {
        Self {
            name: config.name.clone(),
            sources: split_paths(&config.sources),
            exclude: split_strings(&config.exclude),
            destinations: split_paths(&config.destination),
            keep_days: config.keep_days,
            keep_daily_days: config.keep_daily_days,
            keep_weekly_weeks: config.keep_weekly_weeks,
            keep_monthly_months: config.keep_monthly_months,
            keep_yearly_years: config.keep_yearly_years,
            max_storage_mb: config.max_storage_mb,
            compression_level: config.compression_level,
            archive_password: config.archive_password.clone(),
            encryption: config.encryption.clone(),
            verify: config.verify,
            temp_dir: PathBuf::from(&config.temp_dir),
            ignore_unreadable: config.ignore_unreadable,
            include_database: config.include_database,
            database_url: config.database_url.clone(),
            exclude_tables: parse_exclude_tables(&config.exclude_tables),
            monitor_config: MonitorConfig {
                max_age_days: config.monitor_max_age_days,
                max_storage_mb: config.monitor_max_storage_mb,
                min_storage_mb: config.monitor_min_storage_mb,
            },
        }
    }

    pub fn sources(&self) -> &[PathBuf] {
        &self.sources
    }

    /// The first destination: the archive is written here, then copied
    /// to the rest.
    pub fn destination(&self) -> &Path {
        self.destinations
            .first()
            .map(PathBuf::as_path)
            .unwrap_or(Path::new(""))
    }

    /// Every destination the archive is copied to.
    pub fn destinations(&self) -> &[PathBuf] {
        &self.destinations
    }

    /// The configured archive password, for restore. Never exposed
    /// publicly: a password is not something callers should read back.
    pub(crate) fn archive_password(&self) -> &str {
        &self.archive_password
    }

    /// The configured database URL, for restore. Crate-private for
    /// the same reason: it can hold a password.
    pub(crate) fn database_url(&self) -> &str {
        &self.database_url
    }

    pub fn keep_days(&self) -> u32 {
        self.keep_days
    }

    pub fn monitor_config(&self) -> &MonitorConfig {
        &self.monitor_config
    }

    /// Archive name for a point in time, e.g. `backup-20261202-110538.zip`.
    pub fn backup_filename(name: &str, at: DateTime<Utc>) -> String {
        format!("{name}-{}.zip", at.format("%Y%m%d-%H%M%S"))
    }

    /// Run a backup now. Returns the archive's path, size, and file count.
    pub fn run(&self) -> laravel::Result<BackupResult> {
        self.run_with(&RunOptions::default())
    }

    /// Run a backup with per-run options (from the `backup:run` flags).
    pub fn run_with(&self, options: &RunOptions) -> laravel::Result<BackupResult> {
        if options.only_db && options.only_files {
            return Err(laravel::Error::msg(
                "backup:run cannot combine --only-db and --only-files",
            ));
        }
        let destinations: Vec<PathBuf> = match &options.destination_override {
            Some(dir) => vec![dir.clone()],
            None => self.destinations.clone(),
        };
        if destinations.is_empty() {
            return Err(laravel::Error::msg(
                "no backup destination configured; set BACKUP_DESTINATION",
            ));
        }
        std::fs::create_dir_all(&destinations[0])?;
        let filename = self.archive_filename(options)?;
        // Write to a temp sibling, never the final name: a crash or
        // failure must not leave a half-written archive that looks
        // like a successful backup. Publish by hard-linking to the
        // first free final name (link fails on a planted symlink or
        // existing file, so neither is followed or overwritten),
        // then remove the temp name and sync the directory.
        let final_path = destinations[0].join(&filename);
        let (temp_path, file) = create_temp_archive(&destinations[0], &filename)?;
        let mut result = match self.write_archive(&temp_path, file, options, &destinations) {
            Ok(result) => result,
            Err(error) => {
                let _ = std::fs::remove_file(&temp_path);
                return Err(error);
            }
        };
        let path = match publish_archive(&temp_path, &final_path) {
            Ok(path) => path,
            Err(error) => {
                let _ = std::fs::remove_file(&temp_path);
                return Err(error);
            }
        };
        result.path = path.clone();
        // Copy to the remaining destinations. A failed copy is reported
        // after every destination has been tried, so one bad disk does
        // not hide the good ones.
        let mut copy_errors = Vec::new();
        for destination in &destinations[1..] {
            let Some(name) = result.path.file_name() else {
                copy_errors.push(format!(
                    "{}: archive has no filename",
                    destination.display()
                ));
                continue;
            };
            let target = destination.join(name);
            let copy =
                std::fs::create_dir_all(destination).and_then(|()| copy_archive(&path, &target));
            if let Err(error) = copy {
                copy_errors.push(format!("{}: {error}", destination.display()));
            }
        }
        if !copy_errors.is_empty() {
            return Err(laravel::Error::msg(format!(
                "backup written to {} but copying to other destinations failed: {}",
                path.display(),
                copy_errors.join("; ")
            )));
        }
        Ok(result)
    }

    /// The archive filename for this run: a custom `--filename`, or the
    /// default `<name>-<timestamp><suffix>.zip`.
    fn archive_filename(&self, options: &RunOptions) -> laravel::Result<String> {
        if let Some(filename) = &options.filename {
            validate_filename(filename)?;
            return Ok(filename.clone());
        }
        if self.name.is_empty()
            || self.name.contains('/')
            || self.name.contains('\\')
            || self.name.contains("..")
            || self.name.chars().any(char::is_control)
        {
            return Err(laravel::Error::msg(format!(
                "BACKUP_NAME must be a plain name without path separators, got {:?}",
                self.name
            )));
        }
        let suffix = options.filename_suffix.clone().unwrap_or_default();
        if suffix.contains('/')
            || suffix.contains('\\')
            || suffix.contains("..")
            || suffix.chars().any(char::is_control)
        {
            return Err(laravel::Error::msg(
                "filename suffix must not contain a path separator or ..",
            ));
        }
        let filename = Self::backup_filename(&self.name, Utc::now());
        Ok(format!(
            "{}{suffix}.zip",
            filename.strip_suffix(".zip").unwrap_or(&filename)
        ))
    }

    /// The zip entry options for this backup: deflate at the configured
    /// level, AES-encrypted when a password is set. The options borrow
    /// the password, so they live only as long as this backup.
    fn file_options(&self) -> laravel::Result<zip::write::FileOptions<'_, '_, ()>> {
        if self.compression_level > 9 {
            return Err(laravel::Error::msg(format!(
                "BACKUP_COMPRESSION_LEVEL must be 0-9, got {}",
                self.compression_level
            )));
        }
        // Level 0 stores entries uncompressed; the zip writer
        // rejects it as a deflate level.
        let mut options = if self.compression_level == 0 {
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
        } else {
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .compression_level(Some(i64::from(self.compression_level)))
        };
        // Fail closed on a contradictory encryption config: a password
        // with encryption=none, or an explicit AES mode with no
        // password, would otherwise silently write a plaintext archive
        // the operator believes is encrypted.
        if self.archive_password.is_empty()
            && matches!(self.encryption.as_str(), "aes128" | "aes192" | "aes256")
        {
            return Err(laravel::Error::msg(
                "BACKUP_ENCRYPTION asks for AES encryption but BACKUP_ARCHIVE_PASSWORD is empty",
            ));
        }
        if !self.archive_password.is_empty() && self.encryption == "none" {
            return Err(laravel::Error::msg(
                "BACKUP_ARCHIVE_PASSWORD is set but BACKUP_ENCRYPTION is none; remove one of them",
            ));
        }
        if !matches!(
            self.encryption.as_str(),
            "none" | "default" | "aes128" | "aes192" | "aes256"
        ) {
            return Err(laravel::Error::msg(format!(
                "BACKUP_ENCRYPTION must be none, default, aes128, aes192 or aes256, got {:?}",
                self.encryption
            )));
        }
        if !self.archive_password.is_empty() {
            let mode = match self.encryption.as_str() {
                "none" => None,
                "default" | "aes256" => Some(AesMode::Aes256),
                "aes128" => Some(AesMode::Aes128),
                "aes192" => Some(AesMode::Aes192),
                other => {
                    return Err(laravel::Error::msg(format!(
                        "BACKUP_ENCRYPTION must be none, default, aes128, aes192 or aes256, got {other:?}"
                    )));
                }
            };
            if let Some(mode) = mode {
                options = options.with_aes_encryption(mode, &self.archive_password);
            }
        }
        Ok(options)
    }

    fn write_archive(
        &self,
        path: &Path,
        file: File,
        options: &RunOptions,
        destinations: &[PathBuf],
    ) -> laravel::Result<BackupResult> {
        let zip_options = self.file_options()?;
        let mut zip = ZipWriter::new(file);
        let mut count = 0usize;
        let mut entries = 0usize;
        // Two sources (or a source and the database dump) producing
        // the same entry name would make the archive ambiguous on
        // restore; refuse instead of writing duplicates.
        let mut seen: HashSet<String> = HashSet::new();

        let exclude: Vec<String> = self
            .exclude
            .iter()
            .cloned()
            .chain(options.exclude.iter().cloned())
            .collect();
        let skips: Vec<PathBuf> = destinations.iter().map(|d| normalize_path(d)).collect();

        if !options.only_db {
            for source in &self.sources {
                // A source inside a destination would back the archive
                // up into itself; skip it with a warning.
                let normalized = normalize_path(source);
                if skips.iter().any(|skip| is_within(&normalized, skip)) {
                    log::warn!(
                        "backup source {} is inside a backup destination; skipping it",
                        source.display()
                    );
                    continue;
                }
                // Symlinks are skipped so a planted link cannot pull
                // `/etc/shadow` (or the live DB) into the archive.
                if source.is_symlink() {
                    continue;
                }
                if source.is_file() {
                    let name = source.file_name().map(|n| n.to_string_lossy().into_owned());
                    if let Some(name) = name {
                        if is_excluded(&name, &exclude) {
                            continue;
                        }
                        if !seen.insert(name.clone()) {
                            return Err(duplicate_entry(&name));
                        }
                        if add_file(&mut zip, source, &name, zip_options, self.ignore_unreadable)? {
                            count += 1;
                            entries += 1;
                        } else {
                            seen.remove(&name);
                        }
                    }
                } else if source.is_dir() {
                    let (files, dirs) = add_dir(
                        &mut zip,
                        source,
                        source,
                        &skips,
                        &exclude,
                        self.ignore_unreadable,
                        zip_options,
                        &mut seen,
                        0,
                    )?;
                    count += files;
                    entries += files + dirs;
                } else if !self.ignore_unreadable {
                    return Err(laravel::Error::msg(format!(
                        "backup source {} does not exist",
                        source.display()
                    )));
                }
            }
        }

        if !options.only_files && self.include_database {
            if let Some(dump) =
                dump_database(&self.database_url, &self.exclude_tables, &self.temp_dir)?
            {
                if !seen.insert(dump.entry.clone()) {
                    if dump.owned {
                        let _ = std::fs::remove_file(&dump.path);
                    }
                    return Err(duplicate_entry(&dump.entry));
                }
                let added = add_file(&mut zip, &dump.path, &dump.entry, zip_options, false);
                if dump.owned {
                    let _ = std::fs::remove_file(&dump.path);
                }
                if added? {
                    count += 1;
                    entries += 1;
                }
            }
        }

        if entries == 0 {
            // An empty archive reported as success is a silent data
            // loss: --only-db with no database configured, or sources
            // that all excluded away, must fail loudly.
            return Err(laravel::Error::msg(
                "nothing to back up: no files and no database dump were added to the archive",
            ));
        }
        let finished = zip.finish()?;
        finished.sync_all()?;
        drop(finished);
        if self.verify {
            let password = if self.archive_password.is_empty() {
                None
            } else {
                Some(self.archive_password.as_bytes())
            };
            verify_archive(path, password)?;
        }
        let size = std::fs::metadata(path)?.len();
        Ok(BackupResult {
            path: path.to_path_buf(),
            size_bytes: size,
            files: count,
        })
    }

    /// Existing backups across all destinations, newest first.
    pub fn list(&self) -> Vec<BackupFile> {
        let mut out = Vec::new();
        for destination in &self.destinations {
            out.extend(self.list_in(destination));
        }
        out.sort_by_key(|b| std::cmp::Reverse(b.created_at));
        out
    }

    /// Existing backups on one destination, newest first.
    pub fn list_in(&self, destination: &Path) -> Vec<BackupFile> {
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir(destination) else {
            return out;
        };
        for entry in entries.flatten() {
            // A symlink named `x.zip` must not let an outside file
            // into the list (and into `clean()`).
            if entry.file_type().map(|t| t.is_symlink()).unwrap_or(false) {
                continue;
            }
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("zip") {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if !meta.is_file() {
                    continue;
                }
                out.push(BackupFile {
                    path,
                    created_at: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    size_bytes: meta.len(),
                });
            }
        }
        out.sort_by_key(|b| std::cmp::Reverse(b.created_at));
        out
    }

    /// The retention strategy `clean()` uses, built from the config.
    pub fn cleanup_strategy(&self) -> DefaultStrategy {
        DefaultStrategy {
            keep_all_days: self.keep_days,
            keep_daily_days: self.keep_daily_days,
            keep_weekly_weeks: self.keep_weekly_weeks,
            keep_monthly_months: self.keep_monthly_months,
            keep_yearly_years: self.keep_yearly_years,
            max_storage_mb: self.max_storage_mb,
        }
    }

    /// Delete old backups with the default retention strategy. Returns
    /// how many were removed. The newest backup is never deleted.
    pub fn clean(&self) -> laravel::Result<usize> {
        self.clean_with(&self.cleanup_strategy())
    }

    /// Delete old backups with a custom strategy. Returns how many were
    /// removed. The strategy runs once per destination, so a backup
    /// copied to two destinations is kept or deleted on each one
    /// independently — the copies are never thinned against each other.
    pub fn clean_with(&self, strategy: &dyn CleanupStrategy) -> laravel::Result<usize> {
        let mut removed = 0usize;
        for destination in &self.destinations {
            let backups = self.list_in(destination);
            // Only ever delete archives this destination actually
            // listed. A buggy or hostile custom strategy returning
            // arbitrary paths must not turn backup:clean into an
            // arbitrary file deletion.
            let known: HashSet<&Path> = backups.iter().map(|b| b.path.as_path()).collect();
            let mut done: HashSet<PathBuf> = HashSet::new();
            for path in strategy.backups_to_delete(&backups) {
                if !known.contains(path.as_path()) || !done.insert(path.clone()) {
                    continue;
                }
                std::fs::remove_file(&path)?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// Split a comma-separated config value into trimmed, non-empty strings.
fn split_strings(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Split a comma-separated config value into paths.
fn split_paths(raw: &str) -> Vec<PathBuf> {
    split_strings(raw).into_iter().map(PathBuf::from).collect()
}

/// Split the comma-separated `BACKUP_EXCLUDE_TABLES` value into table names.
fn parse_exclude_tables(raw: &str) -> Vec<String> {
    split_strings(raw)
}

/// A custom `--filename` must be a plain filename: no directories, no
/// parent traversal, ending in `.zip`.
fn validate_filename(filename: &str) -> laravel::Result<()> {
    if filename.is_empty()
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
        || filename.chars().any(char::is_control)
        || !filename.ends_with(".zip")
        || filename.trim_end_matches(".zip").is_empty()
        || filename.starts_with('.')
    {
        return Err(laravel::Error::msg(format!(
            "invalid backup filename {filename:?}: use a plain name ending in .zip"
        )));
    }
    Ok(())
}

fn duplicate_entry(name: &str) -> laravel::Error {
    laravel::Error::msg(format!(
        "backup would contain two entries named {name:?}; rename a source or exclude one of them"
    ))
}

/// Attempts to claim a unique archive/temp name before giving up.
/// Bounds the loop when a hostile destination is pre-filled with
/// colliding names.
const MAX_UNIQUE_ATTEMPTS: u32 = 10_000;

/// Create the temp archive file exclusively beside its final name.
///  means a pre-planted symlink at the temp path is
/// never followed.
fn create_temp_archive(dir: &Path, filename: &str) -> laravel::Result<(PathBuf, File)> {
    let stem = Path::new(filename)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    for n in 1..=MAX_UNIQUE_ATTEMPTS {
        let candidate = dir.join(format!(".{stem}.backup-{}-{n}.tmp", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // The archive contains the database: owner-only from the
            // first byte, never group/world-readable under a
            // permissive umask.
            options.mode(0o600);
        }
        match options.open(&candidate) {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(laravel::Error::msg(format!(
        "could not create a temporary archive in {} after {MAX_UNIQUE_ATTEMPTS} attempts",
        dir.display()
    )))
}

/// Publish a finished temp archive under its final name, suffixing
/// when the name is taken. Hard-linking fails if the candidate
/// exists (including as a planted symlink), so the final name is
/// claimed atomically without following or overwriting anything;
/// the temp name is then removed and the directory synced.
fn publish_archive(temp: &Path, final_path: &Path) -> laravel::Result<PathBuf> {
    let stem = final_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut candidate = final_path.to_path_buf();
    for n in 1..=MAX_UNIQUE_ATTEMPTS {
        match std::fs::hard_link(temp, &candidate) {
            Ok(()) => {
                std::fs::remove_file(temp)?;
                sync_dir(candidate.parent().unwrap_or_else(|| Path::new(".")));
                return Ok(candidate);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                candidate = final_path.with_file_name(format!("{stem}-{}.zip", n + 1));
            }
            Err(error) => return Err(error.into()),
        }
    }
    Err(laravel::Error::msg(format!(
        "could not claim a unique archive name for {} after {MAX_UNIQUE_ATTEMPTS} attempts",
        final_path.display()
    )))
}

#[cfg(unix)]
fn sync_dir(dir: &Path) {
    if let Ok(file) = File::open(dir) {
        let _ = file.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) {}

/// Open a backup source file without following a symlink. The
/// walk checks  first, but that check and the open are
/// two steps: a path swapped for a link in between must fail the
/// open (ELOOP) instead of pulling the link target into the archive.
fn open_source_file(path: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        const O_NOFOLLOW: i32 = 0o400000;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        const O_NOFOLLOW: i32 = 0x0100;
        options.custom_flags(O_NOFOLLOW);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("backup source {} is not a regular file", path.display()),
        ));
    }
    Ok(file)
}

/// Copy a finished archive to another destination without ever
/// following a symlink at the target: a planted link must not let the
/// copy truncate some other file. An existing regular file is
/// replaced (re-copying the same backup); a symlink is an error.
fn copy_archive(source: &Path, target: &Path) -> std::io::Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if meta.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!(
                    "{} is a symlink; refusing to copy over it",
                    target.display()
                ),
            ));
        }
        if !meta.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{} exists and is not a file", target.display()),
            ));
        }
    }
    // Copy to a unique sibling first, then rename over the target: a
    // failed copy must not destroy the previous backup at the target,
    // and rename replaces a symlink itself rather than following it.
    let dir = target.parent().unwrap_or_else(|| Path::new("."));
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut n = 0u32;
    let (temp, mut output) = loop {
        n += 1;
        let candidate = dir.join(format!(".{stem}.copy-{}-{n}.tmp", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&candidate) {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && n < 100 => continue,
            Err(error) => return Err(error),
        }
    };
    let copied = (|| -> std::io::Result<()> {
        let mut input = File::open(source)?;
        std::io::copy(&mut input, &mut output)?;
        output.sync_all()?;
        drop(output);
        std::fs::rename(&temp, target)
    })();
    if copied.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    copied
}

/// Whether `path` is `dir` itself or sits inside it. `Path::starts_with`
/// compares whole components, so `/backups2` is not "inside" `/backups`.
fn is_within(path: &Path, dir: &Path) -> bool {
    path == dir || path.starts_with(dir)
}

/// Absolutize a path and resolve `.` / `..` lexically, without touching
/// the filesystem, so a destination written relatively still matches
/// the absolute paths found while walking a source tree.
#[doc(hidden)]
pub fn normalize_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Whether a path inside a source tree is excluded: it matches when its
/// path relative to the source root equals an exclusion, or sits under
/// an excluded directory, or equals an absolute exclusion path.
fn is_excluded(relative: &str, exclude: &[String]) -> bool {
    let relative = relative.replace('\\', "/");
    exclude.iter().any(|pattern| {
        let pattern = pattern.replace('\\', "/");
        let pattern = pattern.trim_matches('/');
        relative == pattern || relative.starts_with(&format!("{pattern}/"))
    })
}

/// Re-open an archive and read every entry to the end, so a truncated
/// or corrupt archive is caught right after it is written instead of
/// on the day it is needed. Encrypted archives are verified with their
/// password; without it every entry read fails.
fn verify_archive(path: &Path, password: Option<&[u8]>) -> laravel::Result<()> {
    let file = File::open(path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    if archive.is_empty() {
        return Err(laravel::Error::msg(format!(
            "backup verification failed: {} is empty",
            path.display()
        )));
    }
    for i in 0..archive.len() {
        let mut entry = match password {
            Some(password) => archive.by_index_decrypt(i, password)?,
            None => archive.by_index(i)?,
        };
        if password.is_some() && !entry.is_dir() && !entry.encrypted() {
            return Err(laravel::Error::msg(
                "backup verification failed: plaintext entry in an encrypted archive",
            ));
        }
        if entry.encrypted()
            && !entry
                .extra_data_fields()
                .any(|f| matches!(f, zip::ExtraField::AeXEncryption(_)))
        {
            return Err(laravel::Error::msg(
                "backup verification failed: entry uses legacy ZipCrypto encryption",
            ));
        }
        // Discard, never buffer, and cap actual bytes at the
        // declared size: a lying header must not stream unbounded.
        let declared = entry.size();
        let copied = std::io::copy(
            &mut std::io::Read::by_ref(&mut entry).take(declared.saturating_add(1)),
            &mut std::io::sink(),
        )?;
        if copied != declared {
            return Err(laravel::Error::msg(format!(
                "backup verification failed: entry declares {declared} bytes but holds {copied}"
            )));
        }
    }
    Ok(())
}

/// Add one file to the archive. Returns whether the file was added:
/// an unreadable file is skipped (not an error) when
/// `ignore_unreadable` is set.
fn add_file<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    path: &Path,
    name_in_zip: &str,
    options: zip::write::FileOptions<'_, '_, ()>,
    ignore_unreadable: bool,
) -> laravel::Result<bool> {
    let mut file = match open_source_file(path) {
        Ok(file) => file,
        Err(_) if ignore_unreadable => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    zip.start_file(name_in_zip, options)?;
    std::io::copy(&mut file, zip)?;
    Ok(true)
}

/// Deepest directory nesting a backup will walk. Bounds recursion so
/// a hostile or pathological tree cannot overflow the stack.
const MAX_DEPTH: usize = 128;

#[allow(clippy::too_many_arguments)]
fn add_dir<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    root: &Path,
    dir: &Path,
    skips: &[PathBuf],
    exclude: &[String],
    ignore_unreadable: bool,
    options: zip::write::FileOptions<'_, '_, ()>,
    seen: &mut HashSet<String>,
    depth: usize,
) -> laravel::Result<(usize, usize)> {
    if depth > MAX_DEPTH {
        return Err(laravel::Error::msg(format!(
            "backup source {} is nested more than {MAX_DEPTH} directories deep",
            dir.display()
        )));
    }
    let mut count = 0usize;
    let mut dirs = 0usize;
    // Re-check at walk time: a directory swapped for a symlink
    // after the entry check must not be walked into.
    if std::fs::symlink_metadata(dir)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Ok((0, 0));
    }
    let read = match std::fs::read_dir(dir) {
        Ok(read) => read,
        Err(error) => {
            if ignore_unreadable {
                return Ok((0, 0));
            }
            return Err(error.into());
        }
    };
    let mut entries: Vec<_> = Vec::new();
    for entry in read {
        match entry {
            Ok(entry) => entries.push(entry),
            Err(_) if ignore_unreadable => continue,
            Err(error) => return Err(error.into()),
        }
    }
    entries.sort_by_key(|e| e.path());
    for entry in entries {
        let path = entry.path();
        // Never back up a destination directory: it holds the archive
        // being written.
        let normalized = normalize_path(&path);
        if skips.iter().any(|skip| is_within(&normalized, skip)) {
            continue;
        }
        // Do not follow symlinks — they can point outside the source tree.
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) if ignore_unreadable => continue,
            Err(error) => return Err(error.into()),
        };
        if file_type.is_symlink() {
            continue;
        }
        let relative = path.strip_prefix(root).unwrap_or(&path);
        let name = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if is_excluded(&name, exclude) {
            continue;
        }
        if file_type.is_dir() {
            if !seen.insert(format!("{name}/")) {
                return Err(duplicate_entry(&name));
            }
            zip.add_directory(format!("{name}/"), options)?;
            dirs += 1;
            let (files, subdirs) = add_dir(
                zip,
                root,
                &path,
                skips,
                exclude,
                ignore_unreadable,
                options,
                seen,
                depth + 1,
            )?;
            count += files;
            dirs += subdirs;
        } else if file_type.is_file() {
            if !seen.insert(name.clone()) {
                return Err(duplicate_entry(&name));
            }
            match open_source_file(&path) {
                Ok(mut file) => {
                    zip.start_file(name, options)?;
                    std::io::copy(&mut file, zip)?;
                    count += 1;
                }
                Err(_) if ignore_unreadable => {
                    seen.remove(&name);
                    continue;
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok((count, dirs))
}

#[cfg(test)]
#[allow(deprecated)]
mod tests {
    use super::*;
    use std::process::Command;

    /// Run the `sqlite3` CLI against a database file, returning stdout.
    fn sqlite3(db: &Path, sql: &str) -> String {
        let output = Command::new("sqlite3")
            .arg(db)
            .arg(sql)
            .output()
            .expect("sqlite3 CLI must be installed for backup tests");
        assert!(
            output.status.success(),
            "sqlite3 {sql} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn make_db(dir: &Path) -> PathBuf {
        let db = dir.join("app.sqlite");
        sqlite3(
            &db,
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, payload TEXT); \
             CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT); \
             INSERT INTO sessions VALUES ('sess-live-1', 'secret-payload-1'), ('sess-live-2', 'secret-payload-2'); \
             INSERT INTO users VALUES (1, 'Ada');",
        );
        db
    }

    fn backup_config(dir: &Path, db: &Path, exclude_tables: &str) -> BackupConfig {
        BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: true,
            database_url: format!("sqlite://{}?mode=rwc", db.display()),
            exclude_tables: exclude_tables.to_string(),
            ..Default::default()
        }
    }

    fn extract_db_bytes(result: &BackupResult) -> Vec<u8> {
        zip_entry_bytes(&result.path, "database.sqlite").unwrap()
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.txt"), b"hello").unwrap();
        dir
    }

    #[test]
    fn backup_filename_format() {
        let at = DateTime::parse_from_rfc3339("2026-12-02T11:05:38+00:00")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(
            Backup::backup_filename("backup", at),
            "backup-20261202-110538.zip"
        );
        assert_eq!(
            Backup::backup_filename("shop", at),
            "shop-20261202-110538.zip"
        );
    }

    /// Two backups in the same second must not overwrite each other.
    #[test]
    fn same_second_runs_get_distinct_archives() {
        let dir = test_dir("rupirate-backup-test-collide");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        let first = backup.run().unwrap();
        let second = backup.run().unwrap();
        assert_ne!(first.path, second.path);
        assert_eq!(backup.list().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M12 (QA-REPORT): backups must not contain live session IDs. The
    /// sessions table is excluded from the archived database copy, while
    /// every other table is kept intact.
    #[test]
    fn backup_excludes_sessions_table_from_database_copy() {
        let dir = test_dir("rupirate-backup-test-exclude-sessions");
        let db = make_db(&dir);

        let result = Backup::new(&backup_config(&dir, &db, "sessions"))
            .run()
            .unwrap();
        let archived = dir.join("archived.sqlite");
        std::fs::write(&archived, extract_db_bytes(&result)).unwrap();

        assert_eq!(
            sqlite3(&archived, "SELECT COUNT(*) FROM sessions;"),
            "0",
            "archived database must hold no live sessions"
        );
        assert_eq!(
            sqlite3(&archived, "SELECT COUNT(*) FROM users;"),
            "1",
            "other tables must survive the exclusion"
        );
        assert_eq!(
            sqlite3(&archived, "SELECT name FROM users WHERE id = 1;"),
            "Ada"
        );
        // The live database is untouched by the backup.
        assert_eq!(sqlite3(&db, "SELECT COUNT(*) FROM sessions;"), "2");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Excluding a table that does not exist must not fail the backup.
    #[test]
    fn backup_exclude_missing_table_is_a_noop() {
        let dir = test_dir("rupirate-backup-test-exclude-missing");
        let db = make_db(&dir);

        let result = Backup::new(&backup_config(&dir, &db, "no_such_table"))
            .run()
            .unwrap();
        let archived = dir.join("archived.sqlite");
        std::fs::write(&archived, extract_db_bytes(&result)).unwrap();
        assert_eq!(sqlite3(&archived, "SELECT COUNT(*) FROM sessions;"), "2");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An empty exclusion list keeps the old behaviour (whole DB archived).
    #[test]
    fn backup_exclude_empty_keeps_whole_database() {
        let dir = test_dir("rupirate-backup-test-exclude-empty");
        let db = make_db(&dir);

        let result = Backup::new(&backup_config(&dir, &db, "")).run().unwrap();
        let archived = dir.join("archived.sqlite");
        std::fs::write(&archived, extract_db_bytes(&result)).unwrap();
        assert_eq!(sqlite3(&archived, "SELECT COUNT(*) FROM sessions;"), "2");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip_round_trip() {
        let dir = test_dir("rupirate-backup-test-zip");
        std::fs::create_dir_all(dir.join("src/sub")).unwrap();
        std::fs::write(dir.join("src/sub/b.txt"), b"world").unwrap();

        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        let result = backup.run().unwrap();
        assert_eq!(result.files, 2);
        assert!(result.path.exists());

        let names = zip_entry_names(&result.path).unwrap();
        assert!(names.contains(&"a.txt".to_string()));
        assert!(names.contains(&"sub/b.txt".to_string()));
        assert_eq!(zip_entry_bytes(&result.path, "a.txt").unwrap(), b"hello");
        assert_eq!(backup.list().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn backup_archive_is_owner_only() {
        // A backup archive contains the database (password hashes and
        // all) — it must not be world-readable under a permissive umask.
        let dir = test_dir("rupirate-backup-test-perms");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let result = Backup::new(&config).run().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&result.path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(
                mode, 0o600,
                "backup archive must be owner-only, got {mode:o}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn backup_skips_symlinks_inside_sources() {
        let dir = test_dir("rupirate-backup-test-symlink");
        let outside = dir.join("secret.txt");
        std::fs::write(&outside, b"do-not-backup").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, dir.join("src/link.txt")).unwrap();
        }
        #[cfg(not(unix))]
        {
            let _ = outside;
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let result = Backup::new(&config).run().unwrap();
        let names = zip_entry_names(&result.path).unwrap();
        assert!(names.contains(&"a.txt".to_string()));
        assert!(
            !names
                .iter()
                .any(|n| n.contains("link") || n.contains("secret")),
            "symlink target must not appear in archive: {names:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn destination_override_inside_source_is_not_backed_up() {
        let dir = test_dir("rupirate-backup-test-override-inside");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        let result = backup
            .run_with(&RunOptions {
                destination_override: Some(dir.join("src").join("out")),
                ..Default::default()
            })
            .unwrap();
        let names = zip_entry_names(&result.path).unwrap();
        assert!(
            !names.iter().any(|n| n.ends_with(".zip")),
            "archive must not contain itself: {names:?}"
        );
        assert!(names.contains(&"a.txt".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_file_source_is_skipped_when_ignoring() {
        // Root reads mode-000 files anyway; nothing is unreadable.
        if std::fs::read_to_string("/proc/self/status")
            .map(|s| s.lines().any(|l| l.starts_with("Uid:\t0\t")))
            .unwrap_or(false)
        {
            return;
        }
        let dir = test_dir("rupirate-backup-test-unreadable-file");
        let secret = dir.join("src/locked.txt");
        std::fs::write(&secret, b"cannot-read").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o000)).unwrap();
        }
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            ignore_unreadable: true,
            include_database: false,
            ..Default::default()
        };
        let result = Backup::new(&config).run().unwrap();
        let names = zip_entry_names(&result.path).unwrap();
        assert!(!names.iter().any(|n| n.contains("locked")));
        assert!(names.contains(&"a.txt".to_string()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn destination_inside_source_is_not_backed_up() {
        // Relative paths: the destination sits inside the source tree.
        // The archive being written must not end up inside itself.
        let dir = test_dir("rupirate-backup-test-dest-inside");
        let config = BackupConfig {
            sources: dir.to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        let result = backup.run().unwrap();
        let names = zip_entry_names(&result.path).unwrap();
        assert!(
            !names.iter().any(|n| n.ends_with(".zip")),
            "archive must not contain itself: {names:?}"
        );
        assert!(names.contains(&"src/a.txt".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn source_equal_to_destination_is_skipped() {
        let dir = test_dir("rupirate-backup-test-src-is-dest");
        let config = BackupConfig {
            sources: dir.join("out").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        // The only source is skipped, so nothing remains to archive:
        // that fails loudly instead of writing an empty archive.
        let err = backup.run().unwrap_err();
        assert!(err.to_string().contains("nothing to back up"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exclude_paths_leave_files_out() {
        let dir = test_dir("rupirate-backup-test-exclude-paths");
        std::fs::create_dir_all(dir.join("src/logs")).unwrap();
        std::fs::write(dir.join("src/logs/debug.log"), b"noise").unwrap();
        std::fs::write(dir.join("src/keep.txt"), b"keep").unwrap();
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            exclude: "logs".to_string(),
            include_database: false,
            ..Default::default()
        };
        let result = Backup::new(&config).run().unwrap();
        let names = zip_entry_names(&result.path).unwrap();
        assert!(names.contains(&"keep.txt".to_string()));
        assert!(!names.iter().any(|n| n.contains("logs")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multiple_destinations_each_get_the_archive_owner_only() {
        let dir = test_dir("rupirate-backup-test-multi-dest");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: format!(
                "{}, {}",
                dir.join("out1").display(),
                dir.join("out2").display()
            ),
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        let result = backup.run().unwrap();
        let second = dir.join("out2").join(result.path.file_name().unwrap());
        assert!(second.exists(), "second destination must hold a copy");
        assert_eq!(backup.list().len(), 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&second).unwrap().permissions().mode() & 0o777;
            assert_eq!(
                mode, 0o600,
                "copied archive must be owner-only, got {mode:o}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn encrypted_archive_needs_its_password() {
        let dir = test_dir("rupirate-backup-test-encrypt");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            archive_password: "correct horse battery staple".to_string(),
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        let result = backup.run().unwrap();
        // Entry names stay visible, contents do not.
        let names = zip_entry_names(&result.path).unwrap();
        assert!(names.contains(&"a.txt".to_string()));
        assert!(zip_entry_bytes(&result.path, "a.txt").is_err());
        assert!(zip_entry_bytes_decrypt(&result.path, "a.txt", b"wrong").is_err());
        assert_eq!(
            zip_entry_bytes_decrypt(&result.path, "a.txt", b"correct horse battery staple")
                .unwrap(),
            b"hello"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_encryption_setting_fails_the_backup() {
        let dir = test_dir("rupirate-backup-test-bad-encryption");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            archive_password: "secret".to_string(),
            encryption: "rot13".to_string(),
            include_database: false,
            ..Default::default()
        };
        let err = Backup::new(&config).run().unwrap_err();
        assert!(err.to_string().contains("BACKUP_ENCRYPTION"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_compression_level_fails_the_backup() {
        let dir = test_dir("rupirate-backup-test-bad-level");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            compression_level: 99,
            include_database: false,
            ..Default::default()
        };
        let err = Backup::new(&config).run().unwrap_err();
        assert!(err.to_string().contains("BACKUP_COMPRESSION_LEVEL"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn compression_level_zero_stores_entries_uncompressed() {
        let dir = test_dir("rupirate-backup-test-level-zero");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            compression_level: 0,
            include_database: false,
            ..Default::default()
        };
        let result = Backup::new(&config).run().unwrap();
        assert_eq!(zip_entry_bytes(&result.path, "a.txt").unwrap(), b"hello");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_filename_is_validated() {
        let dir = test_dir("rupirate-backup-test-filename");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        assert!(backup
            .run_with(&RunOptions {
                filename: Some("../escape.zip".to_string()),
                ..Default::default()
            })
            .is_err());
        assert!(backup
            .run_with(&RunOptions {
                filename: Some("no-extension".to_string()),
                ..Default::default()
            })
            .is_err());
        assert!(backup
            .run_with(&RunOptions {
                filename: Some(".zip".to_string()),
                ..Default::default()
            })
            .is_err());
        let result = backup
            .run_with(&RunOptions {
                filename: Some("my-backup.zip".to_string()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            result.path.file_name().unwrap().to_string_lossy(),
            "my-backup.zip"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_db_and_only_files_are_mutually_exclusive() {
        let dir = test_dir("rupirate-backup-test-only-both");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        assert!(backup
            .run_with(&RunOptions {
                only_db: true,
                only_files: true,
                ..Default::default()
            })
            .is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_files_skips_the_database() {
        let dir = test_dir("rupirate-backup-test-only-files");
        let db = make_db(&dir);
        let backup = Backup::new(&backup_config(&dir, &db, "sessions"));
        let result = backup
            .run_with(&RunOptions {
                only_files: true,
                ..Default::default()
            })
            .unwrap();
        let names = zip_entry_names(&result.path).unwrap();
        assert!(!names.contains(&"database.sqlite".to_string()));
        assert!(names.contains(&"a.txt".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verify_rejects_a_corrupt_archive() {
        let dir = test_dir("rupirate-backup-test-verify");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            verify: true,
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        assert!(backup.run().is_ok());
        // A truncated zip must fail verification.
        let bad = dir.join("out/broken.zip");
        std::fs::write(&bad, b"PK\x03\x04not a real zip").unwrap();
        assert!(verify_archive(&bad, None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verify_works_on_an_encrypted_archive() {
        let dir = test_dir("rupirate-backup-test-verify-encrypted");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            archive_password: "secret".to_string(),
            verify: true,
            include_database: false,
            ..Default::default()
        };
        assert!(Backup::new(&config).run().is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_keeps_copies_on_every_destination() {
        // Regression: the strategy used to run over all destinations at
        // once, so two copies of one backup thinned each other out and
        // the copy on the second destination was deleted.
        let dir = test_dir("rupirate-backup-test-clean-multi");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: format!(
                "{}, {}",
                dir.join("out1").display(),
                dir.join("out2").display()
            ),
            keep_days: 0,
            keep_daily_days: 0,
            keep_weekly_weeks: 0,
            keep_monthly_months: 0,
            keep_yearly_years: 0,
            max_storage_mb: 0,
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        backup.run().unwrap();
        backup.run().unwrap();
        assert_eq!(backup.list().len(), 4);
        // Both runs' newest copies survive on both destinations; only
        // the older copy on each destination is thinned.
        assert_eq!(backup.clean().unwrap(), 2);
        assert_eq!(backup.list_in(&dir.join("out1")).len(), 1);
        assert_eq!(backup.list_in(&dir.join("out2")).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_sqlite_file_fails_the_backup() {
        let dir = test_dir("rupirate-backup-test-missing-db");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            database_url: format!("sqlite://{}/no-such.sqlite", dir.display()),
            ..Default::default()
        };
        let err = Backup::new(&config).run().unwrap_err();
        assert!(err.to_string().contains("does not exist"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn huge_retention_values_do_not_panic() {
        let dir = test_dir("rupirate-backup-test-huge-retention");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            keep_days: u32::MAX,
            keep_daily_days: u32::MAX,
            keep_weekly_weeks: u32::MAX,
            keep_monthly_months: u32::MAX,
            keep_yearly_years: u32::MAX,
            max_storage_mb: u64::MAX,
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        backup.run().unwrap();
        assert_eq!(backup.clean().unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_uses_the_default_strategy_and_keeps_the_newest() {
        let dir = test_dir("rupirate-backup-test-clean-strategy");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            // Keep-all 0 days: every older backup is thinned by the
            // daily rule, but the newest always survives.
            keep_days: 0,
            keep_daily_days: 0,
            keep_weekly_weeks: 0,
            keep_monthly_months: 0,
            keep_yearly_years: 0,
            max_storage_mb: 0,
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        backup.run().unwrap();
        // A second archive, backdated far past every period.
        let second = backup.run().unwrap();
        let old = SystemTime::now() - std::time::Duration::from_secs(400 * 86_400);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&second.path)
            .unwrap();
        file.set_times(std::fs::FileTimes::new().set_modified(old))
            .unwrap();
        assert_eq!(backup.list().len(), 2);
        assert_eq!(backup.clean().unwrap(), 1);
        assert_eq!(backup.list().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_skips_symlinked_archives() {
        let dir = test_dir("rupirate-backup-test-list-symlink");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        backup.run().unwrap();
        #[cfg(unix)]
        {
            let outside = dir.join("outside.zip");
            std::fs::write(&outside, b"PK").unwrap();
            std::os::unix::fs::symlink(&outside, dir.join("out/link.zip")).unwrap();
            assert_eq!(backup.list().len(), 1);
            // Cleaning must not remove the symlink's target.
            assert_eq!(backup.clean().unwrap(), 0);
            assert!(outside.exists());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_database_scheme_fails_the_backup() {
        let dir = test_dir("rupirate-backup-test-unknown-scheme");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            database_url: "oracle://localhost/app".to_string(),
            ..Default::default()
        };
        let err = Backup::new(&config).run().unwrap_err();
        assert!(err.to_string().contains("unsupported database URL scheme"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_source_fails_unless_unreadable_is_ignored() {
        let dir = test_dir("rupirate-backup-test-missing-source");
        let config = BackupConfig {
            sources: dir.join("no-such-dir").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        assert!(Backup::new(&config).run().is_err());
        let tolerant = BackupConfig {
            ignore_unreadable: true,
            ..config
        };
        // Tolerating the missing source must not produce an empty
        // archive reported as success.
        let err = Backup::new(&tolerant).run().unwrap_err();
        assert!(err.to_string().contains("nothing to back up"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    struct DeleteEverything;
    impl CleanupStrategy for DeleteEverything {
        fn backups_to_delete(&self, _backups: &[BackupFile]) -> Vec<PathBuf> {
            vec![PathBuf::from("/etc/hostname")]
        }
    }

    #[test]
    fn clean_never_deletes_paths_the_destination_did_not_list() {
        let dir = test_dir("rupirate-backup-test-clean-hostile");
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, b"keep me").unwrap();
        struct DeleteVictim(PathBuf);
        impl CleanupStrategy for DeleteVictim {
            fn backups_to_delete(&self, backups: &[BackupFile]) -> Vec<PathBuf> {
                let mut paths: Vec<PathBuf> = backups.iter().map(|b| b.path.clone()).collect();
                paths.push(self.0.clone());
                paths.push(self.0.clone());
                paths
            }
        }
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let backup = Backup::new(&config);
        backup.run().unwrap();
        assert_eq!(backup.clean_with(&DeleteVictim(victim.clone())).unwrap(), 1);
        assert!(victim.exists(), "clean deleted a non-backup file");
        assert_eq!(backup.clean_with(&DeleteEverything).unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn contradictory_encryption_config_fails_closed() {
        let dir = test_dir("rupirate-backup-test-encryption-contradiction");
        let base = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        // Explicit AES mode, no password: was a silent plaintext archive.
        let no_password = BackupConfig {
            encryption: "aes256".to_string(),
            ..base.clone()
        };
        assert!(Backup::new(&no_password)
            .run()
            .unwrap_err()
            .to_string()
            .contains("BACKUP_ARCHIVE_PASSWORD is empty"));
        // Password set, encryption none: same silent plaintext.
        let none = BackupConfig {
            archive_password: "secret".to_string(),
            encryption: "none".to_string(),
            ..base.clone()
        };
        assert!(Backup::new(&none).run().is_err());
        // A typo'd mode with no password must not pass silently either.
        let typo = BackupConfig {
            encryption: "aes-256".to_string(),
            ..base
        };
        assert!(Backup::new(&typo).run().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_db_without_a_database_fails_instead_of_empty_archive() {
        let dir = test_dir("rupirate-backup-test-empty-archive");
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: true,
            database_url: String::new(),
            ..Default::default()
        };
        let err = Backup::new(&config)
            .run_with(&RunOptions {
                only_db: true,
                ..Default::default()
            })
            .unwrap_err();
        assert!(err.to_string().contains("nothing to back up"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn duplicate_entry_names_are_refused() {
        let dir = test_dir("rupirate-backup-test-duplicate-entries");
        std::fs::create_dir_all(dir.join("other")).unwrap();
        std::fs::write(dir.join("other/a.txt"), b"other").unwrap();
        let config = BackupConfig {
            sources: format!(
                "{},{}",
                dir.join("src/a.txt").display(),
                dir.join("other/a.txt").display()
            ),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let err = Backup::new(&config).run().unwrap_err();
        assert!(err.to_string().contains("two entries named"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn planted_symlink_at_archive_path_is_not_followed() {
        let dir = test_dir("rupirate-backup-test-planted-symlink");
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, b"keep me").unwrap();
        std::os::unix::fs::symlink(&victim, out.join("fixed.zip")).unwrap();
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: out.to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        };
        let result = Backup::new(&config)
            .run_with(&RunOptions {
                filename: Some("fixed.zip".to_string()),
                ..Default::default()
            })
            .unwrap();
        assert_ne!(result.path, out.join("fixed.zip"));
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep me");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn planted_symlink_on_second_destination_is_not_copied_over() {
        let dir = test_dir("rupirate-backup-test-copy-symlink");
        let out2 = dir.join("out2");
        std::fs::create_dir_all(&out2).unwrap();
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, b"keep me").unwrap();
        std::os::unix::fs::symlink(&victim, out2.join("fixed.zip")).unwrap();
        let config = BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: format!("{},{}", dir.join("out").display(), out2.display()),
            include_database: false,
            ..Default::default()
        };
        let err = Backup::new(&config)
            .run_with(&RunOptions {
                filename: Some("fixed.zip".to_string()),
                ..Default::default()
            })
            .unwrap_err();
        assert!(err.to_string().contains("symlink"));
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep me");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn security_open_source_file_refuses_symlink() {
        let dir = test_dir("rupirate-backup-test-open-nofollow");
        let outside = dir.join("outside.txt");
        std::fs::write(&outside, b"secret").unwrap();
        let link = dir.join("link.txt");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert!(open_source_file(&link).is_err());
        assert!(open_source_file(&outside).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn security_publish_archive_skips_planted_symlink_and_leaves_no_temp() {
        let dir = test_dir("rupirate-backup-test-publish-temp");
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, b"keep me").unwrap();
        std::os::unix::fs::symlink(&victim, out.join("fixed.zip")).unwrap();
        let (temp, mut file) = create_temp_archive(&out, "fixed.zip").unwrap();
        file.write_all(b"archive-bytes").unwrap();
        file.sync_all().unwrap();
        drop(file);
        let published = publish_archive(&temp, &out.join("fixed.zip")).unwrap();
        assert_eq!(published, out.join("fixed-2.zip"));
        assert!(!temp.exists());
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep me");
        assert_eq!(std::fs::read(&published).unwrap(), b"archive-bytes");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
