//! Secondary tenant domains: [`TenantDomains`].
//!
//! A tenant's legacy single `domain` on the `tenants` row keeps
//! working; rows in the `tenant_domains` table are extra domains that
//! also identify the tenant. Reached through
//! [`Tenancy::domains`](crate::Tenancy::domains):
//!
//! ```ignore
//! tenancy.domains().add("acme", "acme.io").await?;
//! let domains = tenancy.domains().list("acme").await?; // ["acme.io"]
//! let tenant = tenancy.domains().find_tenant("acme.io").await?;
//! ```
//!
//! One domain never identifies two tenants, and domains are managed
//! from central code only: adding or removing one while a tenant is
//! current is refused.

use laravel::db;
use laravel::model::create;

use crate::context::TenantContext;
use crate::models::{Tenant, TenantDomain};
use crate::Tenancy;

/// Normalize a domain for matching and storage: lowercase, with any
/// trailing dots stripped (`ACME.EXAMPLE.COM.` → `acme.example.com`).
/// DNS names are case-insensitive and a trailing dot is the same name,
/// so lookups must not depend on either.
pub(crate) fn normalize_domain(domain: &str) -> String {
    domain.trim_end_matches('.').to_ascii_lowercase()
}

/// Validate a normalized domain before it is stored: it must be a
/// plain host name, because identification matches it against the
/// request host exactly. Empty domains, wildcards, and anything with
/// a scheme, port, path, userinfo, or whitespace can never match a
/// host, so storing one would create a tenant no request can reach
/// (or, for an empty domain, one an empty host could reach).
pub(crate) fn validate_domain(domain: &str) -> Result<(), String> {
    if domain.is_empty() {
        return Err("invalid domain: the domain must not be empty".to_owned());
    }
    // Each label must be a possible host label: 1-63 characters, not
    // starting or ending with a hyphen. A domain like `-` or
    // `a.-b.com` can never be a request host, so storing it would
    // create a tenant no request can reach.
    let bad_label = domain.split('.').any(|label| {
        label.is_empty() || label.len() > 63 || label.starts_with('-') || label.ends_with('-')
    });
    if domain.len() > 253
        || bad_label
        || !domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_')
    {
        return Err(format!(
            "invalid domain `{domain}`: expected a plain host name such as `acme.example.com`"
        ));
    }
    Ok(())
}

/// Secondary domains for tenants, on the central connection.
#[derive(Clone)]
pub struct TenantDomains {
    tenancy: Tenancy,
}

impl TenantDomains {
    pub(crate) fn new(tenancy: Tenancy) -> Self {
        Self { tenancy }
    }

    /// Find a tenant by domain, on the central connection. The lookup
    /// domain is normalized (lowercased, trailing dot stripped) before
    /// matching, so `ACME.EXAMPLE.COM` and `acme.example.com.` match a
    /// stored `acme.example.com`. The tenant's legacy single `domain`
    /// is checked first; when it misses, the `tenant_domains` table is
    /// checked, so a secondary domain added with
    /// [`TenantDomains::add`] also identifies the tenant.
    pub async fn find_tenant(&self, domain: &str) -> laravel::Result<Option<Tenant>> {
        let central = self.tenancy.central_connection_name();
        let normalized = normalize_domain(domain);
        if let Some(tenant) = Tenant::query()
            .connection(central.clone())
            .filter(Tenant::domain.eq(normalized.clone()))
            .first()
            .await?
        {
            return Ok(Some(tenant));
        }
        let Some(row) = TenantDomain::query()
            .connection(central)
            .filter(TenantDomain::domain.eq(normalized))
            .first()
            .await?
        else {
            return Ok(None);
        };
        self.tenancy.tenants().find(&row.tenant_id).await
    }

    /// Add a secondary domain for a tenant, on the central connection.
    ///
    /// The tenant must exist and the domain is normalized (lowercased,
    /// trailing dot stripped) before storage. Adding a domain that is
    /// already a secondary domain, or already a tenant's legacy domain,
    /// is an error, so one domain never identifies two tenants. Like
    /// [`Tenants::create`](crate::Tenants::create), adding a domain
    /// while a tenant is current is refused: the central registry must
    /// never be written from a tenant context.
    pub async fn add(&self, tenant_id: &str, domain: &str) -> laravel::Result<TenantDomain> {
        if let Some(current) = TenantContext::current_id() {
            return Err(laravel::Error::msg(format!(
                "tenancy: cannot add a domain while tenant `{current}` is current; \
                 manage domains from central code, outside `run_as`"
            )));
        }
        if self.tenancy.tenants().find(tenant_id).await?.is_none() {
            return Err(laravel::Error::msg(format!(
                "no tenant with id `{tenant_id}`"
            )));
        }
        let domain = normalize_domain(domain);
        validate_domain(&domain).map_err(laravel::Error::msg)?;
        let central = self.tenancy.central_connection_name();
        if TenantDomain::query()
            .connection(central.clone())
            .filter(TenantDomain::domain.eq(domain.clone()))
            .first()
            .await?
            .is_some()
        {
            return Err(laravel::Error::msg(format!(
                "domain `{domain}` is already a secondary domain of a tenant"
            )));
        }
        if Tenant::query()
            .connection(central.clone())
            .filter(Tenant::domain.eq(domain.clone()))
            .first()
            .await?
            .is_some()
        {
            return Err(laravel::Error::msg(format!(
                "domain `{domain}` is already the domain of a tenant"
            )));
        }
        let row = db::using_connection(central, async {
            db::transaction(async |_tx| {
                create!(TenantDomain {
                    tenant_id: tenant_id.to_owned(),
                    domain,
                })
                .await
            })
            .await
        })
        .await;
        if let Ok(row) = &row {
            log::info!(
                "tenancy: domain `{}` added for tenant `{}`",
                row.domain,
                row.tenant_id
            );
        }
        row
    }

    /// Remove a secondary domain, on the central connection. The
    /// tenant's legacy single `domain` is never removed by this: it
    /// lives on the `tenants` row itself. Removing a domain that is not
    /// a secondary domain of any tenant is an error.
    pub async fn remove(&self, domain: &str) -> laravel::Result<()> {
        if let Some(current) = TenantContext::current_id() {
            return Err(laravel::Error::msg(format!(
                "tenancy: cannot remove a domain while tenant `{current}` is current; \
                 manage domains from central code, outside `run_as`"
            )));
        }
        let domain = normalize_domain(domain);
        let central = self.tenancy.central_connection_name();
        let Some(row) = TenantDomain::query()
            .connection(central.clone())
            .filter(TenantDomain::domain.eq(domain.clone()))
            .first()
            .await?
        else {
            return Err(laravel::Error::msg(format!(
                "no secondary domain `{domain}`"
            )));
        };
        db::using_connection(central, async { row.delete().await }).await?;
        log::info!("tenancy: secondary domain `{domain}` removed");
        Ok(())
    }

    /// Every secondary domain of a tenant, on the central connection,
    /// in domain order. The tenant's legacy single `domain` is not
    /// included: it lives on the `tenants` row itself.
    pub async fn list(&self, tenant_id: &str) -> laravel::Result<Vec<String>> {
        let central = self.tenancy.central_connection_name();
        let rows = TenantDomain::query()
            .connection(central)
            .filter(TenantDomain::tenant_id.eq(tenant_id.to_owned()))
            .order_by(TenantDomain::domain.asc())
            .get()
            .await?;
        Ok(rows.into_iter().map(|row| row.domain).collect())
    }
}
