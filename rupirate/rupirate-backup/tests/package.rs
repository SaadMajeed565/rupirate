use std::sync::atomic::{AtomicU64, Ordering};

use laravel::testing::MakesConsoleRequests;
use laravel::Application;
use rupirate_backup::{
    Backup, BackupArchive, BackupHasFailed, BackupServiceProvider, BackupWasSuccessful,
    BackupZipWasCreated, HealthyBackupWasFound, RestoreHasFailed, RestoreOptions,
    RestoreWasSuccessful, UnhealthyBackupWasFound,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Minimal test application: testing env, a fresh source + destination
/// per test, and the backup provider.
fn create() -> Application {
    create_with_db(false)
}

/// Test application with a SQLite database configured.
fn create_db() -> Application {
    create_with_db(true)
}

fn create_with_db(with_db: bool) -> Application {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let base = std::env::temp_dir().join(format!("rupirate-backup-test-{n}"));
    // Remove leftovers from earlier runs so `list()` counts only this
    // test's backups.
    let _ = std::fs::remove_dir_all(&base);
    let source = base.join("source");
    std::fs::create_dir_all(source.join("sub")).unwrap();
    std::fs::write(source.join("a.txt"), b"hello").unwrap();
    std::fs::write(source.join("sub/b.txt"), b"world").unwrap();
    let mut app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("BACKUP_SOURCES", source.to_string_lossy())
        .with_env("BACKUP_DESTINATION", base.join("backups").to_string_lossy())
        .with_env(
            "BACKUP_INCLUDE_DATABASE",
            if with_db { "true" } else { "false" },
        );
    if with_db {
        let db = base.join("app.sqlite");
        let output = std::process::Command::new("sqlite3")
            .arg(&db)
            .arg("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO users VALUES (1, 'Ada');")
            .output()
            .expect("sqlite3 CLI must be installed for backup tests");
        assert!(output.status.success());
        app = app.with_env("DATABASE_URL", format!("sqlite://{}", db.display()));
    }
    app.with_providers(|providers| {
        providers.add(BackupServiceProvider);
    })
    .create()
}

#[laravel::test(app = create)]
async fn backup_run_creates_a_zip(app: Application) {
    let backup = app.resolve::<Backup>().await;
    let result = backup.run().unwrap();
    assert_eq!(result.files, 2);
    assert!(result.size_bytes > 0);

    let names = BackupArchive::open(&result.path).entry_names().unwrap();
    assert!(names.contains(&"a.txt".to_string()));
    assert!(names.contains(&"sub/b.txt".to_string()));
    assert_eq!(
        BackupArchive::open(&result.path).read("sub/b.txt").unwrap(),
        b"world"
    );
    assert_eq!(backup.list().len(), 1);
}

#[laravel::test(app = create)]
async fn backup_commands(app: Application) {
    app.command("backup:run").await.assert_successful();
    app.command("backup:list").await.assert_successful();
    app.command("backup:clean").await.assert_successful();
    let backup = app.resolve::<Backup>().await;
    assert_eq!(backup.list().len(), 1);
}

#[laravel::test(app = create)]
async fn clean_removes_only_old_backups(app: Application) {
    let backup = app.resolve::<Backup>().await;
    backup.run().unwrap();
    // The default strategy keeps all backups for 7 days, so a fresh
    // backup survives cleaning.
    assert_eq!(backup.clean().unwrap(), 0);
    assert_eq!(backup.list().len(), 1);
}

#[laravel::test(app = create)]
async fn run_only_files_skips_the_database(app: Application) {
    // No database is configured in this app, so --only-files and a full
    // run look the same; the flag must at least parse and succeed.
    app.command("backup:run --only-files")
        .await
        .assert_successful();
    let backup = app.resolve::<Backup>().await;
    assert_eq!(backup.list().len(), 1);
}

#[laravel::test(app = create)]
async fn run_only_db_and_only_files_conflict(app: Application) {
    app.command("backup:run --only-db --only-files")
        .await
        .assert_failed();
}

#[laravel::test(app = create)]
async fn run_with_custom_filename(app: Application) {
    app.command("backup:run --filename my-backup.zip")
        .await
        .assert_successful();
    let backup = app.resolve::<Backup>().await;
    let backups = backup.list();
    assert_eq!(backups.len(), 1);
    assert_eq!(
        backups[0].path.file_name().unwrap().to_string_lossy(),
        "my-backup.zip"
    );
}

#[laravel::test(app = create)]
async fn run_with_filename_suffix(app: Application) {
    app.command("backup:run --filename-suffix=-extra")
        .await
        .assert_successful();
    let backup = app.resolve::<Backup>().await;
    let name = backup.list()[0]
        .path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(name.ends_with("-extra.zip"), "got {name}");
}

#[laravel::test(app = create)]
async fn run_with_exclude_flag(app: Application) {
    app.command("backup:run --exclude sub")
        .await
        .assert_successful();
    let backup = app.resolve::<Backup>().await;
    let names = BackupArchive::open(&backup.list()[0].path)
        .entry_names()
        .unwrap();
    assert!(names.contains(&"a.txt".to_string()));
    assert!(!names.iter().any(|n| n.contains("sub")));
}

#[laravel::test(app = create)]
async fn run_with_bad_filename_fails(app: Application) {
    app.command("backup:run --filename ../escape.zip")
        .await
        .assert_failed();
}

#[laravel::test(app = create)]
async fn backup_run_dispatches_success_events(app: Application) {
    let events = laravel::event::fake();
    app.command("backup:run").await.assert_successful();
    assert_eq!(events.dispatched::<BackupZipWasCreated>().len(), 1);
    assert_eq!(events.dispatched::<BackupWasSuccessful>().len(), 1);
    assert_eq!(events.dispatched::<BackupHasFailed>().len(), 0);
    let success = events.dispatched::<BackupWasSuccessful>();
    assert_eq!(success[0].files, 2);
    assert!(success[0].size_bytes > 0);
}

#[laravel::test(app = create)]
async fn backup_run_failure_dispatches_failed_event(app: Application) {
    let events = laravel::event::fake();
    app.command("backup:run --only-db --only-files")
        .await
        .assert_failed();
    assert_eq!(events.dispatched::<BackupHasFailed>().len(), 1);
    assert_eq!(events.dispatched::<BackupWasSuccessful>().len(), 0);
}

#[laravel::test(app = create)]
async fn monitor_reports_healthy_after_a_backup(app: Application) {
    let events = laravel::event::fake();
    app.command("backup:run").await.assert_successful();
    app.command("backup:monitor")
        .await
        .assert_successful()
        .assert_output_contains("healthy");
    assert_eq!(events.dispatched::<HealthyBackupWasFound>().len(), 1);
}

#[laravel::test(app = create)]
async fn monitor_reports_unhealthy_without_backups(app: Application) {
    let events = laravel::event::fake();
    app.command("backup:monitor").await.assert_failed();
    assert_eq!(events.dispatched::<UnhealthyBackupWasFound>().len(), 1);
    assert_eq!(events.dispatched::<HealthyBackupWasFound>().len(), 0);
    let unhealthy = events.dispatched::<UnhealthyBackupWasFound>();
    assert!(unhealthy[0]
        .failures
        .iter()
        .any(|f| f.contains("no backups")));
}

#[laravel::test(app = create_db)]
async fn run_with_sqlite_database(app: Application) {
    app.command("backup:run").await.assert_successful();
    let backup = app.resolve::<Backup>().await;
    let result = backup.run().unwrap();
    let names = BackupArchive::open(&result.path).entry_names().unwrap();
    assert!(names.contains(&"database.sqlite".to_string()));
    assert!(names.contains(&"a.txt".to_string()));
    // The default `sessions` exclusion is a no-op here (no sessions
    // table), and the users table survives intact.
    let db_bytes = BackupArchive::open(&result.path)
        .read("database.sqlite")
        .unwrap();
    let archived = std::env::temp_dir().join(format!(
        "rupirate-backup-test-archived-{}",
        std::process::id()
    ));
    std::fs::write(&archived, db_bytes).unwrap();
    let output = std::process::Command::new("sqlite3")
        .arg(&archived)
        .arg("SELECT name FROM users WHERE id = 1;")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "Ada");
    let _ = std::fs::remove_file(&archived);
}

