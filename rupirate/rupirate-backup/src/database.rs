//! Database dumps for backups.
//!
//! SQLite is copied from its file (with the excluded tables emptied
//! from the copy, never from the live database). MySQL, PostgreSQL and
//! MongoDB are dumped with their native CLI tools through the
//! `rupirate-db-dumper` crate, which passes MySQL and PostgreSQL
//! passwords through environment variables so they never appear in a
//! process listing. MongoDB's `mongodump` offers no environment
//! variable, so its password travels as a `--password` argument —
//! that is a documented limitation of the tool, not of this crate.
//!
//! A dump that cannot be produced fails the backup. Nothing is ever
//! silently skipped: a backup that quietly omits the database is worse
//! than a backup that fails loudly.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rupirate_db_dumper::{Dumper, MongoDumper, MysqlDumper, PostgresDumper};

/// A finished database dump, ready to be zipped.
#[derive(Debug)]
pub struct DatabaseDump {
    /// Temporary file holding the dump. The caller deletes it after
    /// zipping when `owned` is true.
    pub path: PathBuf,
    /// Name of the entry inside the zip archive.
    pub entry: String,
    /// Whether `path` is a temporary copy the caller owns (and must
    /// delete) or the live SQLite file (which must be left alone).
    pub owned: bool,
}

/// Dump the database named by `database_url` into a temporary file.
///
/// Returns `Ok(None)` when no database is configured (empty URL).
/// Returns an error for an unsupported scheme, a missing dump binary,
/// or a failed dump — the backup must fail rather than silently skip
/// the database.
pub fn dump_database(
    database_url: &str,
    exclude_tables: &[String],
    temp_dir: &Path,
) -> laravel::Result<Option<DatabaseDump>> {
    if database_url.is_empty() {
        return Ok(None);
    }
    let scheme = database_url
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    // The dumpers echo a malformed URL in one of their errors, and a
    // URL can hold a password. Reject a URL without `://` here, with a
    // message that never repeats the URL. SQLite is exempt: `sqlite:`
    // with a bare path is a valid form.
    if !matches!(scheme.as_str(), "sqlite" | "sqlite3") && !database_url.contains("://") {
        return Err(laravel::Error::msg(
            "DATABASE_URL must look like scheme://host/database (for example mysql://127.0.0.1:3306/shop)",
        ));
    }
    match scheme.as_str() {
        "sqlite" | "sqlite3" => dump_sqlite(database_url, exclude_tables, temp_dir),
        "mysql" | "mariadb" => dump_mysql(database_url, exclude_tables, temp_dir),
        "postgres" | "postgresql" => dump_postgres(database_url, exclude_tables, temp_dir),
        "mongodb" | "mongodb+srv" => dump_mongo(database_url, temp_dir),
        other => Err(laravel::Error::msg(format!(
            "unsupported database URL scheme {other:?} in DATABASE_URL; expected sqlite, mysql, mariadb, postgres, postgresql, mongodb or mongodb+srv"
        ))),
    }
}

/// Database name from a URL's path (`mysql://host/app` -> `app`), for
/// the dump's entry name inside the zip. Returns `database` when the
/// URL carries no usable name.
fn database_name(database_url: &str) -> String {
    let after_scheme = database_url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or("");
    // Strip the query first: without it, `mysql://host?x=1` would name
    // the dump after the query string.
    let without_query = after_scheme.split('?').next().unwrap_or("");
    let name = without_query.split('/').nth(1).unwrap_or("").trim();
    // The name becomes a zip entry label and part of a temp filename,
    // so it is reduced to a safe alphabet: a URL path carrying
    // backslashes, control characters, or `..` must not turn into a
    // traversal entry or a hostile temp path. An odd name must not
    // break the backup either.
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = safe.trim_matches(|c| c == '.' || c == '_');
    if safe.is_empty() {
        "database".to_string()
    } else {
        safe.to_string()
    }
}

