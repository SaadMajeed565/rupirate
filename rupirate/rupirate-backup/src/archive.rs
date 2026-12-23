//! Reading a finished backup archive.
//!
//! [`BackupArchive`] is the concept class for one archive on disk:
//! list its entries and read one back, with or without the archive
//! password. Entry names stay readable on an AES-encrypted archive;
//! only the contents are encrypted.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Largest entry [`BackupArchive::read`] will load into memory. A
/// backup entry bigger than this is read by extracting the archive
/// with a zip tool instead, so a hostile or corrupt archive (a zip
/// bomb) cannot exhaust memory through this API.
pub const MAX_ENTRY_BYTES: u64 = 512 * 1024 * 1024;

/// Most entries a listing will materialize. A hostile central
/// directory must not force an unbounded allocation before any
/// entry is examined; matches the restore entry cap.
pub const MAX_ARCHIVE_ENTRIES: usize = 1_000_000;

fn check_entry_count(archive: &zip::ZipArchive<File>) -> laravel::Result<()> {
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(laravel::Error::msg(format!(
            "backup archive holds {} entries, over the {MAX_ARCHIVE_ENTRIES} entry limit",
            archive.len()
        )));
    }
    Ok(())
}

/// WinZip AES as the zip crate (9.x) models it: the AES extra
/// field is present (its parsed form is validated for
/// version/vendor/strength before being yielded) and
/// `compression()` reports the *underlying* method, not 99.
/// The crate decides AES-vs-ZipCrypto from this same extra
/// field, so a ZipCrypto entry with a forged AES extra is
/// AES-decrypted (and fails authentication), never legacy
/// decrypted; entries with no AES extra are the legacy ones
/// refused below.
pub(crate) fn is_genuine_aes<R: Read>(entry: &zip::read::ZipFile<'_, R>) -> bool {
    entry
        .extra_data_fields()
        .any(|f| matches!(f, zip::ExtraField::AeXEncryption(_)))
}

fn refuse_legacy_encryption<R: Read>(entry: &zip::read::ZipFile<'_, R>) -> laravel::Result<()> {
    if entry.encrypted() && !is_genuine_aes(entry) {
        return Err(laravel::Error::msg(
            "backup entry uses legacy ZipCrypto encryption, which is not accepted; re-create the archive with AES encryption",
        ));
    }
    Ok(())
}

/// One entry inside a backup archive: its name, its uncompressed
/// size, and whether it is a directory. This is the listing
/// `backup:restore --list` prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
    /// Entry name inside the archive, e.g. `sub/b.txt`. Directory
    /// names end in `/`.
    pub name: String,
    /// Uncompressed size in bytes. Zero for directories.
    pub size_bytes: u64,
    /// Whether the entry is a directory.
    pub is_dir: bool,
}

/// One backup archive on disk.
#[derive(Debug, Clone)]
pub struct BackupArchive {
    path: PathBuf,
}

impl BackupArchive {
    /// Open the archive at `path` for reading. The file is checked
    /// when an entry is read, not here.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Path of the archive file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Entry names inside the archive, from the central directory, so
    /// they stay readable on an AES-encrypted archive.
    pub fn entry_names(&self) -> laravel::Result<Vec<String>> {
        let file = File::open(&self.path)?;
        let archive = zip::ZipArchive::new(file)?;
        check_entry_count(&archive)?;
        let mut names = Vec::with_capacity(archive.len());
        for i in 0..archive.len() {
            let name = archive
                .name_for_index(i)
                .ok_or_else(|| laravel::Error::msg("zip entry index out of range"))??;
            names.push(name.into_owned());
        }
        Ok(names)
    }

    /// Every entry in the archive, with sizes, in archive order.
    /// Entry names alone stay readable on an AES-encrypted archive
    /// ([`BackupArchive::entry_names`]); listing sizes needs the
    /// password, through [`BackupArchive::entries_decrypt`].
    pub fn entries(&self) -> laravel::Result<Vec<ArchiveEntry>> {
        self.entries_with(None)
    }

    /// Every entry in an AES-encrypted archive, with sizes. Fails
    /// without the right password.
    pub fn entries_decrypt(&self, password: &[u8]) -> laravel::Result<Vec<ArchiveEntry>> {
        self.entries_with(Some(password))
    }

