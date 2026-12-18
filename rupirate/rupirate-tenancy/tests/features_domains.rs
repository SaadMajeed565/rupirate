//! Feature tests for the tenancy fully-featured build: multiple domains
//! per tenant, database names/URLs derived from the tenant id,
//! `tenants:create --derive-database` / `--migrate`, and `tenants:seed`.
//!
//! `tenants:rollback` is intentionally NOT tested: there is no such
//! command (see the module docs in `src/commands.rs`).
//!
//! The `tenants:seed` / `tenants:create --migrate` subprocess step cannot
//! run end to end from a test binary: it re-invokes the application
//! binary, and the test binary is the test harness, not an application
//! binary. So those tests prove the command construction with `--dry-run`
//! and prove the underlying `db:seed` on a tenant connection in-process
//! (`db:seed --database=tenant_<id> <seeder> --force`).

use laravel::db::seeder;
use laravel::model::{create, model};
use laravel::testing::MakesConsoleRequests;
use laravel::time::Timestamp;
use laravel::Application;
use rupirate_tenancy::{Tenancy, TenancyServiceProvider};

/// Serializes application creation: the factories set process-wide
/// environment variables (`TENANCY_IDENTIFICATION`) that the provider
/// reads while the app is built, and tests in this binary run on
/// parallel threads. Every factory holds this lock from its first
/// `set_var` until the app is created, and sets every variable the
/// tenancy config reads, so no app can observe another test's values.
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_env() -> std::sync::MutexGuard<'static, ()> {
    ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner())
}

fn create() -> Application {
    let _guard = lock_env();
    std::env::set_var("TENANCY_IDENTIFICATION", "domain");
    std::env::remove_var("TENANCY_BASE_DOMAIN");
    std::env::remove_var("TENANCY_CENTRAL_DOMAINS");
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(TenancyServiceProvider);
        })
        .with_seeders(|seeders, _| {
            seeders.discover(env!("CARGO_CRATE_NAME"));
        })
        .with_commands(|commands, _| {
            // `SeedTenants` is a struct command, so discovery does not
            // pick it up; the provider registers it in real apps with
            // this same line (see the coordinator note in the report).
            commands.add::<rupirate_tenancy::commands::SeedTenants>();
        })
        .create()
}

/// Like `create` but WITHOUT `refresh_database()`. `refresh_database`
/// wraps every connection in a never-committed transaction, so a second
/// connection to the same SQLite file can never see the first
/// connection's writes. This factory commits normally, so the seed test
/// can observe the seeder's writes from a second connection. The
/// central `tenants` table must be created by hand (see
/// `CREATE_TENANTS`).
fn create_committed() -> Application {
    let _guard = lock_env();
    std::env::set_var("TENANCY_IDENTIFICATION", "domain");
    std::env::remove_var("TENANCY_BASE_DOMAIN");
    std::env::remove_var("TENANCY_CENTRAL_DOMAINS");
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_providers(|providers| {
            providers.add(TenancyServiceProvider);
        })
        .with_seeders(|seeders, _| {
            seeders.discover(env!("CARGO_CRATE_NAME"));
        })
        .create()
}

const CREATE_TENANTS: &str = "CREATE TABLE tenants (id VARCHAR NOT NULL PRIMARY KEY, domain VARCHAR NOT NULL UNIQUE, database VARCHAR NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)";
const CREATE_TENANT_DOMAINS: &str = "CREATE TABLE tenant_domains (id INTEGER PRIMARY KEY AUTOINCREMENT, tenant_id VARCHAR NOT NULL, domain VARCHAR NOT NULL UNIQUE, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)";

/// A model that lives in a tenant's database, for the seed test.
#[model]
pub struct Note {
    #[key]
    pub id: i64,
    pub body: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

const CREATE_NOTES: &str = "CREATE TABLE notes (id INTEGER PRIMARY KEY AUTOINCREMENT, body TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)";

/// Test seeder: writes one row into the default connection's `notes`
/// table. `db:seed --database=tenant_<id>` runs it on the tenant's
/// database.
#[seeder]
pub async fn tenant_notes() -> laravel::Result<()> {
    create!(Note {
        body: "seeded note".to_owned(),
    })
    .await?;
    Ok(())
}

fn temp_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rupirate-tenancy-features-domains-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A `Tenancy` whose database directory is `dir`, so tenant file URLs
/// under `dir` pass confinement. Built from the app-resolved service's
/// config, outside any tenant context (so the central connection it
/// captures is the real one).
async fn tenancy_in_dir(app: &Application, dir: &std::path::Path) -> Tenancy {
    let resolved = app.resolve::<Tenancy>().await;
    let mut config = resolved.config().clone();
    config.database_directory = dir.display().to_string();
    Tenancy::new(config)
}

/// Gap 3: secondary domains round-trip through add / list / remove.
#[laravel::test(app = create)]
async fn domains_round_trip(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    assert!(tenancy.domains().list("acme").await.unwrap().is_empty());

    tenancy
        .domains()
        .add("acme", "shop.acme.example.com")
        .await
        .unwrap();
    tenancy
        .domains()
        .add("acme", "ACME-2.EXAMPLE.COM.")
        .await
        .unwrap();

    assert_eq!(
        tenancy.domains().list("acme").await.unwrap(),
        vec!["acme-2.example.com", "shop.acme.example.com"],
        "domains are stored normalized, in domain order"
    );

    tenancy
        .domains()
        .remove("shop.acme.example.com")
        .await
        .unwrap();
    assert_eq!(
        tenancy.domains().list("acme").await.unwrap(),
        vec!["acme-2.example.com"]
    );

    // Removing a domain that is not a secondary domain is an error,
    // including the tenant's legacy domain (it lives on the tenants row).
    let err = tenancy
        .domains()
        .remove("shop.acme.example.com")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("no secondary domain"), "{err}");
    let err = tenancy
        .domains()
        .remove("acme.example.com")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("no secondary domain"), "{err}");
}

