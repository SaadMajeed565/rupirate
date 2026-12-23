//! Red-team regression tests for rupirate-tenancy (Step A2, inverted
//! in Step B/C).
//!
//! Each test here first proved an attack against the unfixed crate
//! (see TENANCY-AUDIT.md) and now asserts the attack FAILS. The one
//! exception is `r_raw_tokio_spawn_loses_tenant_connection` (R-L2):
//! raw `tokio::spawn` losing the task-local context is framework
//! behaviour, not a crate bug, so that test stays a documentation test
//! — it asserts the raw spawn still fails AND `laravel::task::spawn`
//! still works. Local test data only (SQLite in-memory or temp files).

use laravel::model::{create, model};
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::time::Timestamp;
use laravel::Application;
use rupirate_tenancy::TenantContext;
use rupirate_tenancy::{
    IdentifyTenant, Tenancy, TenancyServiceProvider, TenantCache, TenantStorage, TENANT_CONTEXT_KEY,
};

/// Serializes application creation: the factories set process-wide
/// environment variables (`TENANCY_IDENTIFICATION`, ...) that the
/// provider reads while the app is built, and tests in this binary run
/// on parallel threads. Every factory holds this lock from its first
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
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.middleware(IdentifyTenant).group(|route| {
                    route.get("/whoami", whoami);
                });
            });
        })
        .create()
}

fn create_subdomain() -> Application {
    let _guard = lock_env();
    std::env::set_var("TENANCY_IDENTIFICATION", "subdomain");
    std::env::set_var("TENANCY_BASE_DOMAIN", "example.com");
    std::env::remove_var("TENANCY_CENTRAL_DOMAINS");
    create_locked()
}

fn create_central_domains() -> Application {
    let _guard = lock_env();
    std::env::set_var("TENANCY_IDENTIFICATION", "domain");
    std::env::remove_var("TENANCY_BASE_DOMAIN");
    std::env::set_var("TENANCY_CENTRAL_DOMAINS", "acme.example.com");
    create_locked()
}

/// The shared app builder, called with the env lock already held.
fn create_locked() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(TenancyServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.middleware(IdentifyTenant).group(|route| {
                    route.get("/whoami", whoami);
                });
            });
        })
        .create()
}

/// Like `create` but WITHOUT `refresh_database()`. `refresh_database`
/// wraps every connection in a never-committed transaction, so a second
/// connection to the same SQLite file can never see the first
/// connection's writes — that hides cross-tenant file sharing. This
/// factory commits normally, so the URL-attack test can observe it.
/// The central `tenants` table must be created by hand (see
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
        .create()
}

const CREATE_TENANTS: &str = "CREATE TABLE tenants (id VARCHAR NOT NULL PRIMARY KEY, domain VARCHAR NOT NULL UNIQUE, database VARCHAR NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)";
const CREATE_TENANT_DOMAINS: &str = "CREATE TABLE tenant_domains (id INTEGER PRIMARY KEY AUTOINCREMENT, tenant_id VARCHAR NOT NULL, domain VARCHAR NOT NULL UNIQUE, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)";

async fn whoami() -> String {
    TenantContext::current_id().unwrap_or_else(|| "central".to_owned())
}

#[model]
pub struct Note {
    #[key]
    pub id: i64,
    pub body: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

fn temp_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rupirate-tenancy-redteam-{}-{}",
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

const CREATE_NOTES: &str = "CREATE TABLE notes (id INTEGER PRIMARY KEY AUTOINCREMENT, body TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)";

/// R-H1 (inverted): central lookups use the connection captured at
/// boot, so `find` / `current` / `all` inside `run_as` query the
/// central database and return the central rows.
#[laravel::test(app = create)]
async fn r_central_lookups_fail_inside_run_as(app: Application) {
    let dir = temp_dir();
    let tenancy = tenancy_in_dir(&app, &dir).await;
    let acme_url = format!("sqlite://{}/acme.db?mode=rwc", dir.display());
    let acme = tenancy
        .tenants()
        .create("acme-lookups", "acme-lookups.example.com", &acme_url)
        .await
        .unwrap();

    // Outside run_as, central lookups work.
    assert!(tenancy
        .tenants()
        .find("acme-lookups")
        .await
        .unwrap()
        .is_some());

    // Inside run_as, the same calls still hit the central database.
    let (found, current, all) = tenancy
        .context()
        .run_as(&acme, async {
            (
                tenancy.tenants().find("acme-lookups").await.unwrap(),
                tenancy.context().current().await.unwrap(),
                tenancy.tenants().all().await.unwrap(),
            )
        })
        .await
        .unwrap();

    assert_eq!(found.unwrap().id, "acme-lookups");
    assert_eq!(current.unwrap().id, "acme-lookups");
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].id, "acme-lookups");

    let _ = std::fs::remove_dir_all(&dir);
}

