use laravel::db;
use laravel::http::{Middleware, Next, Request, Response};
use laravel::routing::Router;

use crate::config::TenancyConfig;
use crate::context::TenantContext;
use crate::domains::normalize_domain;
use crate::models::Tenant;
use crate::Tenancy;

/// Identify the request's tenant and run the request as that tenant.
///
/// The strategy comes from the configuration (`domain` by default):
///
/// * `domain` — the request host matches a tenant's `domain` (compared
///   case-insensitively, with a trailing dot ignored);
/// * `subdomain` — the host is one label followed by the configured
///   base domain (`TENANCY_BASE_DOMAIN`, e.g. `acme.example.com` →
///   `acme` with a base domain of `example.com`). Without a base domain
///   the subdomain strategy never matches. A host that does not end
///   with the base domain runs as central;
/// * `header` — the configured header (default `X-Tenant`) holds the id;
/// * `path` — the first segment of the request path is the tenant id
///   (`/acme/dashboard` → `acme`). The app registers tenant routes
///   with the tenant id as the first path segment, e.g. under a
///   `/{tenant}`-prefixed group. Routing runs before middleware, so the
///   middleware cannot strip the segment: the app owns the prefix and
///   the crate owns identification. An empty first segment (the path
///   `/`) never identifies a tenant.
///
/// Header identification is **unauthenticated**: anyone who can set the
/// header can claim any tenant. Use it only behind an authenticating
/// proxy that sets the header itself, never exposed directly to clients.
///
/// A request with no matching tenant runs on as a central request, so
/// central routes (marketing pages, tenant signup) keep working: a
/// domain, subdomain, or path miss is logged as a warning, and hosts
/// listed in `TENANCY_CENTRAL_DOMAINS` skip tenant lookup entirely.
/// Hosts listed in `TENANCY_EXEMPT_DOMAINS` skip all identification
/// (domain, subdomain, path, and header) and run as central with no
/// tenant lookup at all, which is what makes them distinct from central
/// domains, which skip every strategy except header: a central host
/// never yields a tenant from its URL path either, but a header naming
/// a tenant still identifies one on a central host. The `header`
/// strategy is the exception: a header naming an unknown tenant is a
/// `404`, because the caller explicitly asked for a tenant.
///
/// When `TENANCY_FAIL_CLOSED` is on, a domain, subdomain, or path
/// request that identifies no tenant aborts with a `404` instead of
/// running as central. Hosts listed in `TENANCY_CENTRAL_DOMAINS` or
/// `TENANCY_EXEMPT_DOMAINS` still run as central: they are explicitly
/// declared central, not unidentified. The header strategy is unchanged
/// by the flag: a header naming an unknown tenant is a `404` either
/// way, and a missing header still runs as central. For a per-route
/// opt-in that works even when the flag is off, add [`RequireTenant`]
/// after this middleware (or use [`tenant_group`]).
///
/// Attach it to the routes that serve tenants, after the session
/// middleware when the app needs sessions:
///
/// ```ignore
/// route.middleware(IdentifyTenant).group(|route| {
///     route.get("/dashboard", dashboard::show);
/// });
/// ```
pub struct IdentifyTenant;

impl Middleware for IdentifyTenant {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let tenancy = laravel::resolve::<Tenancy>().await?;
        let tenant = identify(&tenancy, &request).await?;

        match tenant {
            Some(tenant) => {
                tenancy.context().initialize(&tenant).await?;
                let name = tenancy.databases().connection_name(&tenant);
                Ok(db::using_connection(name, next.run(request)).await)
            }
            None => Ok(next.run(request).await),
        }
    }
}

/// Abort with a 404 when no tenant is current.
///
/// Attach it after [`IdentifyTenant`] on route groups that serve
/// tenants and nothing else. It is the per-route opt-in for fail-closed
/// behaviour: it aborts an unidentified request even when the global
/// `TENANCY_FAIL_CLOSED` flag is off, so central routes that share the
/// same `IdentifyTenant` middleware keep working while tenant-only
/// groups stay closed. It reads the current tenant from the request
/// context, so it only sees a tenant when `IdentifyTenant` ran first
/// and identified one.
///
/// ```ignore
/// route
///     .middleware(IdentifyTenant)
///     .middleware(RequireTenant)
///     .group(|route| {
///         route.get("/dashboard", dashboard::show);
///     });
/// ```
///
/// [`tenant_group`] attaches both middlewares in one call.
pub struct RequireTenant;