/// A unique temporary path inside `temp_dir`.
fn temp_path(temp_dir: &Path, label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = if temp_dir.as_os_str().is_empty() {
        std::env::temp_dir()
    } else {
        temp_dir.to_path_buf()
    };
    dir.join(format!(
        "rupirate-backup-{}-{}-{nanos}",
        std::process::id(),
        label
    ))
}

/// Restrict a temporary dump file to its owner on Unix. A dump holds
/// the whole database, so it must never be world-readable while it
/// waits to be zipped.
#[cfg(unix)]
fn restrict_permissions(path: &Path) -> laravel::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> laravel::Result<()> {
    Ok(())
}

/// Create a fresh temporary file exclusively (retrying with a new
/// name on collision), owner-only on Unix from creation.
fn create_temp_file(temp_dir: &Path, label: &str) -> laravel::Result<(PathBuf, std::fs::File)> {
    for _ in 0..16 {
        let path = temp_path(temp_dir, label);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(laravel::Error::msg(
        "could not create a unique temporary file for the database dump",
    ))
}

fn dump_mysql(
    database_url: &str,
    exclude_tables: &[String],
    temp_dir: &Path,
) -> laravel::Result<Option<DatabaseDump>> {
    let name = database_name(database_url);
    let (path, placeholder) = create_temp_file(temp_dir, &format!("mysql-{name}.sql"))?;
    drop(placeholder);
    let dumper = MysqlDumper::create()
        .set_database_url(database_url)
        .map_err(|e| {
            let _ = std::fs::remove_file(&path);
            laravel::Error::msg(format!("invalid MySQL DATABASE_URL: {e}"))
        })?
        .exclude_tables_data_csv(&exclude_tables.join(","));
    dumper.dump_to_file(&path).map_err(|e| {
        let _ = std::fs::remove_file(&path);
        laravel::Error::msg(format!("MySQL dump failed: {e}"))
    })?;
    restrict_permissions(&path).inspect_err(|_| {
        let _ = std::fs::remove_file(&path);
    })?;
    Ok(Some(DatabaseDump {
        path,
        entry: format!("db-dumps/mysql-{name}.sql"),
        owned: true,
    }))
}

fn dump_postgres(
    database_url: &str,
    exclude_tables: &[String],
    temp_dir: &Path,
) -> laravel::Result<Option<DatabaseDump>> {
    let name = database_name(database_url);
    let (path, placeholder) = create_temp_file(temp_dir, &format!("postgres-{name}.sql"))?;
    drop(placeholder);
    // PostgreSQL's dumper has no data-only exclusion (no
    // `--exclude-table-data` option), so excluded tables are omitted
    // from the dump entirely. Live sessions still stay out of the
    // archive, which is the point; the table itself is recreated empty
    // by migrations on restore.
    let dumper = PostgresDumper::create()
        .set_database_url(database_url)
        .map_err(|e| {
            let _ = std::fs::remove_file(&path);
            laravel::Error::msg(format!("invalid PostgreSQL DATABASE_URL: {e}"))
        })?
        .exclude_tables_csv(&exclude_tables.join(","));
    dumper.dump_to_file(&path).map_err(|e| {
        let _ = std::fs::remove_file(&path);
        laravel::Error::msg(format!("PostgreSQL dump failed: {e}"))
    })?;
    restrict_permissions(&path).inspect_err(|_| {
        let _ = std::fs::remove_file(&path);
    })?;
    Ok(Some(DatabaseDump {
        path,
        entry: format!("db-dumps/postgres-{name}.sql"),
        owned: true,
    }))
}

fn dump_mongo(database_url: &str, temp_dir: &Path) -> laravel::Result<Option<DatabaseDump>> {
    let name = database_name(database_url);
    let (path, placeholder) = create_temp_file(temp_dir, &format!("mongo-{name}.archive"))?;
    drop(placeholder);
    let dumper = MongoDumper::create()
        .set_database_url(database_url)
        .map_err(|e| {
            let _ = std::fs::remove_file(&path);
            laravel::Error::msg(format!("invalid MongoDB DATABASE_URL: {e}"))
        })?;
    dumper.dump_to_file(&path).map_err(|e| {
        let _ = std::fs::remove_file(&path);
        laravel::Error::msg(format!("MongoDB dump failed: {e}"))
    })?;
    restrict_permissions(&path).inspect_err(|_| {
        let _ = std::fs::remove_file(&path);
    })?;
    Ok(Some(DatabaseDump {
        path,
        entry: format!("db-dumps/mongo-{name}.archive"),
        owned: true,
    }))
}

/// Path of the SQLite database file for a `sqlite:` URL, if any.
pub fn sqlite_path(database_url: &str) -> Option<PathBuf> {
    let lower = database_url.to_ascii_lowercase();
    let rest = ["sqlite://", "sqlite3://", "sqlite:", "sqlite3:"]
        .iter()
        .find_map(|prefix| {
            lower
                .strip_prefix(prefix)
                .map(|_| &database_url[prefix.len()..])
        })?;
    let path = rest.split('?').next()?;
    if path.is_empty() || path == ":memory:" {
        return None;
    }
    Some(PathBuf::from(path))
}

fn dump_sqlite(
    database_url: &str,
    exclude_tables: &[String],
    temp_dir: &Path,
) -> laravel::Result<Option<DatabaseDump>> {
    let Some(db_path) = sqlite_path(database_url) else {
        return Ok(None);
    };
    if !db_path.is_file() {
        // A configured database that is not there is a mistake, not an
        // empty database: fail loudly instead of archiving a backup
        // with no database in it.
        return Err(laravel::Error::msg(format!(
            "SQLite database file {} does not exist",
            db_path.display()
        )));
    }
    if exclude_tables.is_empty() {
        // No sanitizing to do: the live file itself is zipped.
        return Ok(Some(DatabaseDump {
            path: db_path,
            entry: "database.sqlite".to_string(),
            owned: false,
        }));
    }
    // Archive a sanitized copy, never the live file — its sessions
    // table holds usable login IDs.
    let sanitized = sanitized_database_copy(&db_path, exclude_tables, temp_dir)?;
    Ok(Some(DatabaseDump {
        path: sanitized,
        entry: "database.sqlite".to_string(),
        owned: true,
    }))
}

/// Copy a SQLite database, delete every row of the excluded tables from
/// the copy, and `VACUUM` it so the deleted rows' bytes don't linger in
/// free pages. The live database is never touched.
///
/// Uses the `sqlite3` CLI — the same tool the db-dumper package already
/// shells out to. Fails closed: a missing CLI, an invalid table name, or
/// a failed statement aborts the backup instead of archiving live
/// sessions. Tables that don't exist are skipped, so the exclusion never
/// breaks a backup of an app without that table.
fn sanitized_database_copy(
    db_path: &Path,
    tables: &[String],
    temp_dir: &Path,
) -> laravel::Result<PathBuf> {
    for table in tables {
        let mut chars = table.chars();
        let valid = !table.is_empty()
            && chars
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            return Err(laravel::Error::msg(format!(
                "invalid table name in backup exclusion list: {table}"
            )));
        }
    }
    // Create exclusively with owner-only permissions from the first
    // byte: fs::copy to a predictable temp path would follow a
    // pre-planted symlink and start out world-readable under a
    // permissive umask.
    let (temp, mut output) = create_temp_file(temp_dir, "sanitized.sqlite")?;
    // The copy holds the whole database: any failure deletes it
    // instead of leaving it in the temp directory.
    let result = (|| -> laravel::Result<()> {
        let mut input = std::fs::File::open(db_path)?;
        std::io::copy(&mut input, &mut output)?;
        drop(output);
        for table in tables {
            if !sqlite_table_exists(&temp, table)? {
                continue;
            }
            run_sqlite3(&temp, &format!("DELETE FROM \"{table}\";"))?;
        }
        run_sqlite3(&temp, "VACUUM;")?;
        Ok(())
    })();
    match result {
        Ok(()) => Ok(temp),
        Err(error) => {
            let _ = std::fs::remove_file(&temp);
            Err(error)
        }
    }
}

