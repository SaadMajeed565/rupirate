use laravel::config::Section;

/// Configuration for the tenancy package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Debug, Section)]
pub struct TenancyConfig {
    /// How a request's tenant is identified: `domain` (the request host
    /// matches a tenant's domain), `subdomain` (the host's first label is
    /// the tenant id), `header` (the `X-Tenant` header holds the id), or
    /// `path` (the first path segment is the tenant id). An unknown
    /// value falls back to `domain` and logs a warning.
    #[env("TENANCY_IDENTIFICATION", default = "domain")]
    pub identification: String,

    /// The header that holds the tenant id when `identification` is `header`.
    #[env("TENANCY_HEADER", default = "X-Tenant")]
    pub header: String,

    /// Prefix for the runtime database connection each tenant gets
    /// (`tenant_acme`, ...).
    #[env("TENANCY_CONNECTION_PREFIX", default = "tenant_")]
    pub connection_prefix: String,

    /// Template for building a tenant's database URL from its stored
    /// `database` value when that value is not already a URL (no `://`).
    /// `{tenant}` is replaced with the tenant id. Empty means the stored
    /// value is always used as-is.
    #[env("TENANCY_DATABASE_URL_TEMPLATE", default = "")]
    pub database_url_template: String,

    /// Prefix applied to cache keys while a tenant is active, so tenants
    /// never read each other's cached values.
    #[env("TENANCY_CACHE_PREFIX", default = "tenant")]
    pub cache_prefix: String,

    /// The storage disk tenant files live on.
    #[env("TENANCY_STORAGE_DISK", default = "local")]
    pub storage_disk: String,

    /// The directory on that disk tenant files live under.
    #[env("TENANCY_STORAGE_PREFIX", default = "tenants")]
    pub storage_prefix: String,

    /// Prefix for per-tenant queue names (jobs dispatched while a tenant is
    /// active go to `{prefix}{tenant}` unless the dispatch names a queue).
    #[env("TENANCY_QUEUE_PREFIX", default = "tenant-")]
    pub queue_prefix: String,

    /// Directory SQLite tenant database files must live under. A tenant
    /// `database` URL naming a SQLite file outside this directory is
    /// rejected at creation unless the caller explicitly allows it (see
    /// [`crate::Tenants::create_with_options`]). Relative paths resolve
    /// against the application's working directory. Non-SQLite URLs are
    /// not confined by this setting.
    #[env("TENANCY_DATABASE_DIRECTORY", default = "storage/app/tenants")]
    pub database_directory: String,

    /// Base domain for the `subdomain` identification strategy. A host
    /// identifies a tenant only when it is exactly one label followed by
    /// this domain (`acme.example.com` with a base domain of
    /// `example.com`). Empty (the default) means subdomain identification
    /// never matches — set it before enabling that strategy.
    #[env("TENANCY_BASE_DOMAIN", default = "")]
    pub base_domain: String,

    /// Hosts that never resolve to a tenant, as a comma-separated list.
    /// A request whose (normalized) host is in this list runs as central,
    /// even when a tenant domain would otherwise match it.
    #[env("TENANCY_CENTRAL_DOMAINS", separator = ",", default = vec![])]
    pub central_domains: Vec<String>,

    /// Hosts exempt from tenant identification entirely, as a
    /// comma-separated list. A request whose (normalized) host is in this
    /// list runs as central under every strategy — domain, subdomain,
    /// path, and header — without any tenant lookup. Use it for hosts
    /// that must never identify a tenant, even by header; for hosts
    /// that only need to skip domain, subdomain, and path lookup,
    /// `TENANCY_CENTRAL_DOMAINS` is enough.
    #[env("TENANCY_EXEMPT_DOMAINS", separator = ",", default = vec![])]
    pub exempt_domains: Vec<String>,

    /// Fail closed when a tenant cannot be identified: the middleware
    /// aborts with a 404 instead of running the request as central.
    /// Default false — unidentified requests run as central, so central
    /// routes served through the same middleware keep working. Turn it
    /// on only for route groups that serve tenants and nothing else.
    #[env("TENANCY_FAIL_CLOSED", default = false)]
    pub fail_closed: bool,

    /// Prefix for database names derived from a tenant id (see
    /// [`crate::TenantDatabases::derived_name`]). Upstream stancl
    /// derives the database name as prefix + id + suffix; empty by
    /// default, so derivation is opt-in.
    #[env("TENANCY_DATABASE_NAME_PREFIX", default = "")]
    pub database_name_prefix: String,

    /// Suffix for database names derived from a tenant id.
    #[env("TENANCY_DATABASE_NAME_SUFFIX", default = "")]
    pub database_name_suffix: String,
}
