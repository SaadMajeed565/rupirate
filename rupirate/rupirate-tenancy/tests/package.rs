use laravel::model::{create, model};
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::time::Timestamp;
use laravel::Application;
use rupirate_tenancy::TenantContext;
use rupirate_tenancy::{
    IdentifyTenant, Tenancy, TenancyServiceProvider, TenantCache, TenantStorage,
};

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

/// Minimal test application: testing env + the tenancy provider + a
/// tenant-identified `/whoami` route.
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

/// Same app, but tenants are identified by the `X-Tenant` header.
fn create_header() -> Application {
    let _guard = lock_env();
    std::env::set_var("TENANCY_IDENTIFICATION", "header");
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

/// Reports the current tenant id (or `central`) for the request.
async fn whoami() -> String {
    TenantContext::current_id().unwrap_or_else(|| "central".to_owned())
}

/// A model that lives in a tenant's database, for isolation tests.
#[model]
pub struct Note {
    #[key]
    pub id: i64,
    pub body: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[laravel::test(app = create)]
async fn tenant_create_and_lookup(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let tenant = tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    assert_eq!(tenant.id, "acme");
    assert_eq!(tenant.domain, "acme.example.com");

    assert_eq!(
        tenancy
            .tenants()
            .find("acme")
            .await
            .unwrap()
            .unwrap()
            .domain,
        "acme.example.com"
    );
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
    assert!(tenancy.tenants().find("missing").await.unwrap().is_none());
    assert_eq!(tenancy.tenants().all().await.unwrap().len(), 1);

    assert_eq!(tenancy.databases().connection_name(&tenant), "tenant_acme");
    assert_eq!(tenancy.queue().name(&tenant), "tenant-acme");
    assert_eq!(
        tenancy.databases().url(&tenant),
        "sqlite::memory:",
        "a full URL is used as-is"
    );
}

#[laravel::test(app = create)]
async fn database_url_template_builds_url_from_name(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let mut config = tenancy.config().clone();
    config.database_url_template = "sqlite:///data/{tenant}.db".to_owned();
    let tenancy = Tenancy::new(config);

    let tenant = tenancy
        .tenants()
        .create("acme", "acme.example.com", "acme")
        .await
        .unwrap();
    assert_eq!(
        tenancy.databases().url(&tenant),
        "sqlite:///data/acme.db",
        "the template's placeholder is replaced by the tenant id"
    );
}

#[laravel::test(app = create)]
async fn run_as_isolates_tenant_databases(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let dir = std::env::temp_dir().join(format!(
        "rupirate-tenancy-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // The tenant files live under the configured database directory.
    let mut config = tenancy.config().clone();
    config.database_directory = dir.display().to_string();
    let tenancy = Tenancy::new(config);

    let acme = tenancy
        .tenants()
        .create(
            "acme",
            "acme.example.com",
            &format!("sqlite://{}/acme.db?mode=rwc", dir.display()),
        )
        .await
        .unwrap();
    let beta = tenancy
        .tenants()
        .create(
            "beta",
            "beta.example.com",
            &format!("sqlite://{}/beta.db?mode=rwc", dir.display()),
        )
        .await
        .unwrap();

    let create_notes = "CREATE TABLE notes (id INTEGER PRIMARY KEY AUTOINCREMENT, body TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)";

    tenancy
        .context()
        .run_as(&acme, async {
            laravel::db::default_connection()
                .unwrap()
                .query(create_notes)
                .statement()
                .await
                .unwrap();
            create!(Note {
                body: "acme note".to_owned(),
            })
            .await
            .unwrap();
            let notes = Note::query().get().await.unwrap();
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0].body, "acme note");
        })
        .await
        .unwrap();

    tenancy
        .context()
        .run_as(&beta, async {
            laravel::db::default_connection()
                .unwrap()
                .query(create_notes)
                .statement()
                .await
                .unwrap();
            let notes = Note::query().get().await.unwrap();
            assert!(notes.is_empty(), "beta sees none of acme's notes");
            create!(Note {
                body: "beta note".to_owned(),
            })
            .await
            .unwrap();
            assert_eq!(Note::query().get().await.unwrap().len(), 1);
        })
        .await
        .unwrap();

    // acme's database is unchanged by beta's work.
    tenancy
        .context()
        .run_as(&acme, async {
            let notes = Note::query().get().await.unwrap();
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0].body, "acme note");
        })
        .await
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

#[laravel::test(app = create_header)]
async fn middleware_identifies_tenant_by_header(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("/whoami")
        .header("X-Tenant", "acme")
        .await
        .assert_ok()
        .assert_see("acme");

    app.get("/whoami").await.assert_ok().assert_see("central");

    app.get("/whoami")
        .header("X-Tenant", "missing")
        .await
        .assert_not_found();
}

#[laravel::test(app = create)]
async fn cache_keys_are_scoped_per_tenant(app: Application) {
    use laravel::time::ToSpan;

    let tenancy = app.resolve::<Tenancy>().await;
    let tenant = tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    let cache = TenantCache::new();
    assert_eq!(cache.key("dashboard"), "dashboard", "no tenant: no prefix");

    tenancy.context().initialize(&tenant).await.unwrap();
    assert_eq!(cache.key("dashboard"), "tenant:acme:dashboard");

    cache
        .put("dashboard", &"acme report", 10.minutes())
        .await
        .unwrap();
    assert_eq!(
        cache.get::<String>("dashboard").await.unwrap(),
        Some("acme report".to_owned())
    );
    assert!(
        laravel::cache::get::<String>("dashboard")
            .await
            .unwrap()
            .is_none(),
        "the unprefixed key holds nothing"
    );
    assert_eq!(
        laravel::cache::get::<String>("tenant:acme:dashboard")
            .await
            .unwrap(),
        Some("acme report".to_owned())
    );

    tenancy.context().forget(&tenant).await.unwrap();
    assert_eq!(cache.key("dashboard"), "dashboard");
}

#[laravel::test(app = create)]
async fn storage_paths_are_scoped_per_tenant(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let tenant = tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    let storage = TenantStorage::new("local", "tenants");
    assert_eq!(storage.path("invoices/1.pdf"), "invoices/1.pdf");

    tenancy.context().initialize(&tenant).await.unwrap();
    assert_eq!(
        storage.path("invoices/1.pdf"),
        "tenants/acme/invoices/1.pdf"
    );
    assert_eq!(
        storage.path("/leading/slash.txt"),
        "tenants/acme/leading/slash.txt"
    );
    assert_eq!(
        storage.path("../../outside.txt"),
        "tenants/acme/outside.txt"
    );
    // DROP semantics: `..` components are dropped, the remaining
    // segments stay in order under the tenant.
    assert_eq!(
        storage.path("invoices/../../../outside.txt"),
        "tenants/acme/invoices/outside.txt"
    );
    assert_eq!(storage.path("../"), "tenants/acme");

    tenancy.context().forget(&tenant).await.unwrap();
    assert_eq!(storage.path("invoices/1.pdf"), "invoices/1.pdf");
}

#[laravel::test(app = create)]
async fn commands_create_list_and_dry_run_migrate(app: Application) {
    app.command("tenants:create acme acme.example.com --database=sqlite::memory:")
        .await
        .assert_successful()
        .assert_error_output_contains("Tenant `acme` created");

    app.command("tenants:list")
        .await
        .assert_successful()
        .assert_output_contains("acme")
        .assert_output_contains("acme.example.com");

    app.command("tenants:migrate --dry-run")
        .await
        .assert_successful()
        .assert_output_contains("migrate --database=tenant_acme --force");
}

fn temp_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rupirate-tenancy-package-{}-{}",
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

/// Central lookups use the connection captured at boot, so they work
/// inside `run_as` instead of querying the tenant's database.
#[laravel::test(app = create)]
async fn central_lookups_work_inside_run_as(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let dir = temp_dir();
    let mut config = tenancy.config().clone();
    config.database_directory = dir.display().to_string();
    let tenancy = Tenancy::new(config);
    let acme = tenancy
        .tenants()
        .create(
            "acme",
            "acme.example.com",
            &format!("sqlite://{}/acme.db?mode=rwc", dir.display()),
        )
        .await
        .unwrap();

    let (found, current, all) = tenancy
        .context()
        .run_as(&acme, async {
            (
                tenancy.tenants().find("acme").await.unwrap(),
                tenancy.context().current().await.unwrap(),
                tenancy.tenants().all().await.unwrap(),
            )
        })
        .await
        .unwrap();
    assert_eq!(found.unwrap().id, "acme");
    assert_eq!(current.unwrap().id, "acme");
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].id, "acme");

    let _ = std::fs::remove_dir_all(&dir);
}

