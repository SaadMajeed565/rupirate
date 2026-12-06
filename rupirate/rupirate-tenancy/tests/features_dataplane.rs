//! Data-plane feature tests for the fully-featured build: tenant
//! lifecycle events (gap 7), the tenant key-value store (gap 8),
//! cache flush (gap 9), Redis key prefixing (gap 10), tenant
//! sessions (gap 11), UUID ids (gap 12), and tenant queue dispatch
//! (gap 15).
//!
//! The harness pattern (ENV_LOCK + factories) is copied from
//! tests/package.rs; the committed factory is copied from
//! tests/redteam.rs. The store tests use the committed factory
//! because `refresh_database` wraps every connection in a
//! never-committed transaction, which would hide the store's writes
//! from its own reads on a second pooled connection.

use std::collections::HashSet;

use laravel::queue::Queueable;
use laravel::session::Session;
use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_tenancy::events::{TenantCreated, TenantDeleted, TenantMigrated};
use rupirate_tenancy::session::TenantSession;
use rupirate_tenancy::store::TenantStore;
use rupirate_tenancy::{
    validate_tenant_id, IdentifyTenant, Tenancy, TenancyServiceProvider, TenantCache,
};

/// Serializes application creation: the factories set process-wide
/// environment variables (`TENANCY_IDENTIFICATION`) that the provider
/// reads while the app is built, and tests in this binary run on
/// parallel threads.
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_env() -> std::sync::MutexGuard<'static, ()> {
    ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner())
}

/// Minimal test application: testing env + the tenancy provider + a
/// tenant-identified `/whoami` route and the session probe routes.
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
                    route.get("/session-probe", session_probe);
                    route.get("/session-store", session_store);
                    route.get("/session-get", session_get);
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
                    route.get("/session-probe", session_probe);
                    route.get("/session-store", session_store);
                    route.get("/session-get", session_get);
                });
            });
        })
        .create()
}

/// Like `create` but WITHOUT `refresh_database()`, so the tenant
/// store's writes commit normally and are visible to later reads on
/// the tenant connection. The central `tenants` table must be created
/// by hand (see `CREATE_TENANTS`).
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

/// Reports the current tenant id (or `central`) for the request.
async fn whoami() -> String {
    Tenancy::current_id().unwrap_or_else(|| "central".to_owned())
}

/// Exercises `TenantSession` put/get/has/forget in one request and
/// reports the stored key and each step's result.
async fn session_probe(session: Session) -> String {
    let scoped = TenantSession::from_session(session);
    scoped.put("cart", "acme cart");
    let after_put = scoped.has("cart");
    let got: Option<String> = scoped.get("cart");
    scoped.forget("cart");
    let after_forget = scoped.has("cart");
    format!(
        "key={} put_has={after_put} got={} forget_has={after_forget}",
        scoped.key("cart"),
        got.unwrap_or_default()
    )
}

/// Stores one value under `cart` and reports the stored key, so the
/// test can assert where the value landed in the session.
async fn session_store(session: Session) -> String {
    let scoped = TenantSession::from_session(session);
    let who = Tenancy::current_id().unwrap_or_else(|| "central".to_owned());
    scoped.put("cart", format!("{who} cart"));
    format!("{}={who} cart", scoped.key("cart"))
}

/// Reads `cart` through the tenant scope, for seeded-session tests.
async fn session_get(session: Session) -> String {
    let scoped = TenantSession::from_session(session);
    scoped
        .get::<String>("cart")
        .unwrap_or_else(|| "missing".to_owned())
}

fn temp_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rupirate-tenancy-dataplane-{}-{}",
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

// --- Gap 7: tenant lifecycle events -------------------------------------

/// The three events dispatch and carry the tenant they name. The
/// dispatch itself is what this test proves — the service wiring
/// (create/delete/migrate firing them) lives in `tenancy.rs` and
/// `commands.rs`, outside this worker's files.
#[laravel::test(app = create)]
async fn lifecycle_events_dispatch_and_carry_the_tenant(app: Application) {
    use laravel::event;

    let tenancy = app.resolve::<Tenancy>().await;
    let tenant = tenancy
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    let events = event::fake();
    laravel::event::dispatch(TenantCreated {
        tenant: tenant.clone(),
    })
    .await
    .unwrap();
    laravel::event::dispatch(TenantDeleted {
        tenant: tenant.clone(),
    })
    .await
    .unwrap();
    laravel::event::dispatch(TenantMigrated {
        tenant: tenant.clone(),
    })
    .await
    .unwrap();

    events.assert_dispatched_where::<TenantCreated>(|event| event.tenant.id == "acme");
    events.assert_dispatched_where::<TenantDeleted>(|event| {
        event.tenant.domain == "acme.example.com"
    });
    events.assert_dispatched_where::<TenantMigrated>(|event| {
        event.tenant.database == "sqlite::memory:"
    });
}

