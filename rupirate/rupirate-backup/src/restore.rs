//! Restoring a backup archive: `backup:restore`.
//!
//! Restore is the mirror of [`Backup::run`]: it takes an archive this
//! package created and puts its files (and its database) back. The
//! archive layout decides what goes where:
//!
//! - File entries are stored relative to their source root, so they
//!   are restored under one target directory: the configured source
//!   by default, or [`RestoreOptions::target`] when given.
//! - The `database.sqlite` entry is the SQLite database. Restored in
//!   place it replaces the file `DATABASE_URL` names; restored to an
//!   explicit target it is extracted there as `database.sqlite` and
//!   the live database is not touched.
//! - `db-dumps/mysql-*.sql`, `db-dumps/postgres-*.sql`, and
//!   `db-dumps/mongo-*.archive` entries are database dumps. They are
//!   extracted under the target and reported, ready to apply with the
//!   database's own tool (`mysql`, `psql`, `mongorestore`). This
//!   package does not apply a dump to a live server.
//!
//! Safety rules, in order:
//!
//! 1. The whole archive is verified before anything is touched:
//!    every entry is read to the end (checksums and AES
//!    authentication), entry names must be plain relative paths,
//!    duplicates, symlinks, and non-regular files are refused, and a
//!    `database.sqlite` entry must carry a SQLite header. A corrupt,
//!    hostile, or wrongly-passworded archive restores nothing.
//! 2. Existing files are never overwritten unless
//!    [`RestoreOptions::overwrite`] is set. Without it, a restore
//!    that would replace anything fails listing the conflicts, and
//!    writes nothing at all.
//! 3. Each file is extracted to a temporary sibling and renamed over
//!    its destination, so a destination never holds a half-written
//!    file. Restoring a SQLite database also removes stale
//!    `-wal`/`-shm`/`-journal` sidecars, which would otherwise be
//!    replayed over the restored database.
//!
//! Restore merges into the target: files that exist in the target
//! but not in the archive are left alone. Stop the application
//! before restoring in place, so nothing writes to the files or the
//! database while they are being replaced.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::archive::is_genuine_aes;
use crate::backup::{normalize_path, Backup};
use crate::database::sqlite_path;

/// Most entries a restore will plan. Bounds the memory a hostile
/// archive can make the restore allocate for its plan; a real backup
/// of a million files restores by extracting it with a zip tool.
const MAX_RESTORE_ENTRIES: usize = 1_000_000;

/// Deepest entry path a restore will write, mirroring the nesting
/// limit the backup walk enforces when creating the archive.
const MAX_ENTRY_DEPTH: usize = 128;

/// The SQLite database entry name inside an archive. Reserved: a
/// source file with this name at the source root is the database
/// entry, never a plain file.
pub(crate) const SQLITE_ENTRY: &str = "database.sqlite";

/// Options for a single restore, from the `backup:restore` flags.
#[derive(Clone, Default)]
pub struct RestoreOptions {
    /// Directory the archive's files are restored into. `None`
    /// restores in place: files go back to the single configured
    /// source and a SQLite database replaces the configured database
    /// file. With several configured sources the archive does not
    /// record which root each file came from, so an explicit target
    /// is required.
    pub target: Option<PathBuf>,
    /// Replace existing files. Without this, a restore that would
    /// overwrite anything is refused before writing. This is the
    /// explicit confirmation a restore needs; the command spells it
    /// `--force`.
    pub overwrite: bool,
    /// Verify the archive and report what would be restored,
    /// including which existing files would be overwritten, without
    /// writing anything.
    pub dry_run: bool,
    /// Restore only the database, skipping the files.
    pub only_db: bool,
    /// Restore only the files, skipping the database.
    pub only_files: bool,
    /// Password for an encrypted archive, overriding
    /// `BACKUP_ARCHIVE_PASSWORD`. For restoring an archive made
    /// before the configured password changed. `None` uses the
    /// configured password.
    pub password: Option<String>,
    /// Refuse the restore when the entries' total uncompressed size
    /// exceeds this many bytes, checked from the archive directory
    /// before any entry is decompressed or written. `None` (the
    /// default) imposes no total cap, so a legitimately huge backup
    /// restores; set it when restoring archives from untrusted
    /// sources, where a zip bomb would otherwise fill the disk.
    pub max_total_bytes: Option<u64>,
}

impl std::fmt::Debug for RestoreOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The password is a secret: never print it.
        f.debug_struct("RestoreOptions")
            .field("target", &self.target)
            .field("overwrite", &self.overwrite)
            .field("dry_run", &self.dry_run)
            .field("only_db", &self.only_db)
            .field("only_files", &self.only_files)
            .field("password", &self.password.as_ref().map(|_| "[redacted]"))
            .field("max_total_bytes", &self.max_total_bytes)
            .finish()
    }
}

/// One entry of a restore: where it lands on disk.
#[derive(Debug, Clone)]
pub struct RestoreEntry {
    /// Entry name inside the archive, e.g. `sub/b.txt`.
    pub name: String,
    /// Path the entry is restored to.
    pub destination: PathBuf,
    /// Uncompressed size in bytes. Zero for directories.
    pub size_bytes: u64,
    /// Whether this entry is the database: the SQLite file or a
    /// MySQL/PostgreSQL/MongoDB dump.
    pub is_database: bool,
    /// Whether this entry is a directory.
    pub is_dir: bool,
}

/// The result of a restore (or, with `dry_run`, of the plan).
#[derive(Debug, Clone)]
pub struct RestoreResult {
    /// The archive that was restored.
    pub archive: PathBuf,
    /// Directory the files were restored into.
    pub target: PathBuf,
    /// Files restored, counting the database entry, like
    /// `BackupResult::files`. Directories are not counted.
    pub files: usize,
    /// Uncompressed bytes restored.
    pub bytes: u64,
    /// Whether this was a dry run: nothing was written.
    pub dry_run: bool,
    /// Every entry restored (or that would be), in archive order.
    pub entries: Vec<RestoreEntry>,
    /// Existing paths the restore overwrote (or, in a dry run,
    /// would overwrite). Empty when nothing existed in the way.
    pub conflicts: Vec<PathBuf>,
}

/// What an archive entry is, from its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    File,
    Directory,
    Sqlite,
    Dump,
}

impl EntryKind {
    fn is_database(self) -> bool {
        matches!(self, EntryKind::Sqlite | EntryKind::Dump)
    }
}

fn classify(name: &str, is_dir: bool) -> EntryKind {
    if is_dir {
        return EntryKind::Directory;
    }
    if name == SQLITE_ENTRY {
        return EntryKind::Sqlite;
    }
    if let Some(dump) = name.strip_prefix("db-dumps/") {
        let is_dump = !dump.contains('/')
            && ((dump.starts_with("mysql-") || dump.starts_with("postgres-"))
                && dump.ends_with(".sql")
                || dump.starts_with("mongo-") && dump.ends_with(".archive"));
        if is_dump {
            return EntryKind::Dump;
        }
    }
    EntryKind::File
}

