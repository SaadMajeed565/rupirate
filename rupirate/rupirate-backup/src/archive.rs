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
        let mut names = Vec::with_capacity(archive.len());
        for i in 0..archive.len() {
            let name = archive
                .name_for_index(i)
                .ok_or_else(|| laravel::Error::msg("zip entry index out of range"))??;
            names.push(name.into_owned());
        }
        Ok(names)
    }

    /// Read one entry's bytes. Entries larger than
    /// [`MAX_ENTRY_BYTES`] are refused instead of being loaded.
    pub fn read(&self, name: &str) -> laravel::Result<Vec<u8>> {
        let file = File::open(&self.path)?;
        let mut archive = zip::ZipArchive::new(file)?;
        let entry = archive.by_name(name)?;
        read_entry(name, entry)
    }

    /// Read one entry's bytes from an AES-encrypted archive. Fails
    /// without the right password.
    pub fn read_decrypt(&self, name: &str, password: &[u8]) -> laravel::Result<Vec<u8>> {
        let file = File::open(&self.path)?;
        let mut archive = zip::ZipArchive::new(file)?;
        let entry = archive.by_name_decrypt(name, password)?;
        read_entry(name, entry)
    }
}

fn read_entry<R: Read>(
    name: &str,
    mut entry: zip::read::ZipFile<'_, R>,
) -> laravel::Result<Vec<u8>> {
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
        assert_eq!(archive.read("hello.txt").unwrap(), b"hello");
        assert!(archive.read("missing.txt").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