/// R-H1b (inverted): even when the tenant DB HAS a `tenants` table
/// with a row central never wrote, `current()` inside `run_as` returns
/// the central record, not the tenant-DB row.
#[laravel::test(app = create)]
async fn r_current_inside_run_as_reads_tenant_db_table(app: Application) {
    let dir = temp_dir();
    let tenancy = tenancy_in_dir(&app, &dir).await;
    let acme_url = format!("sqlite://{}/acme.db?mode=rwc", dir.display());
    let acme = tenancy
        .tenants()
        .create("acme-confusion", "acme-confusion.example.com", &acme_url)
        .await
        .unwrap();

    let current = tenancy
        .context()
        .run_as(&acme, async {
            // Simulate a tenant DB that carries its own `tenants` table
            // (what `tenants:migrate` produces) with a row central never
            // wrote: same id, a database URL pointing elsewhere.
            laravel::db::default_connection()
                .unwrap()
                .query(
                    "CREATE TABLE tenants (id TEXT PRIMARY KEY, domain TEXT NOT NULL UNIQUE, database TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)",
                )
                .statement()
                .await
                .unwrap();
            laravel::db::default_connection()
                .unwrap()
                .query(
                    "INSERT INTO tenants (id, domain, database, created_at, updated_at) VALUES ('acme-confusion', 'acme-confusion.example.com', 'sqlite:///attacker.db?mode=rwc', '2026-01-01 00:00:00', '2026-01-01 00:00:00')",
                )
                .statement()
                .await
                .unwrap();
            tenancy.context().current().await.unwrap().unwrap()
        })
        .await
        .unwrap();

    assert_eq!(
        current.database, acme_url,
        "current() inside run_as must return the central record, not the tenant-DB row"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// R-H2 (inverted): creating a tenant inside `run_as` is refused, so
/// no row can land in the tenant's database.
#[laravel::test(app = create)]
async fn r_create_inside_run_as_writes_to_tenant_db(app: Application) {
    let dir = temp_dir();
    let tenancy = tenancy_in_dir(&app, &dir).await;
    let acme = tenancy
        .tenants()
        .create(
            "acme-create",
            "acme-create.example.com",
            &format!("sqlite://{}/acme.db?mode=rwc", dir.display()),
        )
        .await
        .unwrap();

    let err = tenancy
        .context()
        .run_as(&acme, async {
            tenancy
                .tenants()
                .create("beta", "beta.example.com", "sqlite::memory:")
                .await
        })
        .await
        .unwrap()
        .unwrap_err();
    assert!(
        err.to_string().contains("cannot create a tenant"),
        "create inside run_as must be refused, got: {err}"
    );

    assert!(
        tenancy.tenants().find("beta").await.unwrap().is_none(),
        "beta must not exist anywhere: the create was refused, not misplaced"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// R-H3 (inverted): a tenant's `database` URL may not name another
/// tenant's file. The create is rejected, so no tenant can read
/// another tenant's data through its URL.
///
/// Uses `create_committed` (no `refresh_database`): the harness's
/// never-committed transaction wraps every connection, so under the
/// normal factory a second connection to the same file can never see
/// the first connection's writes.
#[laravel::test(app = create_committed)]
async fn r_tenant_database_url_can_point_at_another_tenants_db(app: Application) {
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
    let acme_url = format!("sqlite://{}/acme.db?mode=rwc", dir.display());
    let acme = tenancy
        .tenants()
        .create("acme-url", "acme-url.example.com", &acme_url)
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
            create!(Note {
                body: "acme secret".to_owned(),
            })
            .await
            .unwrap();
        })
        .await
        .unwrap();

    // `run_as` leaves the tenant current in this task (the context is
    // task-local), so stop being acme before creating another tenant.
    tenancy.context().forget(&acme).await.unwrap();

    // "evil" is a tenant whose database URL is acme's file: rejected.
    let err = tenancy
        .tenants()
        .create("evil-url", "evil-url.example.com", &acme_url)
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("already used by tenant `acme-url`"),
        "a database URL naming another tenant's file must be rejected, got: {err}"
    );
    assert!(tenancy.tenants().find("evil-url").await.unwrap().is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

/// R-M1 (inverted): the id `..` can no longer be created, and even a
/// pre-validation `..` id is sanitized to `_` in storage paths.
#[laravel::test(app = create)]
async fn r_dotdot_tenant_id_escapes_storage(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let err = tenancy
        .tenants()
        .create("..", "dotdot.example.com", "sqlite::memory:")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("invalid tenant id"),
        "id `..` must be rejected at creation, got: {err}"
    );

    // Defence in depth for an id stored before validation existed:
    // the context is set directly, as if such a tenant were current.
    laravel::context::add(TENANT_CONTEXT_KEY, "..".to_owned());
    let storage = TenantStorage::new("local", "tenants");
    assert_eq!(storage.path("x.pdf"), "tenants/%2E%2E/x.pdf");
    laravel::context::forget(TENANT_CONTEXT_KEY);
}

/// R-M2 (inverted): a `:` in a tenant id can no longer be created, and
/// even a pre-validation `a:b` id cannot collide with tenant `a`'s
/// key `b:c` — the segments are escaped before they are joined.
#[laravel::test(app = create)]
async fn r_cache_colon_collision_across_tenants(app: Application) {
    use laravel::time::ToSpan;
    let tenancy = app.resolve::<Tenancy>().await;
    let err = tenancy
        .tenants()
        .create("a:b", "ab.example.com", "sqlite::memory:")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("invalid tenant id"),
        "id `a:b` must be rejected at creation, got: {err}"
    );

    // Defence in depth for ids stored before validation existed.
    let cache = TenantCache::new();
    laravel::context::add(TENANT_CONTEXT_KEY, "a:b".to_owned());
    cache.put("c", &"ab secret", 10.minutes()).await.unwrap();
    assert_eq!(cache.key("c"), "tenant:a%3Ab:c");
    laravel::context::forget(TENANT_CONTEXT_KEY);

    // Tenant `a` reading key `b:c` lands on a different stored key.
    laravel::context::add(TENANT_CONTEXT_KEY, "a".to_owned());
    assert_eq!(cache.key("b:c"), "tenant:a:b%3Ac");
    assert_eq!(
        cache.get::<String>("b:c").await.unwrap(),
        None,
        "tenant `a` must not read tenant `a:b`'s cached value"
    );
    laravel::context::forget(TENANT_CONTEXT_KEY);
}

/// R-M3 (inverted): central requests use the escaped key with no
/// prefix, so a central caller naming the literal prefixed key reads
/// nothing.
#[laravel::test(app = create)]
async fn r_central_crafted_key_reads_tenant_cache(app: Application) {
    use laravel::time::ToSpan;
    let tenancy = app.resolve::<Tenancy>().await;
    let tenant = tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    let cache = TenantCache::new();
    tenancy.context().initialize(&tenant).await.unwrap();
    cache
        .put("dashboard", &"acme report", 10.minutes())
        .await
        .unwrap();
    tenancy.context().forget(&tenant).await.unwrap();

    // No tenant current: the key is escaped, never the stored key.
    assert_eq!(
        cache.key("tenant:acme:dashboard"),
        "tenant%3Aacme%3Adashboard"
    );
    assert_eq!(
        cache.get::<String>("tenant:acme:dashboard").await.unwrap(),
        None,
        "a central caller must not read a tenant's cached value by naming its key"
    );
}

/// R-L1 (inverted): `TENANCY_CACHE_PREFIX` is honoured —
// `Tenancy::cache()` builds the cache with the configured prefix.
#[laravel::test(app = create)]
async fn r_cache_prefix_config_is_ignored(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let mut config = tenancy.config().clone();
    config.cache_prefix = "custom".to_owned();
    let tenancy = Tenancy::new(config);

    let tenant = tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();
    tenancy.context().initialize(&tenant).await.unwrap();

    let cache = tenancy.cache();
    assert_eq!(
        cache.key("dashboard"),
        "custom:acme:dashboard",
        "the configured cache prefix `custom` must reach the keys"
    );
    tenancy.context().forget(&tenant).await.unwrap();
}

/// R-M4 (inverted): `Tenancy::create` validates its arguments. Bad
/// ids are rejected, a SQLite file URL outside the database directory
/// is rejected, and a bare template name still passes through.
#[laravel::test(app = create)]
async fn r_create_accepts_any_id_domain_and_database(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;

    for bad in ["..", "", "a/b", "a:b", "ACME", "a b"] {
        let err = tenancy
            .tenants()
            .create(bad, "bad.example.com", "sqlite::memory:")
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("invalid tenant id"),
            "id `{bad}` must be rejected, got: {err}"
        );
    }

    // A SQLite file URL outside the default database directory is
    // rejected (the default is `storage/app/tenants`).
    let err = tenancy
        .tenants()
        .create(
            "outside",
            "outside.example.com",
            "sqlite:///tmp/acme-outside.db?mode=rwc",
        )
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("outside the tenant database directory"),
        "an outside-directory SQLite URL must be rejected, got: {err}"
    );

    // A bare template name (no `://`) passes through: the template is
    // app-controlled.
    tenancy
        .tenants()
        .create("bare", "bare.example.com", "not-a-url")
        .await
        .unwrap();
}