/// One verified archive entry, before destinations are resolved.
struct RawEntry {
    index: usize,
    name: String,
    relative: PathBuf,
    size_bytes: u64,
    kind: EntryKind,
}

/// One planned restore step.
struct PlanEntry {
    index: usize,
    name: String,
    destination: PathBuf,
    size_bytes: u64,
    kind: EntryKind,
}

impl Backup {
    /// Restore a backup archive with the default options: in place,
    /// refusing to overwrite anything that exists. Set
    /// [`RestoreOptions::overwrite`] (the command's `--force`) to
    /// replace existing files.
    pub fn restore(&self, archive: &Path) -> laravel::Result<RestoreResult> {
        self.restore_with(archive, &RestoreOptions::default())
    }

    /// Restore a backup archive with per-restore options (from the
    /// `backup:restore` flags). The archive is verified in full
    /// before anything is written; see the module documentation for
    /// the safety rules and where each entry lands.
    ///
    /// ```no_run
    /// use std::path::Path;
    /// use rupirate_backup::{Backup, BackupConfig, RestoreOptions};
    ///
    /// # fn main() -> laravel::Result<()> {
    /// let backup = Backup::new(&BackupConfig::default());
    /// // See what a restore would do, writing nothing.
    /// let plan = backup.restore_with(
    ///     Path::new("storage/app/backups/shop-20261208-013000.zip"),
    ///     &RestoreOptions { dry_run: true, ..Default::default() },
    /// )?;
    /// for entry in &plan.entries {
    ///     println!("{} -> {}", entry.name, entry.destination.display());
    /// }
    /// // Restore for real, replacing existing files.
    /// let result = backup.restore_with(
    ///     Path::new("storage/app/backups/shop-20261208-013000.zip"),
    ///     &RestoreOptions { overwrite: true, ..Default::default() },
    /// )?;
    /// println!("Restored {} file(s), {} bytes", result.files, result.bytes);
    /// # Ok(())
    /// # }
    /// ```
    pub fn restore_with(
        &self,
        archive: &Path,
        options: &RestoreOptions,
    ) -> laravel::Result<RestoreResult> {
        if options.only_db && options.only_files {
            return Err(laravel::Error::msg(
                "backup:restore cannot combine --only-db and --only-files",
            ));
        }
        let password = self.restore_password(options);
        // Verify first, plan second, write last: a corrupt or hostile
        // archive must fail before a single byte on disk changes.
        let (raw, zip) = verify_and_read(archive, password.as_deref(), options.max_total_bytes)?;
        let selected: Vec<RawEntry> = raw
            .into_iter()
            .filter(|entry| {
                if options.only_db {
                    entry.kind.is_database()
                } else if options.only_files {
                    !entry.kind.is_database()
                } else {
                    true
                }
            })
            .collect();
        if !selected
            .iter()
            .any(|entry| entry.kind != EntryKind::Directory)
        {
            if options.only_db {
                return Err(laravel::Error::msg(format!(
                    "nothing to restore: {} contains no database dump",
                    archive.display()
                )));
            }
            if options.only_files {
                return Err(laravel::Error::msg(format!(
                    "nothing to restore: {} contains no files",
                    archive.display()
                )));
            }
        }
        let (target, plan) = self.plan_restore(archive, options, selected)?;
        let conflicts = check_conflicts(archive, &target, &plan)?;
        let files = plan
            .iter()
            .filter(|entry| entry.kind != EntryKind::Directory)
            .count();
        let bytes: u64 = plan.iter().map(|entry| entry.size_bytes).sum();
        let entries: Vec<RestoreEntry> = plan
            .iter()
            .map(|entry| RestoreEntry {
                name: entry.name.clone(),
                destination: entry.destination.clone(),
                size_bytes: entry.size_bytes,
                is_database: entry.kind.is_database(),
                is_dir: entry.kind == EntryKind::Directory,
            })
            .collect();
        if options.dry_run {
            return Ok(RestoreResult {
                archive: archive.to_path_buf(),
                target,
                files,
                bytes,
                dry_run: true,
                entries,
                conflicts,
            });
        }
        if !options.overwrite && !conflicts.is_empty() {
            return Err(laravel::Error::msg(format!(
                "refusing to overwrite {} existing file(s): {}; restore with overwrite enabled (--force) to replace them, or run a dry run (--dry-run) to see the full plan",
                conflicts.len(),
                display_paths(&conflicts)
            )));
        }
        extract(
            archive,
            zip,
            &target,
            &plan,
            password.as_deref(),
            options.overwrite,
        )?;
        Ok(RestoreResult {
            archive: archive.to_path_buf(),
            target,
            files,
            bytes,
            dry_run: false,
            entries,
            conflicts,
        })
    }

    /// The archive password for a restore: the per-restore override,
    /// else the configured password, else none.
    fn restore_password(&self, options: &RestoreOptions) -> Option<Vec<u8>> {
        if let Some(password) = &options.password {
            return (!password.is_empty()).then(|| password.clone().into_bytes());
        }
        let configured = self.archive_password();
        (!configured.is_empty()).then(|| configured.as_bytes().to_vec())
    }

    /// Resolve every selected entry to its destination. Returns the
    /// file target and the plan, in archive order.
    fn plan_restore(
        &self,
        archive: &Path,
        options: &RestoreOptions,
        selected: Vec<RawEntry>,
    ) -> laravel::Result<(PathBuf, Vec<PlanEntry>)> {
        let explicit_target = options.target.is_some();
        // The target is only needed when an entry lands under it. A
        // database-only restore of a SQLite archive goes straight to
        // the configured database file, whatever the sources are.
        let needs_target =
            explicit_target || selected.iter().any(|entry| entry.kind != EntryKind::Sqlite);
        let target = if needs_target {
            self.restore_target(options)?
        } else {
            self.sqlite_destination()?
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."))
        };
        let mut plan = Vec::with_capacity(selected.len());
        let mut destinations: HashSet<String> = HashSet::new();
        for entry in selected {
            let destination = match entry.kind {
                EntryKind::Sqlite if !explicit_target => self.sqlite_destination()?,
                _ => target.join(&entry.relative),
            };
            // Case-folded: on a case-insensitive filesystem (the
            // default on Windows and macOS) `A.txt` and `a.txt` are
            // the same destination, and the second entry would
            // silently overwrite the first.
            let destination_key = normalize_path(&destination)
                .to_string_lossy()
                .to_lowercase();
            if !destinations.insert(destination_key) {
                return Err(laravel::Error::msg(format!(
                    "refusing to restore {}: two entries would be written to {}",
                    archive.display(),
                    destination.display()
                )));
            }
            plan.push(PlanEntry {
                index: entry.index,
                name: entry.name,
                destination,
                size_bytes: entry.size_bytes,
                kind: entry.kind,
            });
        }
        // An entry that is a file where another entry needs a
        // directory (`a` and `a/b`) can never be extracted; refuse
        // the archive instead of failing halfway through.
        let file_destinations: HashSet<PathBuf> = plan
            .iter()
            .filter(|entry| entry.kind != EntryKind::Directory)
            .map(|entry| normalize_path(&entry.destination))
            .collect();
        for entry in &plan {
            let mut ancestor = normalize_path(&entry.destination);
            while ancestor.pop() {
                if file_destinations.contains(&ancestor) {
                    return Err(laravel::Error::msg(format!(
                        "refusing to restore {}: entry {:?} sits under another entry that is a file",
                        archive.display(),
                        entry.name
                    )));
                }
            }
        }
        Ok((target, plan))
    }

