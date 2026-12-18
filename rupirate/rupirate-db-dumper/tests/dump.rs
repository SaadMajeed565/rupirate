use rupirate_db_dumper::{
    Bzip2Compressor, DbDumperError, Dumper, GzipCompressor, MongoDumper, MysqlDumper,
    PostgresDumper, SqliteDumper,
};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn test_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "rupirate-db-dumper-{}-{}-{}",
        std::process::id(),
        name,
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A fake dump binary: a shell script that logs every invocation's argv
/// to a file baked into the script, then runs `body`.
fn fake_binary(dir: &Path, body: &str) -> (PathBuf, PathBuf) {
    let path = dir.join("fake-dump");
    let log = dir.join("calls.log");
    let script = format!(
        "#!/bin/sh\necho \"CALL:$*\" >> '{}'\n{}",
        log.display(),
        body
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    (path, log)
}

fn calls(log: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    text.lines().map(|line| line.to_string()).collect()
}

const SQL_BODY: &str = "printf 'CREATE TABLE `users` (id INT) ENGINE=InnoDB AUTO_INCREMENT=42;\\nINSERT INTO users VALUES (1);\\n'";

#[test]
fn command_lines_do_not_leak_passwords() {
    let cmd = MysqlDumper::new("app")
        .password("hunter2")
        .host("db.internal")
        .command_line();
    assert!(!cmd.iter().any(|a| a.contains("hunter2")));
    assert!(cmd.contains(&"--host=db.internal".to_string()));
}

#[test]
fn postgres_command_line() {
    let cmd = PostgresDumper::new("app").username("pg").command_line();
    assert_eq!(cmd[0], "pg_dump");
    assert!(cmd.contains(&"--username=pg".to_string()));
}

#[test]
fn sqlite_command_line() {
    let cmd = SqliteDumper::new("/tmp/x.db").command_line();
    assert_eq!(cmd[2], ".dump");
}

#[test]
fn missing_binaries_are_reported() {
    assert!(matches!(
        MysqlDumper::new("db")
            .binary("no-such-mysqldump")
            .dump_to_string()
            .unwrap_err(),
        DbDumperError::BinaryNotFound(_)
    ));
    // The database file must exist (a missing file is refused
    // before spawning), so point at a real file here.
    let existing = std::env::temp_dir().join(format!(
        "rupirate-db-dumper-existing-{}.db",
        std::process::id()
    ));
    std::fs::write(&existing, b"").unwrap();
    assert!(matches!(
        SqliteDumper::new(&existing)
            .binary("no-such-sqlite3")
            .dump_to_string()
            .unwrap_err(),
        DbDumperError::BinaryNotFound(_)
    ));
    let _ = std::fs::remove_file(&existing);
    assert!(matches!(
        MongoDumper::new("db")
            .binary("no-such-mongodump")
            .dump_to_string()
            .unwrap_err(),
        DbDumperError::BinaryNotFound(_)
    ));
}

#[test]
fn debug_output_redacts_passwords() {
    let mysql = MysqlDumper::new("app").password("hunter2").username("root");
    let debug = format!("{mysql:?}");
    assert!(
        !debug.contains("hunter2"),
        "MysqlDumper Debug leaked password: {debug}"
    );
    let pg = PostgresDumper::new("app").password("hunter2");
    let debug = format!("{pg:?}");
    assert!(
        !debug.contains("hunter2"),
        "PostgresDumper Debug leaked password: {debug}"
    );
    let mongo = MongoDumper::new("app").password("hunter2");
    let debug = format!("{mongo:?}");
    assert!(
        !debug.contains("hunter2"),
        "MongoDumper Debug leaked password: {debug}"
    );
}

#[test]
fn fake_mysql_dump_round_trip() {
    let dir = test_dir("mysql-roundtrip");
    let (binary, log) = fake_binary(&dir, SQL_BODY);
    let dumper = MysqlDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .host("db.internal")
        .username("backup")
        .password("hunter2");
    let sql = dumper.dump_to_string().unwrap();
    assert!(sql.contains("CREATE TABLE `users`"));
    assert!(sql.contains("INSERT INTO users VALUES (1)"));
    let recorded = calls(&log);
    assert_eq!(recorded.len(), 1);
    assert!(recorded[0].contains("--single-transaction"));
    assert!(
        !recorded[0].contains("hunter2"),
        "password in argv: {}",
        recorded[0]
    );

    let out = dir.join("dump.sql");
    dumper.dump_to_file(&out).unwrap();
    assert!(std::fs::read_to_string(&out)
        .unwrap()
        .contains("CREATE TABLE `users`"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mysql_exclude_tables_data_runs_two_passes() {
    let dir = test_dir("mysql-two-pass");
    let (binary, log) = fake_binary(&dir, SQL_BODY);
    let dumper = MysqlDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .exclude_tables(["cache"])
        .exclude_tables_data(["logs"]);
    let sql = dumper.dump_to_string().unwrap();
    assert!(sql.contains("CREATE TABLE `users`"));
    let recorded = calls(&log);
    assert_eq!(recorded.len(), 2, "expected 2 passes, got {recorded:?}");
    assert!(
        recorded[0].contains("--no-data"),
        "schema pass: {}",
        recorded[0]
    );
    assert!(
        recorded[0].contains("--ignore-table=shop.cache"),
        "schema pass: {}",
        recorded[0]
    );
    assert!(
        !recorded[0].contains("--ignore-table=shop.logs"),
        "schema pass: {}",
        recorded[0]
    );
    assert!(
        recorded[1].contains("--no-create-info"),
        "data pass: {}",
        recorded[1]
    );
    assert!(
        recorded[1].contains("--ignore-table=shop.logs"),
        "data pass: {}",
        recorded[1]
    );
    assert!(
        recorded[1].contains("--ignore-table=shop.cache"),
        "data pass: {}",
        recorded[1]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mysql_skip_auto_increment_strips_the_option() {
    let dir = test_dir("mysql-skip-ai");
    let (binary, _log) = fake_binary(&dir, SQL_BODY);
    let sql = MysqlDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .skip_auto_increment()
        .dump_to_string()
        .unwrap();
    assert!(
        !sql.contains("AUTO_INCREMENT"),
        "option not stripped: {sql}"
    );
    assert!(sql.contains("INSERT INTO users VALUES (1)"));
    let kept = MysqlDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .dump_to_string()
        .unwrap();
    assert!(kept.contains("AUTO_INCREMENT=42"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dump_to_file_creates_parent_dirs_and_streams_bytes_exactly() {
    let dir = test_dir("file-bytes");
    let body = "printf '\\377\\376binary\\000bytes'";
    let (binary, _log) = fake_binary(&dir, body);
    let out = dir.join("nested").join("deep").join("dump.sql");
    PostgresDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .dump_to_file(&out)
        .unwrap();
    assert_eq!(
        std::fs::read(&out).unwrap(),
        vec![0xff, 0xfe, b'b', b'i', b'n', b'a', b'r', b'y', 0x00, b'b', b'y', b't', b'e', b's']
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn failed_dump_leaves_no_file_and_no_temp_file() {
    let dir = test_dir("failed-dump");
    let (binary, _log) = fake_binary(&dir, "echo 'fake failure' >&2; exit 3");
    let out = dir.join("dump.sql");
    let err = MysqlDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .dump_to_file(&out)
        .unwrap_err();
    assert!(matches!(err, DbDumperError::CommandFailed { .. }));
    assert!(matches!(
        err,
        DbDumperError::CommandFailed { ref stderr, .. } if stderr.contains("fake failure")
    ));
    assert!(!out.exists());
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn append_mode_writes_twice() {
    let dir = test_dir("append");
    let (binary, _log) = fake_binary(&dir, SQL_BODY);
    let out = dir.join("dump.sql");
    let dumper = MysqlDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .use_append_mode();
    dumper.dump_to_file(&out).unwrap();
    dumper.dump_to_file(&out).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert_eq!(text.matches("INSERT INTO users VALUES (1);").count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn append_mode_rejects_a_compressor() {
    let dir = test_dir("append-gzip");
    let (binary, _log) = fake_binary(&dir, SQL_BODY);
    let out = dir.join("dump.sql.gz");
    let err = MysqlDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .use_append_mode()
        .use_compressor(GzipCompressor)
        .dump_to_file(&out)
        .unwrap_err();
    assert!(matches!(err, DbDumperError::InvalidArgument(_)));
    assert!(!out.exists());
    // The same rejection applies on the buffered skip_auto_increment path.
    let err = MysqlDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .use_append_mode()
        .use_compressor(GzipCompressor)
        .skip_auto_increment()
        .dump_to_file(&out)
        .unwrap_err();
    assert!(matches!(err, DbDumperError::InvalidArgument(_)));
    assert!(!out.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn gzip_compressor_round_trip() {
    if Command::new("gzip").arg("--version").output().is_err() {
        return;
    }
    let dir = test_dir("gzip");
    let (binary, _log) = fake_binary(&dir, SQL_BODY);
    let out = dir.join("dump.sql.gz");
    MysqlDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .use_compressor(GzipCompressor)
        .dump_to_file(&out)
        .unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(&bytes[..2], &[0x1f, 0x8b], "not a gzip file");
    let decompressed = Command::new("gzip").arg("-dc").arg(&out).output().unwrap();
    assert!(decompressed.status.success());
    let text = String::from_utf8_lossy(&decompressed.stdout);
    assert!(text.contains("INSERT INTO users VALUES (1);"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bzip2_compressor_round_trip() {
    if Command::new("bzip2").arg("--version").output().is_err() {
        return;
    }
    let dir = test_dir("bzip2");
    let (binary, _log) = fake_binary(&dir, SQL_BODY);
    let out = dir.join("dump.sql.bz2");
    PostgresDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .use_compressor(Bzip2Compressor)
        .dump_to_file(&out)
        .unwrap();
    let decompressed = Command::new("bzip2").arg("-dc").arg(&out).output().unwrap();
    assert!(decompressed.status.success());
    let text = String::from_utf8_lossy(&decompressed.stdout);
    assert!(text.contains("INSERT INTO users VALUES (1);"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_compressor_binary_is_reported() {
    let dir = test_dir("missing-compressor");
    let (binary, _log) = fake_binary(&dir, SQL_BODY);
    let out = dir.join("dump.sql.gz");
    struct NoSuchCompressor;
    impl rupirate_db_dumper::Compressor for NoSuchCompressor {
        fn program(&self) -> PathBuf {
            "definitely-not-a-compressor-xyz".into()
        }
        fn extension(&self) -> &str {
            "zz"
        }
    }
    let err = MysqlDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .use_compressor(NoSuchCompressor)
        .dump_to_file(&out)
        .unwrap_err();
    assert!(matches!(err, DbDumperError::BinaryNotFound(_)));
    assert!(!out.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sqlite_live_include_and_exclude_tables() {
    if Command::new("sqlite3").arg("--version").output().is_err() {
        return;
    }
    let dir = test_dir("sqlite-tables");
    let db = dir.join("shop.db");
    let setup = "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT); \
        INSERT INTO users VALUES (1, 'Ada'); \
        CREATE TABLE logs (id INTEGER PRIMARY KEY, msg TEXT); \
        INSERT INTO logs VALUES (1, 'hello'); \
        CREATE TABLE sessions (id INTEGER PRIMARY KEY, token TEXT); \
        INSERT INTO sessions VALUES (1, 'tok'); \
        CREATE TABLE user_data (id INTEGER PRIMARY KEY, v TEXT); \
        INSERT INTO user_data VALUES (1, 'underscore'); \
        CREATE TABLE userXdata (id INTEGER PRIMARY KEY, v TEXT); \
        INSERT INTO userXdata VALUES (1, 'other');";
    let status = Command::new("sqlite3")
        .arg(&db)
        .arg(setup)
        .status()
        .unwrap();
    assert!(status.success());

    let only_users = SqliteDumper::new(&db)
        .include_tables(["users"])
        .dump_to_string()
        .unwrap();
    assert!(only_users.contains("CREATE TABLE users"));
    assert!(only_users.contains("Ada"));
    assert!(!only_users.contains("CREATE TABLE logs"));
    assert!(!only_users.contains("CREATE TABLE sessions"));

    // `.dump` matches its argument with LIKE, so an unescaped `_` in
    // `user_data` would also match `userXdata`. The dumper escapes it.
    let only_underscore = SqliteDumper::new(&db)
        .include_tables(["user_data"])
        .dump_to_string()
        .unwrap();
    assert!(only_underscore.contains("CREATE TABLE user_data"));
    assert!(only_underscore.contains("underscore"));
    assert!(!only_underscore.contains("CREATE TABLE userXdata"));
    assert!(!only_underscore.contains("other"));

    let no_logs = SqliteDumper::new(&db)
        .exclude_tables(["logs"])
        .dump_to_string()
        .unwrap();
    assert!(no_logs.contains("CREATE TABLE users"));
    assert!(no_logs.contains("CREATE TABLE sessions"));
    assert!(no_logs.contains("tok"));
    assert!(!no_logs.contains("CREATE TABLE logs"));
    assert!(!no_logs.contains("hello"));

    let out = dir.join("dump.sql");
    SqliteDumper::new(&db)
        .exclude_tables_csv("logs, sessions")
        .dump_to_file(&out)
        .unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains("Ada"));
    assert!(!text.contains("hello"));
    assert!(!text.contains("tok"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mongo_dump_to_file_reports_missing_binary_and_leaves_no_file() {
    let dir = test_dir("mongo-missing");
    let out = dir.join("nested").join("dump.archive");
    let err = MongoDumper::new("shop")
        .binary("definitely-not-mongodump-xyz")
        .dump_to_file(&out)
        .unwrap_err();
    assert!(matches!(err, DbDumperError::BinaryNotFound(_)));
    assert!(!out.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mongo_fake_dump_writes_archive_args() {
    let dir = test_dir("mongo-fake");
    // Like real mongodump, the fake writes the archive file named
    // by --archive=<path> (a temporary path the crate renames).
    let (binary, log) = fake_binary(
        &dir,
        "for a in \"$@\"; do case \"$a\" in --archive=*) printf 'BSON' > \"${a#--archive=}\";; esac; done",
    );
    let out = dir.join("dump.archive");
    MongoDumper::new("shop")
        .binary(binary.to_string_lossy().as_ref())
        .username("backup")
        .password("hunter2")
        .gzip()
        .dump_to_file(&out)
        .unwrap();
    let recorded = calls(&log);
    assert_eq!(recorded.len(), 1);
    assert!(recorded[0].contains("--db=shop"), "args: {}", recorded[0]);
    assert!(recorded[0].contains("--gzip"), "args: {}", recorded[0]);
    assert!(recorded[0].contains("--archive="), "args: {}", recorded[0]);
    // mongodump has no password environment variable, so the real
    // password goes on the command line of the spawned process. Only
    // command_line() and Debug redact it.
    assert!(
        recorded[0].contains("--password=hunter2"),
        "args: {}",
        recorded[0]
    );
    let shown = MongoDumper::new("shop").password("hunter2").command_line();
    assert!(shown.contains(&"--password=[redacted]".to_string()));
    assert!(!shown.iter().any(|a| a.contains("hunter2")));
    let _ = std::fs::remove_dir_all(&dir);
}