/// Dispatching with no listeners registered succeeds: applications
/// that do not listen for tenant events pay nothing.
#[laravel::test(app = create)]
async fn lifecycle_events_dispatch_with_no_listeners(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let tenant = tenancy
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    laravel::event::dispatch(TenantCreated { tenant })
        .await
        .unwrap();
}

// --- Gap 8: tenant key-value store --------------------------------------

/// The store round-trips values on a tenant's own database, isolates
/// tenants from each other, and reports missing keys.
#[laravel::test(app = create_committed)]
async fn store_round_trips_and_isolates_tenants(app: Application) {
    laravel::db::default_connection()
        .unwrap()
        .query(CREATE_TENANTS)
        .statement()
        .await
        .unwrap();
    let dir = temp_dir();
    let tenancy = tenancy_in_dir(&app, &dir).await;
    let acme = tenancy
        .create(
            "acme",
            "acme.example.com",
            &format!("sqlite://{}/acme.db?mode=rwc", dir.display()),
        )
        .await
        .unwrap();
    let beta = tenancy
        .create(
            "beta",
            "beta.example.com",
            &format!("sqlite://{}/beta.db?mode=rwc", dir.display()),
        )
        .await
        .unwrap();

    let store = TenantStore::new(&tenancy);

    tenancy
        .run_as(&acme, async {
            assert_eq!(store.get("theme").await.unwrap(), None);
            assert!(!store.has("theme").await.unwrap());
            store.put("theme", "dark").await.unwrap();
            assert_eq!(store.get("theme").await.unwrap(), Some("dark".to_owned()));
            assert!(store.has("theme").await.unwrap());
            // A second put replaces the value.
            store.put("theme", "light").await.unwrap();
            assert_eq!(store.get("theme").await.unwrap(), Some("light".to_owned()));
            store.forget("theme").await.unwrap();
            assert_eq!(store.get("theme").await.unwrap(), None);
            assert!(!store.has("theme").await.unwrap());
            // Forgetting a missing key is a no-op.
            store.forget("theme").await.unwrap();
            store.put("shared", "acme value").await.unwrap();
        })
        .await
        .unwrap();
    tenancy.forget(&acme).await.unwrap();

    tenancy
        .run_as(&beta, async {
            assert_eq!(
                store.get("shared").await.unwrap(),
                None,
                "beta must not see acme's stored value"
            );
            store.put("shared", "beta value").await.unwrap();
            assert_eq!(
                store.get("shared").await.unwrap(),
                Some("beta value".to_owned())
            );
        })
        .await
        .unwrap();
    tenancy.forget(&beta).await.unwrap();

    // acme's value is unchanged by beta's work.
    tenancy
        .run_as(&acme, async {
            assert_eq!(
                store.get("shared").await.unwrap(),
                Some("acme value".to_owned())
            );
        })
        .await
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

/// With no tenant current the store errors — unlike cache and storage,
/// it has no central fallback, because a store with no tenant has no
/// database.
#[laravel::test(app = create_committed)]
async fn store_errors_without_a_current_tenant(app: Application) {
    laravel::db::default_connection()
        .unwrap()
        .query(CREATE_TENANTS)
        .statement()
        .await
        .unwrap();
    let dir = temp_dir();
    let tenancy = tenancy_in_dir(&app, &dir).await;
    let store = TenantStore::new(&tenancy);

    for result in [
        store.get("theme").await.map(|_| ()),
        store.put("theme", "dark").await,
        store.forget("theme").await,
        store.has("theme").await.map(|_| ()),
    ] {
        let err = result.unwrap_err();
        assert!(
            err.to_string().contains("no tenant is current"),
            "expected the no-tenant error, got: {err}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

// --- Gap 9: cache flush --------------------------------------------------

/// `flush` removes only the current tenant's keys: the other
/// tenant's keys and the central keys survive. The index itself is
/// checked at the stored-key level.
#[laravel::test(app = create)]
async fn cache_flush_removes_only_the_current_tenants_keys(app: Application) {
    use laravel::time::ToSpan;

    let tenancy = app.resolve::<Tenancy>().await;
    let acme = tenancy
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();
    let beta = tenancy
        .create("beta", "beta.example.com", "sqlite::memory:")
        .await
        .unwrap();

    let cache = TenantCache::new();

    // A central key, written with no tenant current.
    cache
        .put("central-key", &"central", 10.minutes())
        .await
        .unwrap();

    tenancy.initialize(&acme).await.unwrap();
    cache.put("a", &"acme a", 10.minutes()).await.unwrap();
    cache.put("b", &"acme b", 10.minutes()).await.unwrap();
    assert_eq!(
        laravel::cache::get::<String>("tenant:acme:__keys")
            .await
            .unwrap(),
        Some("a:b".to_owned()),
        "the index lists the tenant's keys in put order"
    );

    // `forget` drops the key from the index as well as the store.
    cache.forget("a").await.unwrap();
    assert_eq!(
        laravel::cache::get::<String>("tenant:acme:__keys")
            .await
            .unwrap(),
        Some("b".to_owned())
    );
    cache.put("a", &"acme a again", 10.minutes()).await.unwrap();

    tenancy.initialize(&beta).await.unwrap();
    cache.put("a", &"beta a", 10.minutes()).await.unwrap();

    tenancy.initialize(&acme).await.unwrap();
    cache.flush().await.unwrap();
    assert_eq!(cache.get::<String>("a").await.unwrap(), None);
    assert_eq!(cache.get::<String>("b").await.unwrap(), None);
    assert!(
        laravel::cache::get::<String>("tenant:acme:__keys")
            .await
            .unwrap()
            .is_none(),
        "flush clears the index"
    );

    // Beta's key and the central key survive acme's flush.
    tenancy.initialize(&beta).await.unwrap();
    assert_eq!(
        cache.get::<String>("a").await.unwrap(),
        Some("beta a".to_owned())
    );
    tenancy.forget(&beta).await.unwrap();
    assert_eq!(
        cache.get::<String>("central-key").await.unwrap(),
        Some("central".to_owned())
    );
}

/// With no tenant current, `flush` clears the central keys.
#[laravel::test(app = create)]
async fn cache_flush_clears_central_keys(_app: Application) {
    use laravel::time::ToSpan;

    let cache = TenantCache::new();
    cache.put("c1", &"one", 10.minutes()).await.unwrap();
    cache.put("c2", &"two", 10.minutes()).await.unwrap();
    cache.flush().await.unwrap();
    assert_eq!(cache.get::<String>("c1").await.unwrap(), None);
    assert_eq!(cache.get::<String>("c2").await.unwrap(), None);
}

// --- Gap 10: Redis key prefixing ----------------------------------------

/// `redis_key` prefixes per tenant and escapes segments, and returns
/// the escaped key unchanged for central requests. Verified at the
/// key-string level only: no live Redis exists on this VM.
#[laravel::test(app = create)]
async fn redis_key_prefixes_per_tenant(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let tenant = tenancy
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    assert_eq!(Tenancy::redis_key("jobs:1"), "jobs%3A1");
    assert_eq!(Tenancy::redis_key("100%"), "100%25");

    tenancy.initialize(&tenant).await.unwrap();
    assert_eq!(Tenancy::redis_key("jobs:1"), "tenant:acme:jobs%3A1");
    assert_eq!(Tenancy::redis_key("100%"), "tenant:acme:100%25");
    // The Redis key matches the cache key for the same tenant and key.
    assert_eq!(
        Tenancy::redis_key("dashboard"),
        TenantCache::new().key("dashboard")
    );

    tenancy.forget(&tenant).await.unwrap();
    assert_eq!(Tenancy::redis_key("jobs:1"), "jobs%3A1");
}

// --- Gap 11: tenant sessions --------------------------------------------

/// Session keys are scoped per tenant: the tenant's value lands under
/// `tenant:{id}:{key}`, the central value under the bare key, and
/// neither request sees the other's value.
#[laravel::test(app = create_header)]
async fn session_keys_are_scoped_per_tenant(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("/session-store")
        .header("X-Tenant", "acme")
        .await
        .assert_ok()
        .assert_see("tenant:acme:cart=acme cart")
        .assert_session_has("tenant:acme:cart", "acme cart")
        .assert_session_missing("cart");

    app.get("/session-store")
        .await
        .assert_ok()
        .assert_see("cart=central cart")
        .assert_session_has("cart", "central cart")
        .assert_session_missing("tenant:acme:cart");
}

/// The probe exercises put/get/has/forget through the tenant scope
/// in one request, for both a tenant and a central request.
#[laravel::test(app = create_header)]
async fn session_probe_round_trip(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("/session-probe")
        .header("X-Tenant", "acme")
        .await
        .assert_ok()
        .assert_see("key=tenant:acme:cart put_has=true got=acme cart forget_has=false");

    app.get("/session-probe")
        .await
        .assert_ok()
        .assert_see("key=cart put_has=true got=acme cart forget_has=false");
}

/// A seeded session value under the tenant key reads back through the
/// tenant scope, and a central seeded value reads back centrally.
#[laravel::test(app = create_header)]
async fn session_get_reads_seeded_values(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    let mut seeded = std::collections::HashMap::new();
    seeded.insert("tenant:acme:cart", "seeded");
    app.get("/session-get")
        .header("X-Tenant", "acme")
        .with_session(seeded)
        .await
        .assert_ok()
        .assert_see("seeded");

    let mut central_seeded = std::collections::HashMap::new();
    central_seeded.insert("cart", "central seeded");
    app.get("/session-get")
        .with_session(central_seeded)
        .await
        .assert_ok()
        .assert_see("central seeded");
}

// --- Gap 12: UUID id generator ------------------------------------------

/// Generated ids pass the slug validation, are unique, and work as
/// real tenant ids end to end.
#[laravel::test(app = create)]
async fn generated_ids_pass_validation_and_are_unique(app: Application) {
    let mut seen = HashSet::new();
    for _ in 0..100 {
        let id = Tenancy::generate_id();
        assert_eq!(id.len(), 36, "a UUID v4 is 36 characters: {id}");
        assert!(
            id.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
            "a UUID v4 is lowercase hex and hyphens only: {id}"
        );
        validate_tenant_id(&id)
            .unwrap_or_else(|error| panic!("generated id `{id}` failed validation: {error}"));
        assert!(seen.insert(id), "generated ids must be unique");
    }

    // A generated id works as a tenant id in the real create path.
    let tenancy = app.resolve::<Tenancy>().await;
    let id = Tenancy::generate_id();
    let tenant = tenancy
        .create(&id, "uuid.example.com", "sqlite::memory:")
        .await
        .unwrap();
    assert_eq!(tenancy.find(&id).await.unwrap().unwrap().id, tenant.id);
}

// --- Gap 15: automatic tenant queue dispatch ----------------------------

/// A probe job for the dispatch tests.
#[derive(Clone, Debug, Queueable)]
pub struct ProbeJob {
    pub n: i64,
}

#[laravel::queue::job]
impl ProbeJob {
    async fn handle(self) {}
}

/// A job dispatched while a tenant is current lands on that tenant's
/// queue.
#[laravel::test(app = create)]
async fn dispatch_targets_the_current_tenants_queue(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    let tenant = tenancy
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    let queue = laravel::queue::fake();
    tenancy.initialize(&tenant).await.unwrap();
    tenancy.dispatch(ProbeJob { n: 1 }).await.unwrap();
    queue.assert_pushed_where::<ProbeJob>(|pushed| {
        pushed.queue() == "tenant-acme" && pushed.job().n == 1
    });
    tenancy.forget(&tenant).await.unwrap();
}

/// A job dispatched with no tenant current lands on the application's
/// default queue.
#[laravel::test(app = create)]
async fn dispatch_without_a_tenant_uses_the_default_queue(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;

    let queue = laravel::queue::fake();
    tenancy.dispatch(ProbeJob { n: 2 }).await.unwrap();
    queue.assert_pushed_where::<ProbeJob>(|pushed| {
        pushed.queue() == "default" && pushed.job().n == 2
    });
}