/// Creating a tenant while a tenant is current is refused, so the row
/// can never land in a tenant's database.
#[laravel::test(app = create)]
async fn create_inside_run_as_is_refused(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let dir = temp_dir();
    let mut config = tenancy.config().clone();
    config.database_directory = dir.display().to_string();
    let tenancy = Tenancy::new(config);
    let acme = tenancy
        .tenants()
        .create(
            "acme",
            "acme.example.com",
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
    assert!(err.to_string().contains("cannot create a tenant"), "{err}");
    assert!(tenancy.tenants().find("beta").await.unwrap().is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

/// Even under an explicit connection override (no tenant context), a
/// create still lands on the central connection.
#[laravel::test(app = create)]
async fn create_targets_central_under_connection_override(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let dir = temp_dir();
    let mut config = tenancy.config().clone();
    config.database_directory = dir.display().to_string();
    let tenancy = Tenancy::new(config);
    let acme = tenancy
        .tenants()
        .create(
            "acme",
            "acme.example.com",
            &format!("sqlite://{}/acme.db?mode=rwc", dir.display()),
        )
        .await
        .unwrap();

    let name = tenancy.databases().connection_name(&acme);
    let beta = laravel::db::using_connection(name, async {
        tenancy
            .tenants()
            .create("beta", "beta.example.com", "sqlite::memory:")
            .await
    })
    .await
    .unwrap();
    assert_eq!(beta.id, "beta");
    assert_eq!(
        tenancy.tenants().find("beta").await.unwrap().unwrap().id,
        "beta",
        "beta must be on central despite the override"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Tenant ids must be lowercase slugs; every other shape is rejected.
#[laravel::test(app = create)]
async fn create_validates_tenant_ids(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let long_id = "a".repeat(65);
    let bad_ids: Vec<&str> = vec![
        "",
        ".",
        "..",
        "a/b",
        "a\\b",
        "a:b",
        "ACME",
        "Acme",
        "a b",
        "-acme",
        "_acme",
        long_id.as_str(),
    ];
    for bad in bad_ids {
        let err = tenancy
            .tenants()
            .create(bad, "bad.example.com", "sqlite::memory:")
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("invalid tenant id"),
            "id `{bad}` should be rejected, got: {err}"
        );
    }
    assert!(
        tenancy.tenants().find("acme").await.unwrap().is_none(),
        "no rejected id was stored"
    );

    // A slug with digits, `-`, and `_` is accepted.
    let tenant = tenancy
        .tenants()
        .create("acme-1_x", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();
    assert_eq!(tenant.id, "acme-1_x");
}

/// SQLite database URLs are confined to the configured directory and
/// may never name another tenant's file; the explicit flag allows an
/// outside-directory file (but never another tenant's).
#[laravel::test(app = create)]
async fn create_confines_sqlite_database_urls(app: Application) {
    use rupirate_tenancy::CreateOptions;

    let tenancy = app.resolve::<Tenancy>().await;
    let dir = temp_dir();
    let outside = temp_dir();
    let mut config = tenancy.config().clone();
    config.database_directory = dir.display().to_string();
    let tenancy = Tenancy::new(config);

    let acme_url = format!("sqlite://{}/acme.db?mode=rwc", dir.display());
    tenancy
        .tenants()
        .create("acme", "acme.example.com", &acme_url)
        .await
        .unwrap();

    // Another tenant may not point at acme's file, with or without
    // the flag (the same-file check is not bypassed).
    for options in [
        CreateOptions::default(),
        CreateOptions {
            allow_outside_directory: true,
        },
    ] {
        let err = tenancy
            .tenants()
            .create_with_options("evil", "evil.example.com", &acme_url, options)
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("already used by tenant `acme`"),
            "same-file create should be rejected, got: {err}"
        );
    }

    // A file outside the directory is rejected by default ...
    let outside_url = format!("sqlite://{}/other.db?mode=rwc", outside.display());
    let err = tenancy
        .tenants()
        .create("other", "other.example.com", &outside_url)
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("outside the tenant database directory"),
        "outside-directory create should be rejected, got: {err}"
    );

    // ... but allowed explicitly.
    let tenant = tenancy
        .tenants()
        .create_with_options(
            "other",
            "other.example.com",
            &outside_url,
            CreateOptions {
                allow_outside_directory: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(tenant.id, "other");

    // Bare template names and in-memory databases still pass through.
    tenancy
        .tenants()
        .create("bare", "bare.example.com", "bare")
        .await
        .unwrap();
    tenancy
        .tenants()
        .create("mem", "mem.example.com", "sqlite::memory:")
        .await
        .unwrap();
    // So do non-SQLite URLs.
    tenancy
        .tenants()
        .create(
            "pg",
            "pg.example.com",
            "postgres://user:pass@localhost:5432/pg",
        )
        .await
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&outside);
}

/// Domains are normalized at creation and at lookup: case and a
/// trailing dot do not matter.
#[laravel::test(app = create)]
async fn domains_are_normalized_at_create_and_lookup(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let tenant = tenancy
        .tenants()
        .create("acme", "ACME.EXAMPLE.COM.", "sqlite::memory:")
        .await
        .unwrap();
    assert_eq!(tenant.domain, "acme.example.com");

    assert_eq!(
        tenancy
            .domains()
            .find_tenant("ACME.EXAMPLE.COM")
            .await
            .unwrap()
            .unwrap()
            .id,
        "acme"
    );
    assert_eq!(
        tenancy
            .domains()
            .find_tenant("acme.example.com.")
            .await
            .unwrap()
            .unwrap()
            .id,
        "acme"
    );
}

/// The configured cache prefix reaches the keys, and `:` / `%` in a
/// key or id are escaped so segments can never collide.
#[laravel::test(app = create)]
async fn cache_keys_escape_segments_and_use_configured_prefix(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let mut config = tenancy.config().clone();
    config.cache_prefix = "custom".to_owned();
    let tenancy = Tenancy::new(config);
    let tenant = tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    // `TenantCache::new` keeps the default prefix.
    assert_eq!(TenantCache::new().prefix(), "tenant");
    // `Tenancy::cache` uses the configured one.
    assert_eq!(tenancy.cache().prefix(), "custom");

    tenancy.context().initialize(&tenant).await.unwrap();
    let cache = tenancy.cache();
    assert_eq!(cache.key("dashboard"), "custom:acme:dashboard");
    assert_eq!(cache.key("a:b"), "custom:acme:a%3Ab");
    assert_eq!(cache.key("100%"), "custom:acme:100%25");

    tenancy.context().forget(&tenant).await.unwrap();
    assert_eq!(
        cache.key("tenant:acme:dashboard"),
        "tenant%3Aacme%3Adashboard",
        "a central caller must not reach a tenant's key by naming it"
    );
}

/// `run_as_current` re-enters the tenant for a job: it works while the
/// tenant exists, errors with no tenant current, and errors loudly —
/// never running as central — when the tenant no longer exists.
#[laravel::test(app = create)]
async fn run_as_current_reenters_tenant_for_jobs(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;

    let err = tenancy
        .context()
        .run_as_current(async { 1 })
        .await
        .unwrap_err();
    assert!(err.to_string().contains("no tenant is current"), "{err}");

    let dir = temp_dir();
    let mut config = tenancy.config().clone();
    config.database_directory = dir.display().to_string();
    let tenancy = Tenancy::new(config);
    let acme = tenancy
        .tenants()
        .create(
            "acme",
            "acme.example.com",
            &format!("sqlite://{}/acme.db?mode=rwc", dir.display()),
        )
        .await
        .unwrap();

    let create_notes = "CREATE TABLE notes (id INTEGER PRIMARY KEY AUTOINCREMENT, body TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)";
    tenancy
        .context()
        .run_as(&acme, async {
            laravel::db::default_connection()
                .unwrap()
                .query(create_notes)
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

    // A job: the context carries the id, no connection override yet.
    tenancy.context().initialize(&acme).await.unwrap();
    let bodies = tenancy
        .context()
        .run_as_current(async {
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
    assert_eq!(bodies, vec!["acme note"]);
    tenancy.context().forget(&acme).await.unwrap();

    // The tenant is deleted: the job must error, never run as central.
    let gone = tenancy
        .tenants()
        .create("gone", "gone.example.com", "sqlite::memory:")
        .await
        .unwrap();
    tenancy.context().initialize(&gone).await.unwrap();
    gone.delete().await.unwrap();
    let err = tenancy
        .context()
        .run_as_current(async { 1 })
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("no longer exists"),
        "a deleted tenant's job should error loudly, got: {err}"
    );
    laravel::context::forget(rupirate_tenancy::TENANT_CONTEXT_KEY);

    let _ = std::fs::remove_dir_all(&dir);
}