    /// The directory files are restored into: the explicit target, or
    /// the single configured source (its parent when the source is a
    /// file). Several sources are ambiguous, because entries are
    /// stored relative to their root and the archive does not record
    /// which root each came from.
    fn restore_target(&self, options: &RestoreOptions) -> laravel::Result<PathBuf> {
        if let Some(target) = &options.target {
            if target.as_os_str().is_empty() {
                return Err(laravel::Error::msg("restore target must not be empty"));
            }
            return Ok(target.clone());
        }
        match self.sources() {
            [] => Err(laravel::Error::msg(
                "no restore target: pass a target (--target) or configure BACKUP_SOURCES",
            )),
            [source] => {
                if source.is_file() {
                    Ok(source
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| PathBuf::from(".")))
                } else {
                    Ok(source.clone())
                }
            }
            sources => Err(laravel::Error::msg(format!(
                "{} backup sources are configured and the archive does not record which source each file came from; pass an explicit restore target (--target)",
                sources.len()
            ))),
        }
    }

    /// Where an in-place SQLite restore lands: the file
    /// `DATABASE_URL` names.
    fn sqlite_destination(&self) -> laravel::Result<PathBuf> {
        sqlite_path(self.database_url()).ok_or_else(|| {
            laravel::Error::msg(
                "the archive contains a SQLite database but DATABASE_URL does not name a SQLite file; pass a restore target (--target) to extract it there instead, or restore only the files (--only-files)",
            )
        })
    }
}

/// Open the archive and verify every entry before anything is
/// touched: read each entry to the end so checksums and AES
/// authentication are checked, refuse unsafe names, duplicates,
/// symlinks, and non-regular files, and check the SQLite header.
/// Returns the verified entries in archive order.
fn verify_and_read(
    archive: &Path,
    password: Option<&[u8]>,
    max_total_bytes: Option<u64>,
) -> laravel::Result<(Vec<RawEntry>, zip::ZipArchive<File>)> {
    // The verified archive handle is handed to `extract`: reopening
    // by path would let a swapped archive file substitute unverified
    // contents between verification and extraction (TOCTOU).
    let file = File::open(archive).map_err(|error| {
        laravel::Error::msg(format!(
            "cannot open backup archive {}: {error}",
            archive.display()
        ))
    })?;
    if !file.metadata().map(|meta| meta.is_file()).unwrap_or(false) {
        return Err(laravel::Error::msg(format!(
            "backup archive {} is not a file",
            archive.display()
        )));
    }
    let mut zip = zip::ZipArchive::new(file).map_err(|error| {
        laravel::Error::msg(format!(
            "backup archive {} is corrupt or not a zip archive: {error}",
            archive.display()
        ))
    })?;
    if zip.is_empty() {
        return Err(laravel::Error::msg(format!(
            "backup archive {} is empty; there is nothing to restore",
            archive.display()
        )));
    }
    if zip.len() > MAX_RESTORE_ENTRIES {
        return Err(laravel::Error::msg(format!(
            "backup archive {} has {} entries, over the {MAX_RESTORE_ENTRIES} entry restore limit; extract it with a zip tool instead",
            archive.display(),
            zip.len()
        )));
    }
    let mut entries = Vec::with_capacity(zip.len());
    let mut names: HashSet<String> = HashSet::new();
    let mut total_bytes: u64 = 0;
    for index in 0..zip.len() {
        let (name, size_bytes, is_dir, encrypted, is_aes) = {
            let entry = open_entry(&mut zip, index, password).map_err(|error| {
                if is_password_required(&error) {
                    laravel::Error::msg(format!(
                        "backup archive {} is encrypted; set BACKUP_ARCHIVE_PASSWORD to the password it was created with",
                        archive.display()
                    ))
                } else {
                    laravel::Error::msg(format!(
                        "backup archive {} failed verification (corrupt archive or wrong password): {error}",
                        archive.display()
                    ))
                }
            })?;
            let name = entry
                .name()
                .map_err(|error| {
                    laravel::Error::msg(format!(
                        "backup archive {} has an entry with an unreadable name: {error}",
                        archive.display()
                    ))
                })?
                .into_owned();
            if entry.is_symlink() {
                return Err(refuse(archive, &name, "is a symlink"));
            }
            // A backup holds regular files and directories only. A
            // fifo, device, or socket entry is refused, whatever its
            // name says.
            if let Some(mode) = entry.unix_mode() {
                let file_type = mode & 0o170000;
                if file_type != 0 && file_type != 0o100000 && file_type != 0o040000 {
                    return Err(refuse(archive, &name, "is not a regular file"));
                }
            }
            // Genuine AES is method 99 plus the AES extra field; a
            // ZipCrypto entry with a forged extra field is not AES.
            let is_aes = is_genuine_aes(&entry);
            (
                name,
                entry.size(),
                entry.is_dir(),
                entry.encrypted(),
                is_aes,
            )
        };
        // Encryption downgrade: traditional ZipCrypto is broken
        // (known-plaintext attacks, no authentication). Backups this
        // package writes are AES; a ZipCrypto archive is foreign or
        // hostile and is refused even with the right password.
        if encrypted && !is_aes {
            return Err(refuse(
                archive,
                &name,
                "uses legacy ZipCrypto encryption, which is not accepted; re-create the archive with AES encryption",
            ));
        }
        // A password means an encrypted archive is expected: a
        // plaintext file entry is a downgrade / mixed archive and
        // is refused, never silently restored. Directory entries
        // carry no contents and are exempt.
        if password.is_some() && !is_dir && !encrypted {
            return Err(refuse(
                archive,
                &name,
                "is plaintext in an archive restored with a password; mixed or downgraded archives are not accepted",
            ));
        }
        total_bytes = total_bytes.checked_add(size_bytes).ok_or_else(|| {
            laravel::Error::msg(format!(
                "backup archive {} declares an implausible total size",
                archive.display()
            ))
        })?;
        if let Some(limit) = max_total_bytes {
            if total_bytes > limit {
                return Err(laravel::Error::msg(format!(
                    "backup archive {} would restore {total_bytes} bytes, over the {limit} byte restore limit",
                    archive.display()
                )));
            }
        }
        let relative = safe_relative_path(archive, &name, is_dir)?;
        if !names.insert(name.clone()) {
            return Err(refuse(archive, &name, "appears twice in the archive"));
        }
        let kind = classify(&name, is_dir);
        // Read the entry to the end, discarding the bytes: this is
        // the integrity check, and it happens before any write.
        let mut sink = HeadSink::default();
        {
            let mut entry = open_entry(&mut zip, index, password).map_err(|error| {
                laravel::Error::msg(format!(
                    "backup archive {} failed verification at entry {name:?}: {error}",
                    archive.display()
                ))
            })?;
            // Cap actual decompressed bytes at the declared size
            // (and the remaining total budget): a lying header
            // must abort, not stream unbounded.
            let cap = match max_total_bytes {
                Some(limit) => size_bytes.min(limit.saturating_sub(total_bytes - size_bytes)),
                None => size_bytes,
            };
            std::io::copy(&mut entry.by_ref().take(cap.saturating_add(1)), &mut sink)
                .map_err(|error| {
                laravel::Error::msg(format!(
                    "backup archive {} failed verification at entry {name:?} (corrupt archive or wrong password): {error}",
                    archive.display()
                ))
            })?;
        }
        if sink.count != size_bytes {
            return Err(laravel::Error::msg(format!(
                "backup archive {} failed verification at entry {name:?}: entry declares {size_bytes} bytes but holds {}",
                archive.display(),
                sink.count
            )));
        }
        if kind == EntryKind::Sqlite && sink.head != b"SQLite format 3\0" {
            return Err(laravel::Error::msg(format!(
                "backup archive {} failed verification: its {SQLITE_ENTRY} entry is not a SQLite database",
                archive.display()
            )));
        }
        entries.push(RawEntry {
            index,
            name,
            relative,
            size_bytes,
            kind,
        });
    }
    Ok((entries, zip))
}

