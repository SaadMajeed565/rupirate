//! The MaxMind database updater: download a fresh `.mmdb`, verify
//! it, and replace the old file atomically.
//!
//! The download endpoint is a fixed MaxMind URL; the edition is
//! allow-listed and the license key is redacted everywhere. The
//! archive is treated as hostile even though it comes from MaxMind:
//! size caps on the download and the extracted file, exactly one
//! `.mmdb` entry, no path traversal, and the extracted bytes must
//! open as a database of the expected type before anything on disk
//! changes. A failed update leaves the old database serving.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::drivers::DatabaseInfo;
use crate::error::GeoIpError;
use crate::secret::ApiKey;
use crate::transport::{FrameworkTransport, GeoIpTransport, ProviderCall};

/// The largest archive this updater downloads. GeoLite2-City is
/// tens of megabytes compressed.
pub const MAX_ARCHIVE_BYTES: usize = 256 * 1024 * 1024;
/// The largest extracted database this updater accepts.
pub const MAX_DATABASE_BYTES: u64 = 512 * 1024 * 1024;

/// Editions this updater will fetch. An allow-list, so a config
/// value can never turn the download into a different product or a
/// path trick.
pub const EDITIONS: [&str; 4] = [
    "GeoLite2-City",
    "GeoLite2-Country",
    "GeoIP2-City",
    "GeoIP2-Country",
];

/// Downloads and installs MaxMind database updates.
pub struct MaxMindUpdater {
    license_key: ApiKey,
    edition: String,
    transport: Arc<dyn GeoIpTransport>,
    timeout: Duration,
}

impl MaxMindUpdater {
    /// # Errors
    ///
    /// Returns [`GeoIpError::InvalidConfiguration`] for an edition
    /// outside the allow-list.
    pub fn new(license_key: ApiKey, edition: &str) -> Result<Self, GeoIpError> {
        if !EDITIONS.contains(&edition) {
            return Err(GeoIpError::InvalidConfiguration(format!(
                "GEOIP_MAXMIND_EDITION must be one of {}",
                EDITIONS.join(", ")
            )));
        }
        Ok(Self {
            license_key,
            edition: edition.to_owned(),
            transport: Arc::new(FrameworkTransport::new()),
            timeout: Duration::from_secs(120),
        })
    }

    /// Use a transport of your own, such as [`GeoIpFake`](crate::GeoIpFake) in tests.
    #[must_use]
    pub fn with_transport(mut self, transport: Arc<dyn GeoIpTransport>) -> Self {
        self.transport = transport;
        self
    }

    /// Download the current database and install it at `path`,
    /// replacing any existing file atomically. Returns the new
    /// database's metadata.
    ///
    /// # Errors
    ///
    /// [`GeoIpError::InvalidApiKey`] for a rejected license key,
    /// [`GeoIpError::Unavailable`] for network or server failures,
    /// [`GeoIpError::Database`] for a malformed archive or a file
    /// that cannot be installed. On every error the existing file
    /// at `path` is untouched.
    pub async fn update(&self, path: &Path) -> Result<DatabaseInfo, GeoIpError> {
        let url = format!(
            "https://download.maxmind.com/app/geoip_download?edition_id={}&license_key={}&suffix=tar.gz",
            self.edition,
            self.license_key.expose()
        );
        let answer = self
            .transport
            .send(ProviderCall {
                url,
                headers: Vec::new(),
                timeout: self.timeout,
                max_response_bytes: MAX_ARCHIVE_BYTES,
            })
            .await?;
        match answer.status {
            200..=299 => {}
            401 | 403 => return Err(GeoIpError::InvalidApiKey),
            429 => {
                return Err(GeoIpError::RateLimited {
                    retry_after_seconds: answer.retry_after_seconds,
                });
            }
            _ => return Err(GeoIpError::Unavailable),
        }
        if answer.body.len() > MAX_ARCHIVE_BYTES {
            return Err(GeoIpError::Database(
                "downloaded archive is implausibly large".to_owned(),
            ));
        }
        let database = extract_database(&answer.body)?;
        // Verify before touching disk: the bytes must open as a
        // database whose type matches the edition family.
        let info = verify_database(&database, &self.edition)?;
        install_atomically(path, &database)?;
        Ok(info)
    }
}