/// Gap 3: `find_by_domain` resolves a secondary domain, the legacy
/// single domain keeps working, and duplicates are refused.
#[laravel::test(app = create)]
async fn find_by_domain_resolves_secondary_domain(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();
    tenancy
        .tenants()
        .create("beta", "beta.example.com", "sqlite::memory:")
        .await
        .unwrap();

    tenancy
        .domains()
        .add("acme", "shop.acme.example.com")
        .await
        .unwrap();

    // Legacy domain still resolves.
    assert_eq!(
        tenancy
            .domains()
            .find_tenant("acme.example.com")
            .await
            .unwrap()
            .unwrap()
            .id,
        "acme"
    );
    // Secondary domain resolves, normalized at lookup.
    assert_eq!(
        tenancy
            .domains()
            .find_tenant("SHOP.ACME.EXAMPLE.COM.")
            .await
            .unwrap()
            .unwrap()
            .id,
        "acme"
    );
    assert!(tenancy
        .domains()
        .find_tenant("missing.example.com")
        .await
        .unwrap()
        .is_none());

    // A domain cannot be added twice, and cannot be another tenant's
    // legacy domain.
    let err = tenancy
        .domains()
        .add("beta", "shop.acme.example.com")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("already"), "{err}");
    let err = tenancy
        .domains()
        .add("beta", "acme.example.com")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("already"), "{err}");

    // A domain cannot be added for a tenant that does not exist, and
    // an empty domain is rejected.
    let err = tenancy
        .domains()
        .add("missing", "x.example.com")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("no tenant with id"), "{err}");
    let err = tenancy.domains().add("acme", "").await.unwrap_err();
    assert!(err.to_string().contains("must not be empty"), "{err}");
}

/// Gap 4: the derived name is `{prefix}{id}{suffix}`, and the derived
/// URL uses the template when set and the SQLite file URL otherwise.
#[laravel::test(app = create)]
async fn derived_name_and_url(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;

    // Defaults: no prefix/suffix, no template.
    assert_eq!(tenancy.databases().derived_name("acme"), "acme");
    assert_eq!(
        tenancy.databases().derived_url("acme"),
        "sqlite://storage/app/tenants/acme.db?mode=rwc"
    );

    // Prefix/suffix apply to the name, and the template takes the
    // DERIVED name (not the bare id).
    let mut config = tenancy.config().clone();
    config.database_name_prefix = "tenant_".to_owned();
    config.database_name_suffix = "_db".to_owned();
    config.database_url_template = "sqlite:///data/{tenant}.db".to_owned();
    let tenancy = Tenancy::new(config);
    assert_eq!(tenancy.databases().derived_name("acme"), "tenant_acme_db");
    assert_eq!(
        tenancy.databases().derived_url("acme"),
        "sqlite:///data/tenant_acme_db.db"
    );

    // Without a template, the SQLite file URL uses the derived name.
    let mut config = tenancy.config().clone();
    config.database_url_template = String::new();
    let tenancy = Tenancy::new(config);
    assert_eq!(
        tenancy.databases().derived_url("acme"),
        "sqlite://storage/app/tenants/tenant_acme_db.db?mode=rwc"
    );
}