fn refuse(archive: &Path, name: &str, why: &str) -> laravel::Error {
    laravel::Error::msg(format!(
        "refusing to restore {}: entry {name:?} {why}",
        archive.display()
    ))
}

/// The entry name as a safe relative path, or a refusal. A backup
/// writes plain relative paths joined with `/`, so anything else
/// (absolute, `..`, `.` or empty components, backslashes, control
/// characters, a drive prefix) is a hostile or foreign archive and
/// is refused rather than sanitized into a different file.
fn safe_relative_path(archive: &Path, name: &str, is_dir: bool) -> laravel::Result<PathBuf> {
    let trimmed = if is_dir {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };
    let components: Vec<&str> = trimmed.split('/').collect();
    let drive_prefix = components.first().is_some_and(|first| {
        first.len() == 2 && first.as_bytes()[0].is_ascii_alphabetic() && first.as_bytes()[1] == b':'
    });
    if trimmed.is_empty()
        || drive_prefix
        || name.len() > 4096
        || components.len() > MAX_ENTRY_DEPTH
        || components.iter().any(|c| {
            c.is_empty()
                || *c == "."
                || *c == ".."
                || c.len() > 255
                // Windows: `:` starts an NTFS alternate data stream,
                // a trailing dot or space is stripped by the OS (so
                // `a.txt.` collides with `a.txt`), and device names
                // are not files at all.
                || c.contains(':')
                || c.ends_with('.')
                || c.ends_with(' ')
                || is_windows_device_name(c)
        })
        || name.contains('\\')
        || name.chars().any(char::is_control)
    {
        return Err(refuse(
            archive,
            name,
            "is not a plain relative path inside the restore target",
        ));
    }
    Ok(components.iter().collect())
}

fn is_windows_device_name(component: &str) -> bool {
    let stem = component.split('.').next().unwrap_or(component);
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit()
            && upper.as_bytes()[3] != b'0')
}

/// Counts bytes and keeps the first 16, for the SQLite header check,
/// without buffering the entry.
#[derive(Default)]
struct HeadSink {
    head: Vec<u8>,
    count: u64,
}

impl Write for HeadSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.head.len() < 16 {
            let take = (16 - self.head.len()).min(buf.len());
            self.head.extend_from_slice(&buf[..take]);
        }
        self.count += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Open one entry for reading. An encrypted entry cannot even be
/// opened without its password, so a plain open first probes
/// whether the entry is encrypted: it succeeds on a plain entry
/// and refuses an encrypted one. The entry is then reopened the
/// right way. A wrong password fails the decrypting open or the
/// read that follows; either way nothing has been written yet.
fn open_entry<'a>(
    zip: &'a mut zip::ZipArchive<File>,
    index: usize,
    password: Option<&[u8]>,
) -> Result<zip::read::ZipFile<'a, File>, zip::result::ZipError> {
    let encrypted = match zip.by_index(index) {
        Ok(entry) => entry.encrypted(),
        Err(error) if is_password_required(&error) => true,
        Err(error) => return Err(error),
    };
    match (encrypted, password) {
        (true, Some(password)) => zip.by_index_decrypt(index, password),
        _ => zip.by_index(index),
    }
}

/// Whether a zip error is the encrypted-entry refusal.
fn is_password_required(error: &zip::result::ZipError) -> bool {
    matches!(
        error,
        zip::result::ZipError::UnsupportedArchive(message)
            if *message == zip::result::ZipError::PASSWORD_REQUIRED
    )
}