impl Middleware for RequireTenant {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if TenantContext::current_id().is_none() {
            return Err(laravel::abort(404));
        }
        Ok(next.run(request).await)
    }
}

/// Register a group of tenant-only routes: [`IdentifyTenant`] followed
/// by [`RequireTenant`], so a request with no tenant identified aborts
/// with a 404 instead of running as central.
///
/// ```ignore
/// tenant_group(route, |route| {
///     route.get("/dashboard", dashboard::show);
/// });
/// ```
///
/// This is a thin helper over the router's own middleware groups, the
/// same as writing the two `middleware` calls and a `group` by hand.
/// The group's routes are served only when a tenant is identified; use
/// a plain `IdentifyTenant` group for routes that also serve central
/// traffic.
pub fn tenant_group(route: &mut Router, routes: impl FnOnce(&mut Router)) {
    route
        .middleware(IdentifyTenant)
        .middleware(RequireTenant)
        .group(routes);
}

/// Resolve the request's tenant, if any.
async fn identify(tenancy: &Tenancy, request: &Request) -> laravel::Result<Option<Tenant>> {
    let config = tenancy.config();
    let host = normalize_domain(&request.host());

    // Exempt hosts skip ALL identification, under every strategy, with
    // no tenant lookup at all.
    if config
        .exempt_domains
        .iter()
        .any(|domain| normalize_domain(domain) == host)
    {
        return Ok(None);
    }

    if config.identification != "header"
        && config
            .central_domains
            .iter()
            .any(|domain| normalize_domain(domain) == host)
    {
        return Ok(None);
    }

    match config.identification.as_str() {
        "header" => {
            let Some(id) = request.header(config.header.as_str()) else {
                return Ok(None);
            };
            match tenancy.tenants().find(id).await? {
                Some(tenant) => Ok(Some(tenant)),
                None => Err(laravel::abort(404)),
            }
        }
        "subdomain" => {
            let base_domain = normalize_domain(&config.base_domain);
            let id = if base_domain.is_empty() {
                None
            } else {
                host.strip_suffix(&format!(".{base_domain}"))
                    .filter(|label| !label.is_empty() && !label.contains('.'))
            };
            let Some(id) = id else {
                return no_tenant(config, None);
            };
            match tenancy.tenants().find(id).await? {
                Some(tenant) => Ok(Some(tenant)),
                None => no_tenant(
                    config,
                    Some(&format!("subdomain `{host}` matched no tenant")),
                ),
            }
        }
        "path" => {
            let id = request.path().split('/').nth(1).unwrap_or("");
            if id.is_empty() {
                return no_tenant(config, None);
            }
            match tenancy.tenants().find(id).await? {
                Some(tenant) => Ok(Some(tenant)),
                None => no_tenant(
                    config,
                    Some(&format!("path tenant `{id}` matched no tenant")),
                ),
            }
        }
        other => {
            if other != "domain" {
                tracing::warn!(
                    "rupirate-tenancy: unknown TENANCY_IDENTIFICATION `{other}`; \
                     falling back to domain identification"
                );
            }
            match tenancy.domains().find_tenant(&host).await? {
                Some(tenant) => Ok(Some(tenant)),
                None => {
                    if host.is_empty() {
                        return no_tenant(config, None);
                    }
                    no_tenant(config, Some(&format!("domain `{host}` matched no tenant")))
                }
            }
        }
    }
}

/// No tenant was identified under the current strategy. With
/// fail-closed on (`TENANCY_FAIL_CLOSED`) this aborts with a 404;
/// otherwise it logs `warning` when one is given and runs as central.
/// A strategy that simply does not apply passes no warning, so central
/// traffic stays silent: a subdomain host outside the base domain, a
/// path with no tenant segment, an empty host.
fn no_tenant(config: &TenancyConfig, warning: Option<&str>) -> laravel::Result<Option<Tenant>> {
    if config.fail_closed {
        return Err(laravel::abort(404));
    }
    if let Some(warning) = warning {
        tracing::warn!("rupirate-tenancy: {warning}; running as central");
    }
    Ok(None)
}
