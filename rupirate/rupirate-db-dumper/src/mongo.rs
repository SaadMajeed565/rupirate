use crate::runner::{run_capture, Pass};
use crate::validate::{check_no_nul, check_no_nul_many, validate_name};
use crate::{DbDumperError, Dumper};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

// ---------------------------------------------------------------------------
// MongoDB
// ---------------------------------------------------------------------------

/// Replace the password in a `mongodb://user:password@host` URI
/// with `[redacted]`, for `Debug` and `command_line()` output. A
/// URI without userinfo is returned unchanged.
fn redact_uri(uri: &str) -> String {
    let Some((scheme, rest)) = uri.split_once("://") else {
        return uri.to_string();
    };
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);
    let Some(at) = authority.rfind('@') else {
        return uri.to_string();
    };
    let (userinfo, host) = authority.split_at(at);
    match userinfo.split_once(':') {
        Some((user, _password)) => format!("{scheme}://{user}:[redacted]{host}{tail}"),
        None => uri.to_string(),
    }
}

/// Dumps a MongoDB database with `mongodump`.
///
/// `Debug` is implemented by hand so the password is never printed:
/// a derived `Debug` would show the cleartext password.
///
/// `mongodump` offers no environment variable for the password, so the
/// password is passed as a `--password=` argument. It is redacted from
/// `command_line()` and `Debug` output, but it is visible to anyone who
/// can read the process list while the dump runs. Prefer a connection
/// URI with credentials only on a machine you trust, or a user whose
/// password is only used for backups.
#[derive(Clone)]
pub struct MongoDumper {
    binary: String,
    host: Option<String>,
    port: Option<u16>,
    username: Option<String>,
    password: Option<String>,
    database: String,
    collection: Option<String>,
    authentication_database: Option<String>,
    uri: Option<String>,
    gzip: bool,
    extra_args: Vec<String>,
    timeout: Option<std::time::Duration>,
}

impl fmt::Debug for MongoDumper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MongoDumper")
            .field("binary", &self.binary)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[redacted]"))
            .field("database", &self.database)
            .field("collection", &self.collection)
            .field("authentication_database", &self.authentication_database)
            .field("uri", &self.uri.as_deref().map(redact_uri))
            .field("gzip", &self.gzip)
            .field("extra_args", &self.extra_args)
            .finish()
    }
}

impl MongoDumper {
    /// Create a dumper for `database`.
    pub fn new(database: impl Into<String>) -> Self {
        Self {
            binary: "mongodump".to_string(),
            host: None,
            port: None,
            username: None,
            password: None,
            database: database.into(),
            collection: None,
            authentication_database: None,
            uri: None,
            gzip: false,
            extra_args: Vec::new(),
            timeout: None,
        }
    }

    /// Create a dumper with no database set yet. Call `set_db_name` before
    /// dumping; dumping without a database name is an error, unless a
    /// connection URI is set.
    pub fn create() -> Self {
        Self::new(String::new())
    }

    /// The database name currently set (empty when a URI is used).
    pub fn database(&self) -> &str {
        &self.database
    }

    /// Set the database name, for use after `create()`.
    pub fn set_db_name(mut self, database: impl Into<String>) -> Self {
        self.database = database.into();
        self
    }

    /// Override the `mongodump` binary path.
    pub fn binary(mut self, binary: impl Into<String>) -> Self {
        self.binary = binary.into();
        self
    }

    /// Use the `mongodump` binary from the directory `dir`, for a binary
    /// installed in a non-default location.
    pub fn set_dump_binary_path(mut self, dir: impl AsRef<Path>) -> Self {
        self.binary = dir.as_ref().join("mongodump").display().to_string();
        self
    }

    /// Database host.
    pub fn host(mut self, host: impl Into<String>) -> Self {
        self.host = Some(host.into());
        self
    }

    /// Database port.
    pub fn port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    /// Username to connect as.
    pub fn username(mut self, username: impl Into<String>) -> Self {
        self.username = Some(username.into());
        self
    }

    /// Password to connect with. Passed as `--password=` because
    /// `mongodump` offers no environment variable for it; see the struct
    /// documentation for the process-list warning.
    pub fn password(mut self, password: impl Into<String>) -> Self {
        self.password = Some(password.into());
        self
    }

    /// Dump only this collection.
    pub fn collection(mut self, collection: impl Into<String>) -> Self {
        self.collection = Some(collection.into());
        self
    }