fn sqlite_table_exists(db_path: &Path, table: &str) -> laravel::Result<bool> {
    let out = run_sqlite3(
        db_path,
        &format!("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '{table}';"),
    )?;
    Ok(out.trim() == "1")
}

fn run_sqlite3(db_path: &Path, sql: &str) -> laravel::Result<String> {
    let output = std::process::Command::new("sqlite3")
        .arg(db_path)
        .arg(sql)
        .output()
        .map_err(|error| {
            laravel::Error::msg(format!(
                "sqlite3 CLI is required to exclude tables from backups: {error}"
            ))
        })?;
    if !output.status.success() {
        return Err(laravel::Error::msg(format!(
            "sqlite3 {sql} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_path_parsing() {
        assert_eq!(
            sqlite_path("sqlite://database/database.sqlite?mode=rwc"),
            Some(PathBuf::from("database/database.sqlite"))
        );
        assert_eq!(sqlite_path("sqlite::memory:"), None);
        assert_eq!(
            sqlite_path("sqlite3://database/app.sqlite"),
            Some(PathBuf::from("database/app.sqlite"))
        );
        assert_eq!(
            sqlite_path("SQLITE://database/app.sqlite"),
            Some(PathBuf::from("database/app.sqlite"))
        );
        assert_eq!(sqlite_path("postgres://localhost/app"), None);
        assert_eq!(sqlite_path(""), None);
    }

    #[test]
    fn database_name_from_url() {
        assert_eq!(database_name("mysql://root:secret@db:3306/shop"), "shop");
        assert_eq!(
            database_name("postgres://user@db:5432/app?sslmode=require"),
            "app"
        );
        assert_eq!(database_name("mongodb://localhost:27017/store"), "store");
        assert_eq!(database_name("mysql://localhost"), "database");
        assert_eq!(database_name("mysql://localhost:3306?x=1"), "database");
        assert_eq!(database_name(""), "database");
    }

    #[test]
    fn malformed_url_never_echoes_credentials() {
        // A URL without `://` makes the dumper echo the whole URL in
        // its error — and the URL can hold a password. The backup
        // rejects it first, with a message that never repeats it.
        let err = dump_database("mysql:root:s3cret@host/db", &[], Path::new("")).unwrap_err();
        assert!(!err.to_string().contains("s3cret"));
        assert!(err.to_string().contains("DATABASE_URL must look like"));
    }

    #[test]
    fn unsupported_scheme_fails_closed() {
        let err = dump_database("oracle://localhost/app", &[], Path::new("")).unwrap_err();
        assert!(err.to_string().contains("unsupported database URL scheme"));
        // The error must not echo the URL (it may hold a password).
        assert!(!err.to_string().contains("oracle://localhost/app"));
    }

    #[test]
    fn empty_url_dumps_nothing() {
        assert!(dump_database("", &[], Path::new("")).unwrap().is_none());
    }

    #[test]
    fn mysql_without_a_server_fails_instead_of_silently_skipping() {
        // mysqldump is installed, but nothing listens on this port, so
        // the dump fails — and the backup must report that, not archive
        // a backup with no database in it.
        let err =
            dump_database("mysql://root@127.0.0.1:1/no_such_db", &[], Path::new("")).unwrap_err();
        assert!(err.to_string().contains("MySQL dump failed"));
    }

    #[test]
    fn mongo_without_a_binary_fails_closed() {
        // mongodump is not installed on this machine.
        let err = dump_database("mongodb://127.0.0.1:27017/app", &[], Path::new("")).unwrap_err();
        assert!(err.to_string().contains("MongoDB dump failed"));
    }

    #[test]
    fn database_name_is_reduced_to_a_safe_label() {
        assert_eq!(database_name("mysql://host/..\\..\\evil"), "evil");
        assert_eq!(database_name("mysql://host/a b\nc"), "a_b_c");
        assert_eq!(database_name("mysql://host/.."), "database");
    }
}
