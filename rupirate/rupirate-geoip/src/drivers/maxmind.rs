//! The MaxMind driver: a local `.mmdb` database file, no network,
//! no per-lookup cost, and no address leaving the server.

use std::future::Future;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::RwLock;
use std::time::SystemTime;

use maxminddb::{geoip2, Reader};

use crate::drivers::GeoIpDriver;
use crate::error::GeoIpError;
use crate::location::{Location, LocationSource};

/// What the loaded database says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseInfo {
    /// The database type, such as `GeoLite2-City`.
    pub database_type: String,
    /// When MaxMind built the database, seconds since the epoch.
    pub build_epoch: u64,
    /// IP version the database covers: 4 or 6.
    pub ip_version: u16,
    /// Search-tree node count.
    pub node_count: u32,
}

struct Loaded {
    reader: Reader<Vec<u8>>,
    modified: Option<SystemTime>,
    len: u64,
}

/// MaxMind database lookups from a local file.
///
/// Works with GeoLite2-City, GeoLite2-Country, GeoIP2-City, and
/// GeoIP2-Country databases. A country database simply leaves the
/// city fields empty. The file is read into memory at open; call
/// [`reload_if_changed`](MaxMind::reload_if_changed) after an
/// update, or let the `geoip:update` command replace the file and
/// restart. Lookups never touch the network.
pub struct MaxMind {
    path: PathBuf,
    loaded: RwLock<Loaded>,
}

impl MaxMind {
    /// Open a database file.
    ///
    /// # Errors
    ///
    /// Returns [`GeoIpError::Database`] when the file is missing,
    /// unreadable, or not a MaxMind database. Failing at open,
    /// usually at boot, beats failing on the first lookup.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, GeoIpError> {
        let path = path.as_ref().to_path_buf();
        let loaded = Self::load(&path)?;
        Ok(Self {
            path,
            loaded: RwLock::new(loaded),
        })
    }

    /// Open a database from bytes already in memory, for tests and
    /// embedded databases. Reload is unavailable for these.
    ///
    /// # Errors
    ///
    /// Returns [`GeoIpError::Database`] when the bytes are not a
    /// MaxMind database.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, GeoIpError> {
        let reader = Reader::from_source(bytes)
            .map_err(|_| GeoIpError::Database("bytes are not a MaxMind database".to_owned()))?;
        Ok(Self {
            path: PathBuf::new(),
            loaded: RwLock::new(Loaded {
                reader,
                modified: None,
                len: 0,
            }),
        })
    }

    fn load(path: &Path) -> Result<Loaded, GeoIpError> {
        let metadata = std::fs::metadata(path).map_err(|_| {
            GeoIpError::Database(format!("cannot read database file {}", path.display()))
        })?;
        // A city database is tens of megabytes. Refuse absurd
        // files before reading them into memory.
        if metadata.len() > 512 * 1024 * 1024 {
            return Err(GeoIpError::Database(format!(
                "database file {} is implausibly large",
                path.display()
            )));
        }
        let reader = Reader::open_readfile(path).map_err(|_| {
            GeoIpError::Database(format!(
                "file {} is not a readable MaxMind database",
                path.display()
            ))
        })?;
        Ok(Loaded {
            reader,
            modified: metadata.modified().ok(),
            len: metadata.len(),
        })
    }

    /// The database file path, empty for in-memory databases.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Metadata of the loaded database.
    #[must_use]
    pub fn info(&self) -> DatabaseInfo {
        let loaded = self.loaded.read().unwrap_or_else(|e| e.into_inner());
        let metadata = loaded.reader.metadata();
        DatabaseInfo {
            database_type: metadata.database_type.clone(),
            build_epoch: metadata.build_epoch,
            ip_version: metadata.ip_version,
            node_count: metadata.node_count,
        }
    }

    /// Reload the file when it changed on disk since loading, as
    /// after the updater replaced it. Returns whether a reload
    /// happened. A corrupt replacement is an error and the old
    /// database keeps serving.
    ///
    /// # Errors
    ///
    /// Returns [`GeoIpError::Database`] when the changed file
    /// cannot be loaded.
    pub fn reload_if_changed(&self) -> Result<bool, GeoIpError> {
        if self.path.as_os_str().is_empty() {
            return Ok(false);
        }
        let metadata = std::fs::metadata(&self.path).map_err(|_| {
            GeoIpError::Database(format!("cannot read database file {}", self.path.display()))
        })?;
        {
            let loaded = self.loaded.read().unwrap_or_else(|e| e.into_inner());
            if loaded.modified == metadata.modified().ok() && loaded.len == metadata.len() {
                return Ok(false);
            }
        }
        let fresh = Self::load(&self.path)?;
        let mut loaded = self.loaded.write().unwrap_or_else(|e| e.into_inner());
        *loaded = fresh;
        Ok(true)
    }

    fn lookup_sync(&self, ip: IpAddr) -> Result<Location, GeoIpError> {
        let loaded = self.loaded.read().unwrap_or_else(|e| e.into_inner());
        // A lookup miss decodes as no record; a record can also be
        // present but all-empty. Both mean not found when nothing
        // at all came back. Every other failure (a corrupt
        // database, an IPv6 query against an IPv4-only database,
        // the decoder's resource limits) fails closed as a
        // database error, never as a guessed location.
        let record: geoip2::City<'_> = match loaded
            .reader
            .lookup(ip)
            .and_then(|result| result.decode::<geoip2::City<'_>>())
        {
            Ok(Some(record)) => record,
            Ok(None) => return Err(GeoIpError::NotFound { ip }),
            Err(error) => {
                return Err(GeoIpError::Database(format!(
                    "database lookup failed: {error}"
                )));
            }
        };
        let mut location = Location::empty(ip, self.name(), LocationSource::Driver);
        // Nested record sections are default-empty structs rather
        // than options; the registered country stands in only when
        // the country section carries nothing at all.
        let country = if record.country.is_empty() {
            &record.registered_country
        } else {
            &record.country
        };
        location.country_code = country.iso_code.map(str::to_owned);
        location.country = english_name(&country.names);
        location.is_eu = country.is_in_european_union;
        location.continent_code = record.continent.code.map(str::to_owned);
        location.city = english_name(&record.city.names);
        if let Some(subdivision) = record.subdivisions.first() {
            location.region = english_name(&subdivision.names);
            location.region_code = subdivision.iso_code.map(str::to_owned);
        }
        location.postal_code = record.postal.code.map(str::to_owned);
        location.latitude = record.location.latitude;
        location.longitude = record.location.longitude;
        location.timezone = record.location.time_zone.map(str::to_owned);
        location.accuracy_radius_km = record.location.accuracy_radius.map(u32::from);
        let location = location.sanitized();
        if !location.is_located() && location.latitude.is_none() {
            return Err(GeoIpError::NotFound { ip });
        }
        Ok(location)
    }
}

fn english_name(names: &geoip2::Names<'_>) -> Option<String> {
    // English first; any other language the database carries
    // beats an empty field.
    names
        .english
        .or(names.german)
        .or(names.spanish)
        .or(names.french)
        .or(names.japanese)
        .or(names.brazilian_portuguese)
        .or(names.russian)
        .or(names.simplified_chinese)
        .map(str::to_owned)
}

impl GeoIpDriver for MaxMind {
    fn name(&self) -> &'static str {
        "maxmind"
    }

    fn lookup(
        &self,
        ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = Result<Location, GeoIpError>> + Send + '_>> {
        // The database is in memory; the future is ready at once.
        Box::pin(std::future::ready(self.lookup_sync(ip)))
    }
}