    fn entries_with(&self, password: Option<&[u8]>) -> laravel::Result<Vec<ArchiveEntry>> {
        let file = File::open(&self.path)?;
        let mut archive = zip::ZipArchive::new(file)?;
        check_entry_count(&archive)?;
        let mut entries = Vec::with_capacity(archive.len());
        for i in 0..archive.len() {
            let entry = match password {
                Some(password) => archive.by_index_decrypt(i, password)?,
                None => archive.by_index(i)?,
            };
            refuse_legacy_encryption(&entry)?;
            if password.is_some() && !entry.is_dir() && !entry.encrypted() {
                return Err(laravel::Error::msg(
                    "plaintext entry in an encrypted backup archive; refusing to list it as encrypted",
                ));
            }
            entries.push(ArchiveEntry {
                name: entry.name()?.into_owned(),
                size_bytes: entry.size(),
                is_dir: entry.is_dir(),
            });
        }
        Ok(entries)
    }

    /// Read one entry's bytes. Entries larger than
    /// [`MAX_ENTRY_BYTES`] are refused instead of being loaded.
    pub fn read(&self, name: &str) -> laravel::Result<Vec<u8>> {
        let file = File::open(&self.path)?;
        let mut archive = zip::ZipArchive::new(file)?;
        let entry = archive.by_name(name)?;
        read_entry(name, entry, false)
    }

    /// Read one entry's bytes from an AES-encrypted archive. Fails
    /// without the right password.
    pub fn read_decrypt(&self, name: &str, password: &[u8]) -> laravel::Result<Vec<u8>> {
        let file = File::open(&self.path)?;
        let mut archive = zip::ZipArchive::new(file)?;
        let entry = archive.by_name_decrypt(name, password)?;
        read_entry(name, entry, true)
    }
}

fn read_entry<R: Read>(
    name: &str,
    mut entry: zip::read::ZipFile<'_, R>,
    expect_encrypted: bool,
) -> laravel::Result<Vec<u8>> {
    refuse_legacy_encryption(&entry)?;
    if expect_encrypted && !entry.is_dir() && !entry.encrypted() {
        return Err(laravel::Error::msg(
            "plaintext entry in an encrypted backup archive; refusing to read it as encrypted",
        ));
    }
    if entry.size() > MAX_ENTRY_BYTES {
        return Err(laravel::Error::msg(format!(
            "backup entry {} is {} bytes, over the {} byte in-memory limit; extract the archive with a zip tool instead",
            name,
            entry.size(),
            MAX_ENTRY_BYTES
        )));
    }
    // The declared size can lie in a hostile archive, so the read
    // itself is capped as well.
    let mut bytes = Vec::new();
    entry
        .by_ref()
        .take(MAX_ENTRY_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != entry.size() {
        return Err(laravel::Error::msg(
            "backup entry size does not match its declared size",
        ));
    }
    if bytes.len() as u64 > MAX_ENTRY_BYTES {
        return Err(laravel::Error::msg(
            "backup entry is larger than the in-memory limit; extract the archive with a zip tool instead",
        ));
    }
    Ok(bytes)
}

/// Read a zip archive's entry names.
#[deprecated(since = "0.2.2", note = "use BackupArchive::open(path).entry_names()")]
pub fn zip_entry_names(path: &Path) -> laravel::Result<Vec<String>> {
    BackupArchive::open(path.to_path_buf()).entry_names()
}

/// Read one entry's bytes from a zip archive.
#[deprecated(since = "0.2.2", note = "use BackupArchive::open(path).read(name)")]
pub fn zip_entry_bytes(path: &Path, name: &str) -> laravel::Result<Vec<u8>> {
    BackupArchive::open(path.to_path_buf()).read(name)
}

/// Read one entry's bytes from an AES-encrypted zip archive.
#[deprecated(
    since = "0.2.2",
    note = "use BackupArchive::open(path).read_decrypt(name, password)"
)]
pub fn zip_entry_bytes_decrypt(
    path: &Path,
    name: &str,
    password: &[u8],
) -> laravel::Result<Vec<u8>> {
    BackupArchive::open(path.to_path_buf()).read_decrypt(name, password)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn archive_reads_names_and_entries() {
        let dir = std::env::temp_dir().join(format!(
            "rupirate-backup-test-archive-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.zip");
        {
            let file = File::create(&path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("hello.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"hello").unwrap();
            zip.finish().unwrap();
        }
        let archive = BackupArchive::open(&path);
        assert_eq!(archive.entry_names().unwrap(), vec!["hello.txt"]);
        assert_eq!(
            archive.entries().unwrap(),
            vec![ArchiveEntry {
                name: "hello.txt".to_string(),
                size_bytes: 5,
                is_dir: false,
            }]
        );
        assert_eq!(archive.read("hello.txt").unwrap(), b"hello");
        assert!(archive.read("missing.txt").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
