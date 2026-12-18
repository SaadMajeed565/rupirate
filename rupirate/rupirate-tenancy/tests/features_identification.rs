use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_tenancy::middleware::{tenant_group, IdentifyTenant, RequireTenant};
use rupirate_tenancy::{Tenancy, TenancyServiceProvider, TenantContext};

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

/// Set one tenancy variable, or remove it when the value is empty so
/// the config default applies.
fn set_or_remove(name: &str, value: &str) {
    if value.is_empty() {
        std::env::remove_var(name);
    } else {
        std::env::set_var(name, value);
    }
}

/// Set every variable the tenancy config reads.
fn set_tenancy_env(
    identification: &str,
    base_domain: &str,
    central_domains: &str,
    exempt_domains: &str,
    fail_closed: bool,
) {
    std::env::set_var("TENANCY_IDENTIFICATION", identification);
    set_or_remove("TENANCY_BASE_DOMAIN", base_domain);
    set_or_remove("TENANCY_CENTRAL_DOMAINS", central_domains);
    set_or_remove("TENANCY_EXEMPT_DOMAINS", exempt_domains);
    std::env::set_var(
        "TENANCY_FAIL_CLOSED",
        if fail_closed { "true" } else { "false" },
    );
}

/// Build the test application with the given routing.
fn build_app(routes: impl FnOnce(&mut laravel::routing::Router) + 'static) -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(TenancyServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

/// Path identification, fail-closed off: a root `/whoami` route plus
/// the `/{tenant}`-prefixed tenant routes, both under `IdentifyTenant`.
fn create_path() -> Application {
    let _guard = lock_env();
    set_tenancy_env("path", "", "", "", false);
    build_app(|route| {
        route.middleware(IdentifyTenant).group(|route| {
            route.get("/", whoami);
            route.prefix("/{tenant}").group(|route| {
                route.get("/whoami", whoami);
            });
        });
    })
}

/// Path identification with fail-closed on.
fn create_path_fail_closed() -> Application {
    let _guard = lock_env();
    set_tenancy_env("path", "", "", "", true);
    build_app(|route| {
        route.middleware(IdentifyTenant).group(|route| {
            route.get("/", whoami);
            route.prefix("/{tenant}").group(|route| {
                route.get("/whoami", whoami);
            });
        });
    })
}

/// Path identification with a declared central host.
/// `central.example.com` is central, so its path must never yield a
/// tenant from the first segment.
fn create_path_central_domain() -> Application {
    let _guard = lock_env();
    set_tenancy_env("path", "", "central.example.com", "", false);
    build_app(|route| {
        route.middleware(IdentifyTenant).group(|route| {
            route.get("/", whoami);
            route.prefix("/{tenant}").group(|route| {
                route.get("/whoami", whoami);
            });
        });
    })
}

/// Domain identification, fail-closed off.
fn create_domain() -> Application {
    let _guard = lock_env();
    set_tenancy_env("domain", "", "", "", false);
    build_app(|route| {
        route.middleware(IdentifyTenant).group(|route| {
            route.get("/whoami", whoami);
        });
    })
}

/// Domain identification with fail-closed on. `central.example.com`
/// is a declared central host, so it must still run as central.
fn create_domain_fail_closed() -> Application {
    let _guard = lock_env();
    set_tenancy_env("domain", "", "central.example.com", "", true);
    build_app(|route| {
        route.middleware(IdentifyTenant).group(|route| {
            route.get("/whoami", whoami);
        });
    })
}

/// Exempt hosts under the given strategy. `app.example.com` and
/// `acme.example.com` are exempt; the base domain is set so the
/// subdomain strategy can identify non-exempt hosts.
fn create_exempt(identification: &str) -> Application {
    let _guard = lock_env();
    set_tenancy_env(
        identification,
        "example.com",
        "",
        "app.example.com,acme.example.com",
        false,
    );
    build_app(|route| {
        route.middleware(IdentifyTenant).group(|route| {
            route.get("/whoami", whoami);
            route.prefix("/{tenant}").group(|route| {
                route.get("/whoami", whoami);
            });
        });
    })
}

fn create_exempt_domain() -> Application {
    create_exempt("domain")
}

fn create_exempt_subdomain() -> Application {
    create_exempt("subdomain")
}

fn create_exempt_path() -> Application {
    create_exempt("path")
}

fn create_exempt_header() -> Application {
    create_exempt("header")
}

/// Domain identification with fail-closed on and an exempt host.
fn create_exempt_fail_closed() -> Application {
    let _guard = lock_env();
    set_tenancy_env("domain", "", "", "app.example.com", true);
    build_app(|route| {
        route.middleware(IdentifyTenant).group(|route| {
            route.get("/whoami", whoami);
        });
    })
}

/// Tenant-only routes: the `tenant_group` helper on `/whoami`, and
/// the hand-written `IdentifyTenant` + `RequireTenant` group on
/// `/strict/whoami`.
fn create_tenant_group() -> Application {
    let _guard = lock_env();
    set_tenancy_env("domain", "", "", "", false);
    build_app(|route| {
        tenant_group(route, |route| {
            route.get("/whoami", whoami);
        });
        route
            .middleware(IdentifyTenant)
            .middleware(RequireTenant)
            .group(|route| {
                route.get("/strict/whoami", whoami);
            });
    })
}

/// Reports the current tenant id (or `central`) for the request.
async fn whoami() -> String {
    TenantContext::current_id().unwrap_or_else(|| "central".to_owned())
}

/// The path's first segment identifies the tenant.
#[laravel::test(app = create_path)]
async fn path_first_segment_identifies_tenant(app: Application) {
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

    app.get("/acme/whoami").await.assert_ok().assert_see("acme");
    app.get("/beta/whoami").await.assert_ok().assert_see("beta");
}

/// A declared central host never yields a tenant from its URL path,
/// even when the path names one; the same path on a non-central host
/// still identifies the tenant. (Central domains skip every strategy
/// except header — exempt domains are the ones that also skip header.)
#[laravel::test(app = create_path_central_domain)]
async fn central_host_never_identifies_from_path(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("http://central.example.com/acme/whoami")
        .await
        .assert_ok()
        .assert_see("central");
    app.get("http://localhost/acme/whoami")
        .await
        .assert_ok()
        .assert_see("acme");
}

/// A path naming an unknown tenant runs as central by default.
#[laravel::test(app = create_path)]
async fn path_unknown_tenant_runs_as_central_by_default(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("/missing/whoami")
        .await
        .assert_ok()
        .assert_see("central");
}

/// An empty first segment (the path `/`) never identifies a tenant.
#[laravel::test(app = create_path)]
async fn path_empty_first_segment_never_identifies_tenant(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("/").await.assert_ok().assert_see("central");
}

/// With fail-closed on, a path naming an unknown tenant 404s, and so
/// does a path with no tenant segment at all.
#[laravel::test(app = create_path_fail_closed)]
async fn path_unknown_tenant_404s_when_fail_closed(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("/acme/whoami").await.assert_ok().assert_see("acme");
    app.get("/missing/whoami").await.assert_not_found();
    app.get("/").await.assert_not_found();
}

/// With fail-closed on, a domain miss 404s instead of running as
/// central, while a matching domain still identifies its tenant.
#[laravel::test(app = create_domain_fail_closed)]
async fn domain_miss_404s_when_fail_closed(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("http://acme.example.com/whoami")
        .await
        .assert_ok()
        .assert_see("acme");
    app.get("http://unknown.example.com/whoami")
        .await
        .assert_not_found();
    app.get("http://localhost/whoami").await.assert_not_found();
}

/// With fail-closed off (the default), a domain miss runs as central.
#[laravel::test(app = create_domain)]
async fn domain_miss_runs_as_central_when_fail_closed_is_off(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("http://unknown.example.com/whoami")
        .await
        .assert_ok()
        .assert_see("central");
    app.get("http://localhost/whoami")
        .await
        .assert_ok()
        .assert_see("central");
}

/// A declared central host still runs as central when fail-closed is
/// on: it is explicitly central, not unidentified.
#[laravel::test(app = create_domain_fail_closed)]
async fn central_domain_runs_as_central_when_fail_closed(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("http://central.example.com/whoami")
        .await
        .assert_ok()
        .assert_see("central");
}

/// An exempt host runs as central under the domain strategy, even
/// when a tenant owns that domain; a non-exempt host still identifies.
#[laravel::test(app = create_exempt_domain)]
async fn exempt_host_runs_as_central_under_domain_strategy(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("app", "app.example.com", "sqlite::memory:")
        .await
        .unwrap();
    tenancy
        .tenants()
        .create("beta", "beta.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("http://app.example.com/whoami")
        .await
        .assert_ok()
        .assert_see("central");
    app.get("http://beta.example.com/whoami")
        .await
        .assert_ok()
        .assert_see("beta");
}

/// An exempt host runs as central under the subdomain strategy, while
/// a non-exempt subdomain still identifies its tenant.
#[laravel::test(app = create_exempt_subdomain)]
async fn exempt_host_runs_as_central_under_subdomain_strategy(app: Application) {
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

    app.get("http://acme.example.com/whoami")
        .await
        .assert_ok()
        .assert_see("central");
    app.get("http://beta.example.com/whoami")
        .await
        .assert_ok()
        .assert_see("beta");
}

/// An exempt host runs as central under the path strategy, even when
/// the path names a tenant; the same path on a non-exempt host
/// identifies the tenant.
#[laravel::test(app = create_exempt_path)]
async fn exempt_host_runs_as_central_under_path_strategy(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("http://app.example.com/acme/whoami")
        .await
        .assert_ok()
        .assert_see("central");
    app.get("http://localhost/acme/whoami")
        .await
        .assert_ok()
        .assert_see("acme");
}

/// An exempt host runs as central under the header strategy: the
/// header is ignored entirely, so even an unknown tenant in it does
/// not 404. A non-exempt host still identifies from the header.
#[laravel::test(app = create_exempt_header)]
async fn exempt_host_runs_as_central_under_header_strategy(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("http://app.example.com/whoami")
        .header("X-Tenant", "acme")
        .await
        .assert_ok()
        .assert_see("central");
    app.get("http://app.example.com/whoami")
        .header("X-Tenant", "missing")
        .await
        .assert_ok()
        .assert_see("central");
    app.get("http://localhost/whoami")
        .header("X-Tenant", "acme")
        .await
        .assert_ok()
        .assert_see("acme");
}

/// An exempt host still runs as central when fail-closed is on.
#[laravel::test(app = create_exempt_fail_closed)]
async fn exempt_host_runs_as_central_when_fail_closed(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("app", "app.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("http://app.example.com/whoami")
        .await
        .assert_ok()
        .assert_see("central");
}

/// `RequireTenant` (via the `tenant_group` helper and via the
/// hand-written group) 404s with no tenant and passes with one.
#[laravel::test(app = create_tenant_group)]
async fn require_tenant_404s_with_no_tenant_and_passes_with_one(app: Application) {
    let tenancy = app.resolve::<Tenancy>().await;
    tenancy
        .tenants()
        .create("acme", "acme.example.com", "sqlite::memory:")
        .await
        .unwrap();

    app.get("http://localhost/whoami").await.assert_not_found();
    app.get("http://localhost/strict/whoami")
        .await
        .assert_not_found();

    app.get("http://acme.example.com/whoami")
        .await
        .assert_ok()
        .assert_see("acme");
    app.get("http://acme.example.com/strict/whoami")
        .await
        .assert_ok()
        .assert_see("acme");
}
