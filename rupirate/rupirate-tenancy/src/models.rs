use laravel::model::model;
use laravel::time::Timestamp;

/// A tenant, stored in the central database's `tenants` table.
///
/// `database` is the tenant database's connection URL (e.g.
/// `postgres://…`, `mysql://…`, or `sqlite:///path/tenant-acme.db`). When
/// it holds no `://`, the configured `database_url_template` builds the
/// URL from it instead (see [`crate::TenancyConfig`]).
#[model]
pub struct Tenant {
    /// The tenant's id, e.g. `acme`. Also the subdomain when the
    /// `subdomain` identification strategy is used.
    #[key]
    pub id: String,
    /// The domain that identifies this tenant, e.g. `acme.example.com`.
    pub domain: String,
    /// The tenant database's connection URL (or a name for the template).
    pub database: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A secondary domain for a tenant, stored in the central database's
/// `tenant_domains` table.
///
/// A tenant's legacy single `domain` (on the `tenants` table) keeps
/// working; rows here are extra domains that also identify the tenant
/// (see [`crate::TenantDomains::find_tenant`]).
#[model]
pub struct TenantDomain {
    #[key]
    pub id: i64,
    /// The id of the tenant this domain belongs to.
    pub tenant_id: String,
    /// The domain, stored normalized (lowercased, trailing dot stripped).
    pub domain: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