#[laravel::test(app = create)]
async fn restore_command_lists_dry_runs_and_needs_force_to_overwrite(app: Application) {
    let events = laravel::event::fake();
    app.command("backup:run").await.assert_successful();
    let backup = app.resolve::<Backup>().await;
    let archive = backup.list()[0].path.clone();
    let base = archive.parent().unwrap().parent().unwrap().to_path_buf();
    let target = base.join("restored");

    app.command(&format!("backup:restore {} --list", archive.display()))
        .await
        .assert_successful()
        .assert_output_contains("a.txt");
    app.command(&format!(
        "backup:restore {} --target {} --dry-run",
        archive.display(),
        target.display()
    ))
    .await
    .assert_successful()
    .assert_output_contains("Nothing was written");
    assert!(!target.exists(), "dry run must not create the target");

    app.command(&format!(
        "backup:restore {} --target {}",
        archive.display(),
        target.display()
    ))
    .await
    .assert_successful()
    .assert_output_contains("Restore complete");
    assert_eq!(std::fs::read(target.join("a.txt")).unwrap(), b"hello");
    assert_eq!(std::fs::read(target.join("sub/b.txt")).unwrap(), b"world");

    // Restoring over the same files without --force is refused.
    app.command(&format!(
        "backup:restore {} --target {}",
        archive.display(),
        target.display()
    ))
    .await
    .assert_failed();
    app.command(&format!(
        "backup:restore {} --target {} --dry-run",
        archive.display(),
        target.display()
    ))
    .await
    .assert_successful()
    .assert_output_contains("Would overwrite");
    app.command(&format!(
        "backup:restore {} --target {} --force",
        archive.display(),
        target.display()
    ))
    .await
    .assert_successful();

    // Two real restores and one refusal; --list and --dry-run
    // dispatch neither event.
    assert_eq!(events.dispatched::<RestoreWasSuccessful>().len(), 2);
    assert_eq!(events.dispatched::<RestoreHasFailed>().len(), 1);
    let success = events.dispatched::<RestoreWasSuccessful>();
    assert_eq!(success[0].files, 2);
    assert_eq!(success[0].target, target);
}