    /// Database to authenticate against, with
    /// `--authenticationDatabase=`.
    pub fn authentication_database(mut self, database: impl Into<String>) -> Self {
        self.authentication_database = Some(database.into());
        self
    }

    /// Connect with a full `mongodb://` or `mongodb+srv://` URI instead
    /// of the separate host, port, username, password and database
    /// settings. When a URI is set, those settings must not be set too:
    /// `mongodump` rejects the combination, and so does this crate.
    pub fn uri(mut self, uri: impl Into<String>) -> Self {
        self.uri = Some(uri.into());
        self
    }

    /// Take the connection URI from a `mongodb://` or `mongodb+srv://`
    /// URL. Same as `uri()`, but it validates the scheme.
    pub fn set_database_url(mut self, url: &str) -> Result<Self, DbDumperError> {
        if !(url.starts_with("mongodb://") || url.starts_with("mongodb+srv://")) {
            return Err(DbDumperError::InvalidArgument(
                "unsupported database URL scheme; expected mongodb:// or mongodb+srv://"
                    .to_string(),
            ));
        }
        self.uri = Some(url.to_string());
        Ok(self)
    }

    /// Kill the dump tool if a single pass runs longer than
    /// `timeout`. Without this, a hung tool hangs the dump
    /// forever. The error is [`DbDumperError::Timeout`].
    pub fn timeout(mut self, timeout: std::time::Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Compress the archive with `--gzip`.
    pub fn gzip(mut self) -> Self {
        self.gzip = true;
        self
    }

    /// Extra raw argument for `mongodump`. Arguments are passed as
    /// literal argv items, never through a shell, but they are passed
    /// through untouched, so only pass options you trust.
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.extra_args.push(arg.into());
        self
    }

    fn validate(&self) -> Result<(), DbDumperError> {
        crate::validate::validate_binary(&self.binary)?;
        crate::validate::validate_port(self.port)?;
        check_no_nul_many([
            (self.binary.as_str(), "binary path"),
            (self.host.as_deref().unwrap_or(""), "host"),
            (self.username.as_deref().unwrap_or(""), "username"),
            (self.password.as_deref().unwrap_or(""), "password"),
            (self.collection.as_deref().unwrap_or(""), "collection"),
            (
                self.authentication_database.as_deref().unwrap_or(""),
                "authentication database",
            ),
            (self.uri.as_deref().unwrap_or(""), "URI"),
        ])?;
        for arg in &self.extra_args {
            check_no_nul(arg, "extra argument")?;
        }
        if let Some(_uri) = &self.uri {
            if self.host.is_some()
                || self.port.is_some()
                || self.username.is_some()
                || self.password.is_some()
                || !self.database.is_empty()
            {
                return Err(DbDumperError::InvalidArgument(
                    "a connection URI cannot be combined with host, port, username, password or database settings"
                        .to_string(),
                ));
            }
            Ok(())
        } else {
            validate_name(&self.database, "database name")
        }
    }

    /// The `mongodump` arguments. `archive` is `Some(path)` for a file
    /// dump (`--archive=<path>`), `None` for a stdout dump (`--archive`
    /// with no value). When `redact` is set the password argument shows
    /// `[redacted]` instead of the real password.
    fn args(&self, archive: Option<&str>, redact: bool) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(uri) = &self.uri {
            if redact {
                args.push(format!("--uri={}", redact_uri(uri)));
            } else {
                args.push(format!("--uri={uri}"));
            }
        } else {
            if let Some(host) = &self.host {
                args.push(format!("--host={host}"));
            }
            if let Some(port) = self.port {
                args.push(format!("--port={port}"));
            }
            if let Some(user) = &self.username {
                args.push(format!("--username={user}"));
            }
            if let Some(password) = &self.password {
                if redact {
                    args.push("--password=[redacted]".to_string());
                } else {
                    args.push(format!("--password={password}"));
                }
            }
            args.push(format!("--db={}", self.database));
        }
        if let Some(collection) = &self.collection {
            args.push(format!("--collection={collection}"));
        }
        if let Some(auth_db) = &self.authentication_database {
            args.push(format!("--authenticationDatabase={auth_db}"));
        }
        if self.gzip {
            args.push("--gzip".to_string());
        }
        args.extend(self.extra_args.iter().cloned());
        match archive {
            Some(path) => args.push(format!("--archive={path}")),
            None => args.push("--archive".to_string()),
        }
        args
    }

    fn pass(&self, archive: Option<&str>) -> Pass {
        Pass {
            binary: self.binary.clone(),
            args: self.args(archive, false),
            envs: Vec::new(),
            timeout: self.timeout,
        }
    }

    /// Validate the settings and build the dump command without running
    /// it, for inspection or for running it yourself. The password is
    /// shown as `[redacted]`; the returned command holds the real one.
    pub fn dump_command(&self) -> Result<Command, DbDumperError> {
        self.validate()?;
        let pass = self.pass(None);
        let mut cmd = Command::new(&pass.binary);
        cmd.args(&pass.args);
        Ok(cmd)
    }

    /// Run the dump and write the BSON archive to a directory in
    /// `mongodump`'s native `--out` layout (one `.bson` file per
    /// collection), instead of a single archive file. Returns the
    /// directory path. The directory is created by `mongodump` itself.
    pub fn dump_to_directory(&self, path: impl AsRef<Path>) -> Result<PathBuf, DbDumperError> {
        self.validate()?;
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let mut args = self.args(None, false);
        args.pop();
        args.push("--out".to_string());
        args.push(path.display().to_string());
        let pass = Pass {
            binary: self.binary.clone(),
            args,
            envs: Vec::new(),
            timeout: self.timeout,
        };
        run_capture(&pass)?;
        Ok(path.to_path_buf())
    }
}