/// Gap 4: `create_with_derived_database` stores the derived URL, the
/// file is confined under the database directory, and a prefix/suffix
/// that produces an invalid name is refused instead of stored.
#[laravel::test(app = create)]
async fn create_with_derived_database(app: Application) {
    let dir = temp_dir();
    let tenancy = tenancy_in_dir(&app, &dir).await;

    let tenant = tenancy
        .tenants()
        .create_with_derived_database("acme", "acme.example.com")
        .await
        .unwrap();
    assert_eq!(
        tenant.database,
        format!("sqlite://{}/acme.db?mode=rwc", dir.display()),
        "the stored URL is the derived SQLite file URL"
    );
    assert!(
        tenant
            .database
            .starts_with(&format!("sqlite://{}", dir.display())),
        "the derived file is confined under the database directory"
    );

    // The derived database is usable: a table created through `run_as`
    // creates the file.
    tenancy
        .context()
        .run_as(&tenant, async {
            laravel::db::default_connection()
                .unwrap()
                .query(CREATE_NOTES)
                .statement()
                .await
                .unwrap();
        })
        .await
        .unwrap();
    assert!(
        dir.join("acme.db").exists(),
        "the derived SQLite file was created on first use"
    );
    // `run_as` leaves the tenant current in this task; stop being acme
    // before creating another tenant.
    tenancy.context().forget(&tenant).await.unwrap();

    // A second tenant gets its own derived file, not acme's.
    let beta = tenancy
        .tenants()
        .create_with_derived_database("beta", "beta.example.com")
        .await
        .unwrap();
    assert_eq!(
        beta.database,
        format!("sqlite://{}/beta.db?mode=rwc", dir.display())
    );

    // A prefix that makes the derived name invalid is refused.
    let mut config = tenancy.config().clone();
    config.database_name_prefix = "ACME_".to_owned();
    let tenancy = Tenancy::new(config);
    let err = tenancy
        .tenants()
        .create_with_derived_database("gamma", "gamma.example.com")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("derived database name"),
        "an invalid derived name must be refused, got: {err}"
    );
    assert!(tenancy.tenants().find("gamma").await.unwrap().is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

/// Gap 4 + Gap 5 (CLI): `tenants:create --derive-database` works,
/// `--migrate --dry-run` prints the migrate command, and passing
/// neither or both of `--database` / `--derive-database` is an error.
#[laravel::test(app = create)]
async fn cli_derive_database_and_migrate_dry_run(app: Application) {
    app.command("tenants:create acme acme.example.com --derive-database --migrate --dry-run")
        .await
        .assert_successful()
        .assert_error_output_contains("Tenant `acme` created")
        .assert_output_contains("migrate --database=tenant_acme --force");

    let tenancy = app.resolve::<Tenancy>().await;
    assert_eq!(
        tenancy
            .tenants()
            .find("acme")
            .await
            .unwrap()
            .unwrap()
            .database,
        "sqlite://storage/app/tenants/acme.db?mode=rwc",
        "the CLI stored the derived URL"
    );

    app.command("tenants:create beta beta.example.com")
        .await
        .assert_failed()
        .assert_error_output_contains("needs --database or --derive-database");

    app.command(
        "tenants:create gamma gamma.example.com --database=sqlite::memory: --derive-database",
    )
    .await
    .assert_failed()
    .assert_error_output_contains("either --database or --derive-database");
}

/// Gap 6: `tenants:seed --dry-run` prints the `db:seed` command per
/// tenant, with the seeder name and `--force` passed through.
#[laravel::test(app = create)]
async fn seed_command_dry_run(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.command("tenants:seed --tenant=acme --seeder=tenant_notes --force --dry-run")
        .await
        .assert_successful()
        .assert_output_contains("db:seed tenant_notes --database=tenant_acme --force");

    app.command("tenants:seed --tenant=missing --dry-run")
        .await
        .assert_failed()
        .assert_error_output_contains("no tenant with id `missing`");
}

/// Gap 6: the underlying `db:seed` runs the seeder on the tenant's
/// database (in-process proof: the subprocess step cannot run from a
/// test binary, so the dry-run test above proves the command
/// construction and this test proves the seeding itself).
#[laravel::test(app = create_committed)]
async fn db_seed_runs_seeder_on_tenant_database(app: Application) {
    laravel::db::default_connection()
        .unwrap()
        .query(CREATE_TENANTS)
        .statement()
        .await
        .unwrap();
    laravel::db::default_connection()
        .unwrap()
        .query(CREATE_TENANT_DOMAINS)
        .statement()
        .await
        .unwrap();
    let dir = temp_dir();
    let tenancy = tenancy_in_dir(&app, &dir).await;
    let acme = tenancy
        .tenants()
        .create(
            "acme",
            "acme.example.com",
            &format!("sqlite://{}/acme.db?mode=rwc", dir.display()),
        )
        .await
        .unwrap();

    tenancy
        .context()
        .run_as(&acme, async {
            laravel::db::default_connection()
                .unwrap()
                .query(CREATE_NOTES)
                .statement()
                .await
                .unwrap();
        })
        .await
        .unwrap();
    // Do NOT forget the tenant here: `forget` removes the `tenant_acme`
    // connection, and `db:seed --database=tenant_acme` needs it
    // registered (the provider pre-registers tenants at boot, but this
    // tenant was created after boot, so `run_as` registered it).

    app.command("db:seed --database=tenant_acme tenant_notes --force")
        .await
        .assert_successful()
        .assert_error_output_contains("Database seeded.");

    let bodies = tenancy
        .context()
        .run_as(&acme, async {
            Note::query()
                .get()
                .await
                .unwrap()
                .into_iter()
                .map(|note| note.body)
                .collect::<Vec<_>>()
        })
        .await
        .unwrap();
    assert_eq!(bodies, vec!["seeded note"]);

    let _ = std::fs::remove_dir_all(&dir);
}