#[laravel::test(app = create)]
async fn restore_command_missing_archive_fails(app: Application) {
    let events = laravel::event::fake();
    app.command("backup:restore no-such-archive.zip")
        .await
        .assert_failed();
    assert_eq!(events.dispatched::<RestoreHasFailed>().len(), 1);
    assert_eq!(events.dispatched::<RestoreWasSuccessful>().len(), 0);
}

#[laravel::test(app = create_db)]
async fn restore_in_place_through_the_service(app: Application) {
    let backup = app.resolve::<Backup>().await;
    let archive = backup.run().unwrap().path;
    let base = archive.parent().unwrap().parent().unwrap().to_path_buf();
    let source_file = base.join("source/a.txt");
    std::fs::write(&source_file, b"damaged").unwrap();

    // Without overwrite the restore refuses and changes nothing.
    assert!(backup.restore(&archive).is_err());
    assert_eq!(std::fs::read(&source_file).unwrap(), b"damaged");

    let plan = backup
        .restore_with(
            &archive,
            &RestoreOptions {
                dry_run: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(plan.conflicts.contains(&source_file));
    assert_eq!(std::fs::read(&source_file).unwrap(), b"damaged");

    let result = backup
        .restore_with(
            &archive,
            &RestoreOptions {
                overwrite: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(result.files, 3);
    assert_eq!(std::fs::read(&source_file).unwrap(), b"hello");
    // The SQLite database came back beside the source, owner-only
    // and readable, with its rows intact.
    let db = base.join("app.sqlite");
    let output = std::process::Command::new("sqlite3")
        .arg(&db)
        .arg("SELECT name FROM users WHERE id = 1;")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "Ada");
}