/// R-M5 (inverted): subdomain identification requires the host to end
/// with the configured base domain (`TENANCY_BASE_DOMAIN=example.com`
/// in this factory). Any other host runs as central.
#[laravel::test(app = create_subdomain)]
async fn r_subdomain_matches_any_host(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("/whoami")
        .header("Host", "acme.evil.com")
        .await
        .assert_ok()
        .assert_see("central");

    app.get("/whoami")
        .header("Host", "acme.localhost")
        .await
        .assert_ok()
        .assert_see("central");

    app.get("/whoami")
        .header("Host", "x.acme.example.com")
        .await
        .assert_ok()
        .assert_see("central");

    app.get("/whoami")
        .header("Host", "acme.example.com")
        .await
        .assert_ok()
        .assert_see("acme");
}

/// R-M6 (inverted): domain matching is case-insensitive and ignores a
/// trailing dot, so both variants identify the tenant instead of
/// falling through to central.
#[laravel::test(app = create)]
async fn r_domain_case_and_trailing_dot_fall_through_to_central(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("/whoami")
        .header("Host", "ACME.EXAMPLE.COM")
        .await
        .assert_ok()
        .assert_see("acme");

    app.get("/whoami")
        .header("Host", "acme.example.com.")
        .await
        .assert_ok()
        .assert_see("acme");
}

