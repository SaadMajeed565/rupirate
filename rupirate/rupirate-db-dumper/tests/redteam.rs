//! Hostile-input regression tests (Phase A quality sweep).

use rupirate_db_dumper::{DbDumperError, Dumper, MongoDumper, MysqlDumper, SqliteDumper};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rupirate-db-dumper-redteam-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_sqlite_db(dir: &Path) -> PathBuf {
    let db = dir.join("test.db");
    let status = Command::new("sqlite3")
        .arg(&db)
        .arg(
            "CREATE TABLE \"my table\" (id INTEGER); INSERT INTO \"my table\" VALUES (1); \
             CREATE TABLE user_data (id INTEGER); INSERT INTO user_data VALUES (2); \
             CREATE TABLE userXdata (id INTEGER); INSERT INTO userXdata VALUES (3);",
        )
        .status();
    assert!(
        status.map(|s| s.success()).unwrap_or(false),
        "sqlite3 needed"
    );
    db
}

#[test]
fn mongo_uri_password_never_leaks() {
    let dumper = MongoDumper::create().uri("mongodb://backup:hunter2@db.example.com:27017/shop");
    let debug = format!("{dumper:?}");
    assert!(!debug.contains("hunter2"), "Debug leaked: {debug}");
    let cmd = dumper.command_line();
    assert!(
        !cmd.iter().any(|a| a.contains("hunter2")),
        "command_line leaked: {cmd:?}"
    );
    assert!(cmd.iter().any(|a| a.contains("[redacted]")));
}

#[test]
fn database_url_errors_do_not_echo_the_password() {
    let err = MysqlDumper::new("x")
        .set_database_url("postgres://backup:hunter2@db.example.com/shop")
        .unwrap_err();
    assert!(!format!("{err}").contains("hunter2"), "{err}");
    let err = MongoDumper::new("x")
        .set_database_url("mysql://backup:hunter2@db.example.com/shop")
        .unwrap_err();
    assert!(!format!("{err}").contains("hunter2"), "{err}");
}

#[test]
fn sqlite_missing_file_is_an_error_not_an_empty_dump() {
    let dir = temp_dir("missing");
    let missing = dir.join("nope.db");
    let err = SqliteDumper::new(&missing).dump_to_string().unwrap_err();
    assert!(matches!(err, DbDumperError::InvalidArgument(_)), "{err:?}");
    assert!(!missing.exists(), "missing db file must not be created");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sqlite_space_and_underscore_table_names_dump_exactly() {
    let dir = temp_dir("tables");
    let db = make_sqlite_db(&dir);
    let sql = SqliteDumper::new(&db)
        .include_tables(["my table"])
        .dump_to_string()
        .unwrap();
    assert!(sql.contains("my table"), "{sql}");
    assert!(sql.contains("VALUES(1)"), "{sql}");
    let sql = SqliteDumper::new(&db)
        .include_tables(["user_data"])
        .dump_to_string()
        .unwrap();
    assert!(sql.contains("VALUES(2)"), "{sql}");
    assert!(!sql.contains("VALUES(3)"), "LIKE wildcard leaked: {sql}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dump_file_is_owner_only_and_failure_keeps_existing_file() {
    let dir = temp_dir("perms");
    let db = make_sqlite_db(&dir);
    let out = dir.join("dump.sql");
    SqliteDumper::new(&db).dump_to_file(&out).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&out).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "dump file mode {mode:o}");
    }
    // A failing dump must not destroy the previous good dump.
    std::fs::write(&out, "previous good dump").unwrap();
    let err = SqliteDumper::new(&db)
        .binary("definitely-not-sqlite3-xyz")
        .dump_to_file(&out)
        .unwrap_err();
    assert!(matches!(err, DbDumperError::BinaryNotFound(_)));
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "previous good dump");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mongo_failure_keeps_existing_file() {
    let dir = temp_dir("mongo-keep");
    let out = dir.join("archive.gz");
    std::fs::write(&out, "previous good dump").unwrap();
    let err = MongoDumper::new("shop")
        .binary("definitely-not-mongodump-xyz")
        .dump_to_file(&out)
        .unwrap_err();
    assert!(matches!(err, DbDumperError::BinaryNotFound(_)));
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "previous good dump");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn timeout_kills_a_hung_dump_tool() {
    let dir = temp_dir("timeout");
    let db = make_sqlite_db(&dir);
    // A script that sleeps stands in for a hung dump tool.
    let fake = dir.join("hung-sqlite3");
    std::fs::write(&fake, "#!/bin/sh\nsleep 30\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let started = std::time::Instant::now();
    let err = SqliteDumper::new(&db)
        .binary(fake.display().to_string())
        .timeout(Duration::from_millis(300))
        .dump_to_string()
        .unwrap_err();
    assert!(matches!(err, DbDumperError::Timeout { .. }), "{err:?}");
    assert!(started.elapsed() < Duration::from_secs(10));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn empty_binary_and_zero_port_are_rejected() {
    assert!(MysqlDumper::new("shop")
        .binary("")
        .dump_to_string()
        .is_err());
    assert!(MysqlDumper::new("shop").port(0).dump_to_string().is_err());
}

#[test]
fn security_url_query_or_fragment_without_slash_is_refused() {
    for url in [
        "mysql://backup@db.example.com?sslmode=require",
        "mysql://backup@db.example.com:3306?sslmode=require",
        "mysql://backup@db.example.com#fragment",
        "mysql://backup@db.example.com/shop#fragment",
    ] {
        assert!(
            MysqlDumper::new("x").set_database_url(url).is_err(),
            "accepted {url}"
        );
    }
    assert!(MysqlDumper::new("x")
        .set_database_url("mysql://backup@db.example.com/shop")
        .is_ok());
}