/// Extract the single `.mmdb` entry from a `.tar.gz` archive.
pub(crate) fn extract_database(archive: &[u8]) -> Result<Vec<u8>, GeoIpError> {
    let decoder = flate2::read::GzDecoder::new(archive);
    let mut tar = tar::Archive::new(decoder);
    let entries = tar.entries().map_err(|_| {
        GeoIpError::Database("download is not a readable tar.gz archive".to_owned())
    })?;
    let mut found: Option<Vec<u8>> = None;
    for entry in entries {
        let mut entry = entry
            .map_err(|_| GeoIpError::Database("archive entry could not be read".to_owned()))?;
        let entry_path: PathBuf = entry
            .path()
            .map_err(|_| GeoIpError::Database("archive entry has a bad path".to_owned()))?
            .into_owned();
        let is_database = entry_path
            .extension()
            .is_some_and(|extension| extension == "mmdb");
        if !is_database {
            continue;
        }
        // The entry name is never used as a filesystem path; it is
        // checked anyway so a traversal name marks the archive bad.
        if entry_path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err(GeoIpError::Database(
                "archive entry path escapes its directory".to_owned(),
            ));
        }
        if found.is_some() {
            return Err(GeoIpError::Database(
                "archive contains more than one database".to_owned(),
            ));
        }
        if entry.size() > MAX_DATABASE_BYTES {
            return Err(GeoIpError::Database(
                "extracted database is implausibly large".to_owned(),
            ));
        }
        let mut bytes = Vec::new();
        entry
            .by_ref()
            .take(MAX_DATABASE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| GeoIpError::Database("database entry could not be read".to_owned()))?;
        if bytes.len() as u64 > MAX_DATABASE_BYTES {
            return Err(GeoIpError::Database(
                "extracted database is implausibly large".to_owned(),
            ));
        }
        found = Some(bytes);
    }
    found.ok_or_else(|| GeoIpError::Database("archive contains no .mmdb database".to_owned()))
}

fn verify_database(bytes: &[u8], edition: &str) -> Result<DatabaseInfo, GeoIpError> {
    let reader = maxminddb::Reader::from_source(bytes.to_vec()).map_err(|_| {
        GeoIpError::Database("downloaded file is not a MaxMind database".to_owned())
    })?;
    let metadata = reader.metadata();
    // GeoLite2-City downloads carry database_type GeoLite2-City;
    // accept the family match so a renamed edition still verifies,
    // but refuse a country database where a city one was asked for.
    let wants_city = edition.ends_with("City");
    let is_city = metadata.database_type.ends_with("City");
    if wants_city != is_city {
        return Err(GeoIpError::Database(format!(
            "downloaded database type {} does not match edition {edition}",
            metadata.database_type
        )));
    }
    Ok(DatabaseInfo {
        database_type: metadata.database_type.clone(),
        build_epoch: metadata.build_epoch,
        ip_version: metadata.ip_version,
        node_count: metadata.node_count,
    })
}

/// Write beside the target, then rename over it, so a crash or a
/// concurrent reader never sees a half-written database.
fn install_atomically(path: &Path, bytes: &[u8]) -> Result<(), GeoIpError> {
    let directory = path.parent().filter(|dir| !dir.as_os_str().is_empty());
    let directory = directory.unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(directory).map_err(|_| {
        GeoIpError::Database(format!(
            "cannot create database directory {}",
            directory.display()
        ))
    })?;
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "geoip.mmdb".to_owned());
    let temporary = directory.join(format!(".{file_name}.tmp-{}", std::process::id()));
    let write = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(bytes)?;
        // Flush before the rename so the new file is durable.
        file.sync_all()
    })();
    if let Err(error) = write {
        let _ = std::fs::remove_file(&temporary);
        return Err(GeoIpError::Database(format!(
            "cannot write database file {}: {error}",
            path.display()
        )));
    }
    std::fs::rename(&temporary, path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        GeoIpError::Database(format!(
            "cannot install database file {}: {error}",
            path.display()
        ))
    })
}