/// A host listed in `TENANCY_CENTRAL_DOMAINS` never resolves to a
/// tenant, even when a tenant domain would otherwise match it.
#[laravel::test(app = create_central_domains)]
async fn central_domains_skip_tenant_lookup(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("/whoami")
        .header("Host", "acme.example.com")
        .await
        .assert_ok()
        .assert_see("central");
}

/// R-M7 (inverted): `tenants:create` redacts the database URL in its
/// success message — the password never reaches stderr.
#[laravel::test(app = create)]
async fn r_create_command_prints_database_password(app: Application) {
    app.command(
        "tenants:create acme acme.example.com --database=postgres://bob:hunter2@db.internal:5432/app",
    )
    .await
    .assert_successful()
    .assert_error_output_contains("bob:***@db.internal")
    .assert_error_output_missing("hunter2");
}

/// R-L2 — DOCUMENTATION TEST, not inverted: raw `tokio::spawn`
/// inside `run_as` losing the tenant connection is framework
/// behaviour (the context is task-local), not a crate bug. The crate
/// documents it in `run_as`'s docs and points at
/// `laravel::task::spawn`. This test pins that behaviour: the raw
/// spawn still fails, and the framework spawner still works.
#[laravel::test(app = create)]
async fn r_raw_tokio_spawn_loses_tenant_connection(app: Application) {
    let dir = temp_dir();
    let tenancy = tenancy_in_dir(&app, &dir).await;
    let acme = tenancy
        .tenants()
        .create(
            "acme-spawn",
            "acme-spawn.example.com",
            &format!("sqlite://{}/acme.db?mode=rwc", dir.display()),
        )
        .await
        .unwrap();

    // The tenant DB has a notes table; central (sqlite::memory:) does not.
    tenancy
        .context()
        .run_as(&acme, async {
            laravel::db::default_connection()
                .unwrap()
                .query(CREATE_NOTES)
                .statement()
                .await
                .unwrap();
            create!(Note {
                body: "acme note".to_owned(),
            })
            .await
            .unwrap();
        })
        .await
        .unwrap();

    let spawned = tenancy
        .context()
        .run_as(&acme, async {
            // Raw tokio::spawn: the application context (and with it the
            // connection override) is not inherited, so the task cannot
            // even reach the database manager — it panics.
            tokio::spawn(async { Note::query().get().await.map(|notes| notes.len()) }).await
        })
        .await
        .unwrap();

    assert!(
        spawned.is_err(),
        "a raw spawned task could not use the tenant DB (it panicked or errored): {spawned:?}"
    );

    // Control: the framework's own task::spawn inherits the override.
    let inherited = tenancy
        .context()
        .run_as(&acme, async {
            laravel::task::spawn(async { Note::query().get().await.map(|notes| notes.len()) })
                .await
                .unwrap()
        })
        .await
        .unwrap();
    assert_eq!(
        inherited.unwrap(),
        1,
        "laravel::task::spawn should see the tenant's note"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 0.6.0 hostile pass: SQLite confinement must parse the URL the way
/// the framework does. `sqlite:/outside.db` (no `//`) and a
/// percent-encoded `../` both used to slip past the `sqlite://`
/// spelling check while the framework opened the outside file.
#[laravel::test(app = create)]
async fn r_sqlite_confinement_cannot_be_bypassed_by_url_spelling(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    for (id, url) in [
        ("single", "sqlite:/tmp/tenancy-outside-single.db?mode=rwc"),
        ("relative", "sqlite:../tenancy-outside-relative.db?mode=rwc"),
        (
            "encoded",
            "sqlite://storage/app/tenants/%2e%2e%2f%2e%2e%2f%2e%2e%2ftenancy-outside-encoded.db?mode=rwc",
        ),
        ("barefile", "sqlite:tenancy-outside-bare.db?mode=rwc"),
    ] {
        let err = tenancy
            .tenants()
            .create(id, &format!("{id}.example.com"), url)
            .await
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("outside the tenant database directory"),
            "`{url}` must be confined, got: {err}"
        );
    }
    // In-memory spellings still pass.
    tenancy
        .tenants()
        .create("mem", "mem.example.com", "sqlite::memory:")
        .await
        .unwrap();
}

/// 0.6.0 hostile pass: tenant code must not delete another tenant,
/// and deleting a tenant must not orphan its secondary domains.
#[laravel::test(app = create)]
async fn r_tenant_cannot_delete_another_tenant_and_domains_do_not_orphan(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let acme = tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();
    let beta = tenancy
        .tenants()
        .create("beta", "beta.example.com", "sqlite::memory:")
        .await
        .unwrap();
    tenancy.domains().add("beta", "beta.io").await.unwrap();

    // Inside acme's context, deleting beta is refused.
    tenancy.context().initialize(&acme).await.unwrap();
    let err = tenancy.tenants().delete(&beta).await.unwrap_err();
    assert!(
        err.to_string().contains("while tenant `acme` is current"),
        "delete from a tenant context must be refused, got: {err}"
    );
    tenancy.context().forget(&acme).await.unwrap();
    assert!(tenancy.tenants().find("beta").await.unwrap().is_some());

    // Central delete removes the secondary domains with the tenant,
    // so the domain is free for another tenant afterwards.
    tenancy.tenants().delete(&beta).await.unwrap();
    assert!(tenancy.domains().list("beta").await.unwrap().is_empty());
    assert!(tenancy
        .domains()
        .find_tenant("beta.io")
        .await
        .unwrap()
        .is_none());
    tenancy.domains().add("acme", "beta.io").await.unwrap();
}

/// 0.6.0 hostile pass: creating a tenant whose legacy domain is
/// another tenant's secondary domain must not hijack identification,
/// and unmatchable domains are rejected at create and at add.
#[laravel::test(app = create)]
async fn r_create_cannot_hijack_a_secondary_domain(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();
    tenancy.domains().add("acme", "acme.io").await.unwrap();

    let err = tenancy
        .tenants()
        .create("evil", "ACME.IO.", "sqlite::memory:")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("already a secondary domain"),
        "legacy-domain hijack must be refused, got: {err}"
    );
    assert_eq!(
        tenancy
            .domains()
            .find_tenant("acme.io")
            .await
            .unwrap()
            .unwrap()
            .id,
        "acme"
    );

    for bad in [
        "",
        "https://x.example.com",
        "x.example.com:8080",
        "*.example.com",
        "a b.example.com",
        "x.example.com/path",
        "-",
        "-bad.example.com",
        "bad-.example.com",
    ] {
        let err = tenancy
            .tenants()
            .create("bad", bad, "sqlite::memory:")
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("invalid domain"),
            "domain `{bad}` must be rejected, got: {err}"
        );
        assert!(tenancy.domains().add("acme", bad).await.is_err());
    }
}