/// Check the plan against the disk before writing: hard refusals
/// (a directory where a file must land, a symlinked ancestor, the
/// archive itself as a destination) are errors; existing files the
/// restore would replace are returned as conflicts for the caller
/// to refuse or report.
fn check_conflicts(
    archive: &Path,
    target: &Path,
    plan: &[PlanEntry],
) -> laravel::Result<Vec<PathBuf>> {
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if !meta.is_dir() && !meta.file_type().is_symlink() {
            return Err(laravel::Error::msg(format!(
                "restore target {} exists and is not a directory",
                target.display()
            )));
        }
    }
    let archive_identities = path_identities(archive);
    let mut conflicts = Vec::new();
    for entry in plan {
        let destination = &entry.destination;
        if path_identities(destination)
            .iter()
            .any(|identity| archive_identities.contains(identity))
        {
            return Err(laravel::Error::msg(format!(
                "refusing to restore {}: entry {:?} would overwrite the archive itself",
                archive.display(),
                entry.name
            )));
        }
        check_ancestors(target, entry)?;
        match std::fs::symlink_metadata(destination) {
            Ok(meta) => {
                if entry.kind == EntryKind::Directory {
                    if !meta.is_dir() {
                        return Err(laravel::Error::msg(format!(
                            "refusing to restore: {} exists and is not a directory",
                            destination.display()
                        )));
                    }
                } else if meta.is_dir() {
                    return Err(laravel::Error::msg(format!(
                        "refusing to restore: {} exists and is a directory",
                        destination.display()
                    )));
                } else {
                    conflicts.push(destination.clone());
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        if entry.kind == EntryKind::Sqlite {
            for sidecar in sqlite_sidecars(destination) {
                match std::fs::symlink_metadata(&sidecar) {
                    Ok(meta) if meta.is_dir() => {
                        return Err(laravel::Error::msg(format!(
                            "refusing to restore: {} exists and is a directory",
                            sidecar.display()
                        )));
                    }
                    Ok(_) => conflicts.push(sidecar),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
    Ok(conflicts)
}

/// Refuse a destination whose path below the target crosses a
/// symlink or a file: writing through either would land outside the
/// target or fail halfway. The target itself is the caller's own
/// choice and may be a symlink; what sits below it may not.
fn check_ancestors(target: &Path, entry: &PlanEntry) -> laravel::Result<()> {
    let Ok(relative) = entry.destination.strip_prefix(target) else {
        // The in-place SQLite destination lives outside the target;
        // its parent is the caller's configured database directory.
        return Ok(());
    };
    let mut ancestor = target.to_path_buf();
    let components: Vec<_> = relative.components().collect();
    for component in &components[..components.len().saturating_sub(1)] {
        ancestor.push(component.as_os_str());
        match std::fs::symlink_metadata(&ancestor) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(laravel::Error::msg(format!(
                    "refusing to restore: {} is a symlink; restoring through it would write outside the target",
                    ancestor.display()
                )));
            }
            Ok(meta) if !meta.is_dir() => {
                return Err(laravel::Error::msg(format!(
                    "refusing to restore: {} exists and is not a directory",
                    ancestor.display()
                )));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// The `-wal`, `-shm`, and `-journal` files SQLite keeps beside a
/// database. Left behind after a restore, a stale `-wal` would be
/// replayed over the restored database.
fn sqlite_sidecars(database: &Path) -> Vec<PathBuf> {
    ["-wal", "-shm", "-journal"]
        .iter()
        .map(|suffix| {
            let mut name = database.as_os_str().to_owned();
            name.push(suffix);
            PathBuf::from(name)
        })
        .collect()
}

/// Lexical and canonical spellings of a path, for recognizing the
/// archive itself among the destinations even through a symlinked
/// target directory.
fn path_identities(path: &Path) -> HashSet<PathBuf> {
    let mut identities = HashSet::new();
    identities.insert(normalize_path(path));
    if let Ok(canonical) = std::fs::canonicalize(path) {
        identities.insert(canonical);
    } else if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        if let Ok(canonical_parent) = std::fs::canonicalize(parent) {
            identities.insert(canonical_parent.join(name));
        }
    }
    identities
}

/// Write the plan to disk. Every file goes to a temporary sibling
/// first and is renamed over its destination, so no destination
/// ever holds a half-written file. The archive was verified in
/// full before this runs; a failure here is an I/O failure (a full
/// disk, a permission change), and the error says how much was
/// already restored.
fn extract(
    archive: &Path,
    mut zip: zip::ZipArchive<File>,
    target: &Path,
    plan: &[PlanEntry],
    password: Option<&[u8]>,
    overwrite: bool,
) -> laravel::Result<()> {
    let mut restored = 0usize;
    for entry in plan {
        let step = extract_entry(&mut zip, target, entry, password, overwrite);
        if let Err(error) = step {
            return Err(laravel::Error::msg(format!(
                "restore of {} failed at entry {:?} after {restored} file(s) were already restored: {error}",
                archive.display(),
                entry.name
            )));
        }
        if entry.kind != EntryKind::Directory {
            restored += 1;
        }
    }
    Ok(())
}

fn extract_entry(
    zip: &mut zip::ZipArchive<File>,
    target: &Path,
    entry: &PlanEntry,
    password: Option<&[u8]>,
    overwrite: bool,
) -> laravel::Result<()> {
    // Re-check ancestors at write time, not only at plan time: a
    // directory swapped for a symlink after the conflict check must
    // not redirect this entry outside the target.
    check_ancestors(target, entry)?;
    if entry.kind == EntryKind::Directory {
        std::fs::create_dir_all(&entry.destination)?;
        match std::fs::symlink_metadata(&entry.destination) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
            _ => {
                return Err(laravel::Error::msg(format!(
                    "refusing to restore: {} is not a directory",
                    entry.destination.display()
                )))
            }
        }
        return Ok(());
    }
    if entry.kind == EntryKind::Sqlite && !overwrite {
        for sidecar in sqlite_sidecars(&entry.destination) {
            if std::fs::symlink_metadata(&sidecar).is_ok() {
                return Err(laravel::Error::msg(format!(
                    "refusing to restore: {} appeared during the restore",
                    sidecar.display()
                )));
            }
        }
    }
    let parent = entry.destination.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    check_ancestors(target, entry)?;
    // The database and its dumps hold the whole database: owner-only,
    // like the archive. Plain files are restored readable, the way
    // the application expects its uploads.
    let mode = if entry.kind.is_database() {
        0o600
    } else {
        0o644
    };
    let (temp, mut output) = create_temp_sibling(&entry.destination, mode)?;
    let written = (|| -> laravel::Result<u64> {
        let mut source = open_entry(zip, entry.index, password)?;
        let count = std::io::copy(
            &mut source.by_ref().take(entry.size_bytes.saturating_add(1)),
            &mut output,
        )?;
        output.sync_all()?;
        Ok(count)
    })();
    let count = match written {
        Ok(count) => count,
        Err(error) => {
            drop(output);
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
    };
    drop(output);
    if count != entry.size_bytes {
        let _ = std::fs::remove_file(&temp);
        return Err(laravel::Error::msg(format!(
            "entry {:?} declares {} bytes but holds {count}",
            entry.name, entry.size_bytes
        )));
    }
    // Rename replaces the destination itself, never following a
    // symlink sitting there. Without overwrite, hard-link instead:
    // linking fails atomically if the destination appeared after
    // the conflict check, where rename would silently replace it.
    let placed = if overwrite {
        std::fs::rename(&temp, &entry.destination)
    } else {
        match std::fs::hard_link(&temp, &entry.destination) {
            Ok(()) => std::fs::remove_file(&temp),
            Err(error) => Err(error),
        }
    };
    if let Err(error) = placed {
        let _ = std::fs::remove_file(&temp);
        return Err(error.into());
    }
    if entry.kind == EntryKind::Sqlite {
        for sidecar in sqlite_sidecars(&entry.destination) {
            match std::fs::remove_file(&sidecar) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(laravel::Error::msg(format!(
                        "database restored to {} but stale sidecar {} could not be removed: {error}; remove it before starting the application",
                        entry.destination.display(),
                        sidecar.display()
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Create a unique temporary file beside the destination, so the
/// rename over it stays on one filesystem. `create_new` means a
/// planted symlink at the temporary path is never followed.
fn create_temp_sibling(destination: &Path, mode: u32) -> laravel::Result<(PathBuf, File)> {
    let dir = destination.parent().unwrap_or_else(|| Path::new("."));
    let name = destination
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    for n in 1..=100 {
        let candidate = dir.join(format!(".{name}.restore-{}-{n}.tmp", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(mode);
        }
        #[cfg(not(unix))]
        let _ = mode;
        match options.open(&candidate) {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(laravel::Error::msg(format!(
        "could not create a temporary file beside {}",
        destination.display()
    )))
}

/// Up to ten paths, comma-separated, for an error message.
fn display_paths(paths: &[PathBuf]) -> String {
    let shown: Vec<String> = paths
        .iter()
        .take(10)
        .map(|path| path.display().to_string())
        .collect();
    if paths.len() > shown.len() {
        format!(
            "{} and {} more",
            shown.join(", "),
            paths.len() - shown.len()
        )
    } else {
        shown.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::BackupConfig;

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/sub")).unwrap();
        std::fs::write(dir.join("src/a.txt"), b"hello").unwrap();
        std::fs::write(dir.join("src/sub/b.txt"), b"world").unwrap();
        dir
    }

    fn files_config(dir: &Path) -> BackupConfig {
        BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: false,
            ..Default::default()
        }
    }

    fn sqlite3(db: &Path, sql: &str) -> String {
        let output = std::process::Command::new("sqlite3")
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
            "CREATE TABLE sessions (id TEXT PRIMARY KEY); \
             CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT); \
             INSERT INTO sessions VALUES ('sess-live'); \
             INSERT INTO users VALUES (1, 'Ada');",
        );
        db
    }

    fn db_config(dir: &Path, db: &Path) -> BackupConfig {
        BackupConfig {
            sources: dir.join("src").to_string_lossy().into_owned(),
            destination: dir.join("out").to_string_lossy().into_owned(),
            include_database: true,
            database_url: format!("sqlite://{}", db.display()),
            ..Default::default()
        }
    }

    /// Craft an archive by hand, for entries a real backup never
    /// writes (hostile names, dumps, duplicates).
    fn craft_archive(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        for (name, bytes) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn round_trip_files_and_sqlite_to_a_target() {
        let dir = test_dir("rupirate-backup-test-restore-target");
        let db = make_db(&dir);
        let backup = Backup::new(&db_config(&dir, &db));
        let archive = backup.run().unwrap().path;

        let target = dir.join("restored");
        let result = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(target.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(result.files, 3);
        assert!(!result.dry_run);
        assert!(result.conflicts.is_empty());
        assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(target.join("sub/b.txt")).unwrap(), b"world");
        let restored_db = target.join("database.sqlite");
        assert_eq!(sqlite3(&restored_db, "SELECT name FROM users;"), "Ada");
        // The archived copy had its sessions emptied; the restore
        // brings back exactly what was archived.
        assert_eq!(sqlite3(&restored_db, "SELECT COUNT(*) FROM sessions;"), "0");
        // Extracting to a target never touches the live database.
        assert_eq!(sqlite3(&db, "SELECT COUNT(*) FROM sessions;"), "1");
        let database_entry = result
            .entries
            .iter()
            .find(|entry| entry.name == "database.sqlite")
            .unwrap();
        assert!(database_entry.is_database);
        assert_eq!(database_entry.destination, restored_db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trip_in_place_restores_source_and_database() {
        let dir = test_dir("rupirate-backup-test-restore-in-place");
        let db = make_db(&dir);
        let backup = Backup::new(&db_config(&dir, &db));
        let archive = backup.run().unwrap().path;

        // Damage the live app: changed file, changed row, stale WAL
        // sidecar, plus an extra file the archive does not hold.
        std::fs::write(dir.join("src/a.txt"), b"damaged").unwrap();
        sqlite3(&db, "UPDATE users SET name = 'Mallory';");
        let mut wal = db.as_os_str().to_owned();
        wal.push("-wal");
        std::fs::write(PathBuf::from(&wal), b"stale").unwrap();
        std::fs::write(dir.join("src/extra.txt"), b"keep me").unwrap();

        let result = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    overwrite: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(result.target, dir.join("src"));
        assert_eq!(std::fs::read(dir.join("src/a.txt")).unwrap(), b"hello");
        assert_eq!(sqlite3(&db, "SELECT name FROM users;"), "Ada");
        assert!(
            !PathBuf::from(&wal).exists(),
            "stale -wal sidecar must be removed"
        );
        // Restore merges: files absent from the archive stay.
        assert_eq!(
            std::fs::read(dir.join("src/extra.txt")).unwrap(),
            b"keep me"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&db).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "restored database must be owner-only");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn overwrite_is_refused_without_the_confirm_option() {
        let dir = test_dir("rupirate-backup-test-restore-refuse-overwrite");
        let backup = Backup::new(&files_config(&dir));
        let archive = backup.run().unwrap().path;

        // In place, every file already exists: refused, untouched.
        let err = backup.restore(&archive).unwrap_err();
        assert!(err.to_string().contains("refusing to overwrite"), "{err}");
        assert!(err.to_string().contains("--force"), "{err}");
        assert_eq!(std::fs::read(dir.join("src/a.txt")).unwrap(), b"hello");

        // One conflicting file in a fresh target refuses the whole
        // restore: the other entry is not written either.
        let target = dir.join("restored");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("a.txt"), b"mine").unwrap();
        let err = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(target.clone()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("refusing to overwrite"), "{err}");
        assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"mine");
        assert!(!target.join("sub/b.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_archive_is_refused_and_touches_nothing() {
        let dir = test_dir("rupirate-backup-test-restore-corrupt");
        // Stored (uncompressed) so a flipped byte is a checksum
        // failure, not a decompression accident.
        let config = BackupConfig {
            compression_level: 0,
            ..files_config(&dir)
        };
        let backup = Backup::new(&config);
        let archive = backup.run().unwrap().path;
        let mut bytes = std::fs::read(&archive).unwrap();
        let at = bytes
            .windows(5)
            .position(|window| window == b"hello")
            .expect("stored entry content is in the archive");
        bytes[at] ^= 0xFF;
        let corrupt = dir.join("corrupt.zip");
        std::fs::write(&corrupt, &bytes).unwrap();

        let target = dir.join("restored");
        let err = backup
            .restore_with(
                &corrupt,
                &RestoreOptions {
                    target: Some(target.clone()),
                    overwrite: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("failed verification"), "{err}");
        assert!(!target.exists(), "corrupt archive created the target");

        // A truncated archive is refused the same way.
        let truncated = dir.join("truncated.zip");
        std::fs::write(&truncated, &bytes[..bytes.len() / 2]).unwrap();
        assert!(backup
            .restore_with(
                &truncated,
                &RestoreOptions {
                    target: Some(target.clone()),
                    overwrite: true,
                    ..Default::default()
                },
            )
            .is_err());
        assert!(!target.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dry_run_touches_nothing_and_reports_conflicts() {
        let dir = test_dir("rupirate-backup-test-restore-dry-run");
        let backup = Backup::new(&files_config(&dir));
        let archive = backup.run().unwrap().path;

        let target = dir.join("restored");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("a.txt"), b"mine").unwrap();
        let plan = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(target.clone()),
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(plan.dry_run);
        assert_eq!(plan.files, 2);
        assert_eq!(plan.bytes, 10);
        assert_eq!(plan.conflicts, vec![target.join("a.txt")]);
        assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"mine");
        assert!(!target.join("sub").exists(), "dry run created files");

        // A dry run does not even create a missing target.
        let missing = dir.join("nowhere");
        backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(missing.clone()),
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(!missing.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn encrypted_archive_restores_with_its_password_only() {
        let dir = test_dir("rupirate-backup-test-restore-encrypted");
        let config = BackupConfig {
            archive_password: "correct horse battery staple".to_string(),
            ..files_config(&dir)
        };
        let backup = Backup::new(&config);
        let archive = backup.run().unwrap().path;

        let target = dir.join("restored");
        let result = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(target.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(result.files, 2);
        assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"hello");

        // Wrong password: refused during verification, nothing written.
        let other = dir.join("other");
        let err = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(other.clone()),
                    password: Some("hunter2-secret".to_string()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(!err.to_string().contains("hunter2-secret"), "{err}");
        assert!(!other.exists());

        // No password configured at all: a clear refusal, not garbage.
        let plain = Backup::new(&files_config(&dir));
        let err = plain
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(other.clone()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("encrypted"), "{err}");
        assert!(!other.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hostile_entries_are_refused() {
        let dir = test_dir("rupirate-backup-test-restore-hostile");
        let backup = Backup::new(&files_config(&dir));
        let target = dir.join("restored");
        let options = RestoreOptions {
            target: Some(target.clone()),
            overwrite: true,
            ..Default::default()
        };
        for (label, entries) in [
            ("traversal", vec![("../evil.txt", b"x".as_slice())]),
            (
                "nested-traversal",
                vec![("a/../../evil.txt", b"x".as_slice())],
            ),
            ("absolute", vec![("/evil.txt", b"x".as_slice())]),
            ("backslash", vec![("..\\evil.txt", b"x".as_slice())]),
            ("dot", vec![("./evil.txt", b"x".as_slice())]),
            (
                "file-then-child",
                vec![("a", b"x".as_slice()), ("a/b.txt", b"y".as_slice())],
            ),
        ] {
            let archive = dir.join(format!("{label}.zip"));
            craft_archive(&archive, &entries);
            assert!(
                backup.restore_with(&archive, &options).is_err(),
                "{label} archive must be refused"
            );
            assert!(!target.exists(), "{label} archive wrote to the target");
            assert!(!dir.join("evil.txt").exists(), "{label} escaped");
        }
        // Duplicate names: the zip writer refuses to create them,
        // so patch a second entry's name over the first in the
        // finished archive, the way a hostile archive would carry it.
        let archive = dir.join("duplicate.zip");
        craft_archive(
            &archive,
            &[("a.txt", b"one".as_slice()), ("b.txt", b"two".as_slice())],
        );
        let mut bytes = std::fs::read(&archive).unwrap();
        let mut at = 0;
        while let Some(found) = bytes[at..].windows(5).position(|window| window == b"b.txt") {
            bytes[at + found] = b'a';
            at += found + 5;
        }
        std::fs::write(&archive, &bytes).unwrap();
        // The zip reader collapses duplicate names in the central
        // directory to a single entry, so a duplicate archive can
        // never write the same destination twice; the restore plan
        // refuses duplicates it can see as a second line of defence.
        let dup = backup.restore_with(&archive, &options).unwrap();
        assert_eq!(dup.files, 1);
        assert_eq!(dup.entries.len(), 1);
        std::fs::remove_dir_all(&target).unwrap();
        // A symlink entry is refused even with a harmless name.
        let archive = dir.join("symlink.zip");
        {
            let file = File::create(&archive).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.add_symlink(
                "link.txt",
                "/etc/passwd",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            zip.finish().unwrap();
        }
        assert!(backup.restore_with(&archive, &options).is_err());
        assert!(!target.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_db_and_only_files_select_their_half() {
        let dir = test_dir("rupirate-backup-test-restore-only");
        let db = make_db(&dir);
        let backup = Backup::new(&db_config(&dir, &db));
        let archive = backup.run().unwrap().path;

        let files_target = dir.join("files-only");
        backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(files_target.clone()),
                    only_files: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(files_target.join("a.txt").exists());
        assert!(!files_target.join("database.sqlite").exists());

        let db_target = dir.join("db-only");
        let result = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(db_target.clone()),
                    only_db: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(result.files, 1);
        assert!(db_target.join("database.sqlite").exists());
        assert!(!db_target.join("a.txt").exists());

        assert!(backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    only_db: true,
                    only_files: true,
                    ..Default::default()
                },
            )
            .is_err());

        // Only-db on a files-only archive fails loudly.
        let files_backup = Backup::new(&files_config(&dir));
        let files_archive = files_backup.run().unwrap().path;
        let err = files_backup
            .restore_with(
                &files_archive,
                &RestoreOptions {
                    target: Some(dir.join("none")),
                    only_db: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("no database dump"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn several_sources_require_an_explicit_target() {
        let dir = test_dir("rupirate-backup-test-restore-multi-source");
        std::fs::create_dir_all(dir.join("other")).unwrap();
        std::fs::write(dir.join("other/c.txt"), b"see").unwrap();
        let config = BackupConfig {
            sources: format!(
                "{},{}",
                dir.join("src").display(),
                dir.join("other").display()
            ),
            ..files_config(&dir)
        };
        let backup = Backup::new(&config);
        let archive = backup.run().unwrap().path;
        let err = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    overwrite: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("--target"), "{err}");
        let target = dir.join("restored");
        backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(target.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(std::fs::read(target.join("c.txt")).unwrap(), b"see");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sqlite_in_place_without_a_sqlite_url_is_refused_before_writing() {
        let dir = test_dir("rupirate-backup-test-restore-no-db-url");
        let db = make_db(&dir);
        let archive = Backup::new(&db_config(&dir, &db)).run().unwrap().path;
        std::fs::write(dir.join("src/a.txt"), b"damaged").unwrap();

        // Same sources, no database configured: the files must not
        // be restored either, because the restore as a whole cannot
        // be carried out.
        let backup = Backup::new(&files_config(&dir));
        let err = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    overwrite: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("DATABASE_URL"), "{err}");
        assert_eq!(std::fs::read(dir.join("src/a.txt")).unwrap(), b"damaged");

        // With a target, the database is extracted there instead.
        let target = dir.join("restored");
        backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(target.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(target.join("database.sqlite").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn database_dump_is_extracted_and_reported() {
        let dir = test_dir("rupirate-backup-test-restore-dump");
        let backup = Backup::new(&files_config(&dir));
        let archive = dir.join("shop.zip");
        craft_archive(
            &archive,
            &[
                ("a.txt", b"hello".as_slice()),
                (
                    "db-dumps/mysql-shop.sql",
                    b"CREATE TABLE users ();".as_slice(),
                ),
            ],
        );
        let target = dir.join("restored");
        let result = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(target.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        let dump = target.join("db-dumps/mysql-shop.sql");
        assert_eq!(std::fs::read(&dump).unwrap(), b"CREATE TABLE users ();");
        let entry = result
            .entries
            .iter()
            .find(|entry| entry.is_database)
            .unwrap();
        assert_eq!(entry.destination, dump);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&dump).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "extracted dump must be owner-only");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_refuses_to_overwrite_the_archive_itself() {
        let dir = test_dir("rupirate-backup-test-restore-self");
        let backup = Backup::new(&files_config(&dir));
        let target = dir.join("restored");
        std::fs::create_dir_all(&target).unwrap();
        let archive = target.join("shop.zip");
        craft_archive(&archive, &[("shop.zip", b"impostor".as_slice())]);
        let err = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(target.clone()),
                    overwrite: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("archive itself"), "{err}");
        // The archive is intact and still readable.
        assert!(crate::archive::BackupArchive::open(&archive)
            .entry_names()
            .is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_ancestor_below_the_target_is_refused() {
        let dir = test_dir("rupirate-backup-test-restore-symlink-ancestor");
        let backup = Backup::new(&files_config(&dir));
        let archive = backup.run().unwrap().path;
        let target = dir.join("restored");
        let outside = dir.join("outside");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, target.join("sub")).unwrap();
        let err = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(target.clone()),
                    overwrite: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("symlink"), "{err}");
        assert!(!outside.join("b.txt").exists());
        assert!(!target.join("a.txt").exists(), "nothing may be written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn database_entry_without_a_sqlite_header_is_refused() {
        let dir = test_dir("rupirate-backup-test-restore-bad-db");
        let backup = Backup::new(&files_config(&dir));
        let archive = dir.join("bad.zip");
        craft_archive(
            &archive,
            &[
                ("a.txt", b"hello".as_slice()),
                (
                    "database.sqlite",
                    b"this is not a database at all".as_slice(),
                ),
            ],
        );
        let target = dir.join("restored");
        let err = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(target.clone()),
                    overwrite: true,
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("not a SQLite database"), "{err}");
        assert!(!target.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_and_missing_archives_are_refused() {
        let dir = test_dir("rupirate-backup-test-restore-empty");
        let backup = Backup::new(&files_config(&dir));
        let empty = dir.join("empty.zip");
        craft_archive(&empty, &[]);
        let err = backup.restore(&empty).unwrap_err();
        assert!(err.to_string().contains("empty"), "{err}");
        assert!(backup.restore(&dir.join("no-such.zip")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn security_case_colliding_and_windows_reserved_entries_are_refused() {
        let dir = test_dir("rupirate-backup-test-restore-case-collision");
        let backup = Backup::new(&files_config(&dir));
        let target = dir.join("restored");
        let options = RestoreOptions {
            target: Some(target.clone()),
            overwrite: true,
            ..Default::default()
        };
        for (label, entries) in [
            (
                "case",
                vec![("A.txt", b"one".as_slice()), ("a.txt", b"two".as_slice())],
            ),
            ("ads", vec![("a.txt:hidden", b"x".as_slice())]),
            ("reserved", vec![("CON.txt", b"x".as_slice())]),
            ("trailing-dot", vec![("a.txt.", b"x".as_slice())]),
            ("trailing-space", vec![("a.txt ", b"x".as_slice())]),
        ] {
            let archive = dir.join(format!("{label}.zip"));
            craft_archive(&archive, &entries);
            assert!(
                backup.restore_with(&archive, &options).is_err(),
                "{label} must be refused"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn security_legacy_zipcrypto_archive_is_refused() {
        // Fixture: `zip -P secret123 legacy.zip a.txt` (traditional
        // ZipCrypto, no authentication). Restore must not accept the
        // encryption downgrade even with the right password.
        let dir = test_dir("rupirate-backup-test-restore-zipcrypto");
        let backup = Backup::new(&files_config(&dir));
        let archive = dir.join("legacy.zip");
        let hex = "504b03040a0009000000e49d965dc150d773190000000d00000005001c00612e7478745554090003bbd32a6bbbd32a6b75780b0001040000000004000000000289b7f88f16c2f792b64275daf5ccbec94adbcf5c1cf83f33504b0708c150d773190000000d000000504b01021e030a0009000000e49d965dc150d773190000000d000000050018000000000001000000b08100000000612e7478745554050003bbd32a6b75780b000104000000000400000000504b050600000000010001004b000000680000000000";
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        std::fs::write(&archive, bytes).unwrap();
        let err = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(dir.join("restored")),
                    overwrite: true,
                    password: Some("secret123".to_string()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(!dir.join("restored/a.txt").exists(), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn security_max_total_bytes_cap_is_enforced_before_writing() {
        let dir = test_dir("rupirate-backup-test-restore-total-cap");
        let backup = Backup::new(&files_config(&dir));
        let archive = dir.join("bomb.zip");
        craft_archive(&archive, &[("big.bin", vec![0u8; 100_000].as_slice())]);
        let target = dir.join("restored");
        let err = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(target.clone()),
                    overwrite: true,
                    max_total_bytes: Some(1_000),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("limit"), "{err}");
        assert!(!target.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn security_plaintext_entry_with_password_is_refused() {
        let dir = test_dir("rupirate-backup-test-restore-mixed-plaintext");
        let backup = Backup::new(&files_config(&dir));
        let archive = dir.join("plain.zip");
        craft_archive(&archive, &[("a.txt", b"hello".as_slice())]);
        let err = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(dir.join("restored")),
                    overwrite: true,
                    password: Some("secret123".to_string()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("plaintext"), "{err}");
        assert!(!dir.join("restored").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn security_zipcrypto_with_forged_aes_extra_is_refused() {
        // Same ZipCrypto fixture as the legacy test, with a forged
        // AES extra field (0x9901, AE-2, vendor AE, strength 3)
        // appended to the central directory. The zip crate keys
        // AES decryption off this extra field, so the forged
        // entry must fail AES authentication rather than being
        // legacy-decrypted with the password.
        let dir = test_dir("rupirate-backup-test-restore-fake-aes");
        let backup = Backup::new(&files_config(&dir));
        let archive = dir.join("fake-aes.zip");
        let hex = "504b03040a0009000000e49d965dc150d773190000000d00000005001c00612e7478745554090003bbd32a6bbbd32a6b75780b0001040000000004000000000289b7f88f16c2f792b64275daf5ccbec94adbcf5c1cf83f33504b0708c150d773190000000d000000504b01021e030a0009000000e49d965dc150d773190000000d000000050018000000000001000000b08100000000612e7478745554050003bbd32a6b75780b000104000000000400000000504b050600000000010001004b000000680000000000";
        let mut bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        let eocd = bytes.windows(4).position(|w| w == b"PK\x05\x06").unwrap();
        let extra: [u8; 11] = [
            0x01, 0x99, 0x07, 0x00, 0x02, 0x00, b'A', b'E', 0x03, 0x00, 0x00,
        ];
        // Central extra-length field (+30) and EOCD central size (+12).
        let old_extra = u16::from_le_bytes([bytes[central + 30], bytes[central + 31]]);
        bytes[central + 30..central + 32]
            .copy_from_slice(&(old_extra + extra.len() as u16).to_le_bytes());
        let old_size = u32::from_le_bytes([
            bytes[eocd + 12],
            bytes[eocd + 13],
            bytes[eocd + 14],
            bytes[eocd + 15],
        ]);
        bytes[eocd + 12..eocd + 16].copy_from_slice(&(old_size + extra.len() as u32).to_le_bytes());
        bytes.splice(eocd..eocd, extra);
        std::fs::write(&archive, bytes).unwrap();
        let err = backup
            .restore_with(
                &archive,
                &RestoreOptions {
                    target: Some(dir.join("restored")),
                    overwrite: true,
                    password: Some("secret123".to_string()),
                    ..Default::default()
                },
            )
            .unwrap_err();
        assert!(!dir.join("restored/a.txt").exists(), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