impl Dumper for MongoDumper {
    fn command_line(&self) -> Vec<String> {
        let mut cmd = vec![self.binary.clone()];
        cmd.extend(self.args(None, true));
        cmd
    }

    fn dump_to_string(&self) -> Result<String, DbDumperError> {
        self.validate()?;
        let bytes = run_capture(&self.pass(None))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn dump_to_file(&self, path: impl AsRef<Path>) -> Result<PathBuf, DbDumperError> {
        self.validate()?;
        let path = path.as_ref();
        crate::runner::create_parent_dirs(path)?;
        // mongodump writes the archive itself, so give it a unique
        // temporary path and rename on success: a failed dump must
        // not destroy a pre-existing file at `path`, and a planted
        // symlink at `path` must not redirect the archive.
        // The archive lives inside a fresh private directory: a
        // deleted placeholder file would leave a predictable name
        // an attacker could replant as a symlink before mongodump
        // creates it.
        let tmp_dir = crate::runner::create_temp_dir_sibling(path)?;
        let tmp = tmp_dir.join("archive");
        let tmp_string = tmp.display().to_string();
        let result = run_capture(&self.pass(Some(&tmp_string)));
        match result {
            Ok(_) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
                }
                let renamed = std::fs::rename(&tmp, path);
                let _ = std::fs::remove_dir_all(&tmp_dir);
                renamed?;
                Ok(path.to_path_buf())
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                Err(e)
            }
        }
    }

    fn dump_to_bytes(&self) -> Result<Vec<u8>, DbDumperError> {
        self.validate()?;
        run_capture(&self.pass(None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mongo_command_line_redacts_password() {
        let cmd = MongoDumper::new("shop")
            .host("db.example.com")
            .port(27017)
            .username("backup")
            .password("hunter2")
            .collection("users")
            .authentication_database("admin")
            .gzip()
            .command_line();
        assert_eq!(cmd[0], "mongodump");
        assert!(cmd.contains(&"--host=db.example.com".to_string()));
        assert!(cmd.contains(&"--port=27017".to_string()));
        assert!(cmd.contains(&"--db=shop".to_string()));
        assert!(cmd.contains(&"--collection=users".to_string()));
        assert!(cmd.contains(&"--authenticationDatabase=admin".to_string()));
        assert!(cmd.contains(&"--gzip".to_string()));
        assert!(cmd.contains(&"--password=[redacted]".to_string()));
        assert!(!cmd.iter().any(|a| a.contains("hunter2")));
    }

    #[test]
    fn mongo_uri_conflicts_with_connection_settings() {
        let err = MongoDumper::new("shop")
            .uri("mongodb://backup:hunter2@db.example.com:27017/shop")
            .dump_to_string()
            .unwrap_err();
        assert!(matches!(err, DbDumperError::InvalidArgument(_)));
        let ok = MongoDumper::create()
            .uri("mongodb://backup:hunter2@db.example.com:27017/shop")
            .dump_command();
        assert!(ok.is_ok());
        assert!(MongoDumper::new("x")
            .set_database_url("mysql://u:p@h/db")
            .is_err());
    }
}