/// Finisher hostile pass: confinement must resolve symlinks and treat
/// `#` as part of the file name, the way the framework's SQLite URL
/// parser does. A symlink inside the database directory pointing
/// outside it, and `dir/a.db#/../../other.db`, both named outside
/// files while passing the lexical check.
#[laravel::test(app = create)]
async fn r_sqlite_confinement_resolves_symlinks_and_hash(app: Application) {
    let dir = temp_dir();
    let tenancy = tenancy_in_dir(&app, &dir).await;

    // `#` is part of the file name for the framework parser, so this
    // path escapes `dir` through the `..` segments after the `#`.
    let hash_url = format!(
        "sqlite://{}/a.db#/../../tenancy-hash-escape.db?mode=rwc",
        dir.display()
    );
    let err = tenancy
        .tenants()
        .create("hashy", "hashy.example.com", &hash_url)
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("outside the tenant database directory"),
        "`{hash_url}` must be confined, got: {err}"
    );

    // A symlink inside the directory pointing at a file outside it.
    #[cfg(unix)]
    {
        let outside =
            std::env::temp_dir().join(format!("tenancy-outside-{}.db", std::process::id()));
        std::fs::write(&outside, b"").unwrap();
        let link = dir.join("link.db");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let link_url = format!("sqlite://{}?mode=rwc", link.display());
        let err = tenancy
            .tenants()
            .create("linky", "linky.example.com", &link_url)
            .await
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("outside the tenant database directory"),
            "symlink `{link_url}` must be confined, got: {err}"
        );
        let _ = std::fs::remove_file(&outside);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[laravel::test(app = create)]
async fn reserved_cache_index_key_cannot_be_overwritten(app: Application) {
    // SECURITY PoC: put("__keys", ...) overwrote the flush index, so a
    // later flush could be aimed at chosen keys / lose track of real ones.
    use laravel::time::ToSpan;
    let _tenancy = app.resolve::<Tenancy>().await;
    let cache = TenantCache::new();
    assert!(cache.put("__keys", &"victim", 10.minutes()).await.is_err());
    assert!(cache.get::<String>("__keys").await.is_err());
    assert!(cache.forget("__keys").await.is_err());
}

#[laravel::test(app = create)]
async fn tenant_connection_cannot_shadow_the_central_connection(app: Application) {
    // SECURITY PoC: connection_prefix + tenant id naming the central
    // connection registered the tenant DB over central.
    let tenancy = app.resolve::<Tenancy>().await;
    let tenant = tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();
    tenancy.set_central_connection_name(tenancy.databases().connection_name(&tenant));
    assert!(tenancy.context().initialize(&tenant).await.is_err());
    assert_eq!(TenantContext::current_id(), None);
}
