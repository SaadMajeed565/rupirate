//! The tenant registry: [`Tenants`].
//!
//! Finding, listing, creating, and deleting tenant records on the
//! central connection, plus tenant id generation. Reached through
//! [`Tenancy::tenants`](crate::Tenancy::tenants):
//!
//! ```ignore
//! let tenant = tenancy.tenants().create("acme", "acme.example.com", "sqlite::memory:").await?;
//! let found = tenancy.tenants().find("acme").await?;
//! ```
//!
//! Every lookup queries the central connection name captured at
//! provider boot, so registry reads keep working inside
//! [`TenantContext::run_as`](crate::TenantContext::run_as), where the
//! ambient default connection is the tenant's. Writes (create, delete)
//! are refused from a tenant context: the central registry must never
//! be written by tenant code.

use std::path::{Component, Path, PathBuf};

use laravel::db;
use laravel::model::create;

use crate::context::TenantContext;
use crate::models::{Tenant, TenantDomain};
use crate::tenancy::{validate_tenant_id, CreateOptions};
use crate::Tenancy;

/// The tenant registry, on the central connection.
#[derive(Clone)]
pub struct Tenants {
    tenancy: Tenancy,
}

impl Tenants {
    pub(crate) fn new(tenancy: Tenancy) -> Self {
        Self { tenancy }
    }

    /// Generate a tenant id: a UUID v4 string (`uuid::Uuid::new_v4`),
    /// for tenants whose id is not a human-readable slug. A UUID v4 is
    /// lowercase hex digits and hyphens only, 36 characters, so it
    /// always passes [`validate_tenant_id`].
    ///
    /// ```ignore
    /// let id = Tenants::generate_id();
    /// let tenant = tenancy.tenants().create(&id, "acme.example.com", "sqlite::memory:").await?;
    /// ```
    pub fn generate_id() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    /// Find a tenant by id, on the central connection.
    pub async fn find(&self, id: &str) -> laravel::Result<Option<Tenant>> {
        let central = self.tenancy.central_connection_name();
        Tenant::query()
            .connection(central)
            .filter(Tenant::id.eq(id.to_owned()))
            .first()
            .await
    }

    /// Every tenant, on the central connection, in id order.
    pub async fn all(&self) -> laravel::Result<Vec<Tenant>> {
        let central = self.tenancy.central_connection_name();
        Tenant::query()
            .connection(central)
            .order_by(Tenant::id.asc())
            .get()
            .await
    }

    /// Create a tenant record whose database is the derived one (see
    /// [`TenantDatabases::derived_url`](crate::TenantDatabases::derived_url)).
    /// The tenant id must be a lowercase slug (see
    /// [`validate_tenant_id`]) and so must the DERIVED name: a
    /// configured prefix or suffix that produces an invalid name is an
    /// error instead of a stored tenant. The derived file is under the
    /// database directory by construction, so confinement holds, and
    /// the same-file check in the underlying [`Tenants::create`] still
    /// runs.
    pub async fn create_with_derived_database(
        &self,
        id: &str,
        domain: &str,
    ) -> laravel::Result<Tenant> {
        validate_tenant_id(id).map_err(laravel::Error::msg)?;
        let databases = self.tenancy.databases();
        let derived = databases.derived_name(id);
        validate_tenant_id(&derived).map_err(|error| {
            laravel::Error::msg(format!(
                "tenancy: derived database name `{derived}` for tenant id `{id}` is invalid: {error}"
            ))
        })?;
        let url = databases.derived_url(id);
        self.create(id, domain, &url).await
    }

    /// Create a tenant record on the central connection.
    ///
    /// The tenant id must be a lowercase slug (see
    /// [`validate_tenant_id`]); the domain is normalized (lowercased,
    /// trailing dot stripped) before storage; a SQLite `database` URL
    /// must live under the configured database directory and must not
    /// name another tenant's file (see
    /// [`Tenants::create_with_options`] to allow an outside-directory
    /// file explicitly).
    ///
    /// Creating a tenant while a tenant is current — inside
    /// [`TenantContext::run_as`](crate::TenantContext::run_as), in a
    /// tenant request, or in a job running as a tenant — is refused:
    /// the central registry must never be written from a tenant
    /// context. The insert itself runs under the stored central
    /// connection, so it lands on central even when the ambient
    /// default connection has been overridden.
    pub async fn create(&self, id: &str, domain: &str, database: &str) -> laravel::Result<Tenant> {
        self.create_with_options(id, domain, database, CreateOptions::default())
            .await
    }

    /// Create a tenant record, as [`Tenants::create`], with options.
    /// `allow_outside_directory` permits a SQLite database file outside
    /// the configured database directory; the file must still not be
    /// another tenant's database.
    pub async fn create_with_options(
        &self,
        id: &str,
        domain: &str,
        database: &str,
        options: CreateOptions,
    ) -> laravel::Result<Tenant> {
        validate_tenant_id(id).map_err(laravel::Error::msg)?;
        if let Some(current) = TenantContext::current_id() {
            return Err(laravel::Error::msg(format!(
                "tenancy: cannot create a tenant while tenant `{current}` is current; \
                 create tenants from central code, outside `run_as`"
            )));
        }
        let domain = crate::domains::normalize_domain(domain);
        crate::domains::validate_domain(&domain).map_err(laravel::Error::msg)?;
        // The legacy domain must not collide with another tenant's
        // secondary domain: `find_tenant` checks the legacy domain
        // first, so a collision would silently hijack identification
        // of that domain. (`domains().add` already refuses the mirror
        // image.) The unique index on `tenants.domain` covers the
        // legacy-versus-legacy case.
        let central_check = self.tenancy.central_connection_name();
        if TenantDomain::query()
            .connection(central_check)
            .filter(TenantDomain::domain.eq(domain.clone()))
            .first()
            .await?
            .is_some()
        {
            return Err(laravel::Error::msg(format!(
                "domain `{domain}` is already a secondary domain of a tenant"
            )));
        }
        self.validate_tenant_database_url(database, options.allow_outside_directory)
            .await?;
        let central = self.tenancy.central_connection_name();
        // Transaction-wrapped: a retry hitting the PK/unique
        // domain would report failure for a created tenant and
        // TenantCreated would never fire.
        let tenant = db::using_connection(central, async {
            db::transaction(async |_tx| {
                create!(Tenant {
                    id: id.to_owned(),
                    domain,
                    database: database.to_owned(),
                })
                .await
            })
            .await
        })
        .await;
        if let Ok(tenant) = &tenant {
            log::info!(
                "tenancy: tenant `{}` created (domain `{}`)",
                tenant.id,
                tenant.domain
            );
            // A listener that fails does not fail the create: the event
            // is a notification, not part of the write.
            if let Err(error) = laravel::event::dispatch(crate::events::TenantCreated {
                tenant: tenant.clone(),
            })
            .await
            {
                log::warn!("tenancy: TenantCreated dispatch failed: {error}");
            }
        }
        tenant
    }

    /// Delete a tenant: remove the central row and its secondary
    /// domains, forget its runtime connection, and fire
    /// [`TenantDeleted`](crate::TenantDeleted). Refuses while any
    /// tenant is current — like create and domain management, delete
    /// is central-registry writing and must never run from tenant
    /// code (a tenant must not be able to delete another tenant).
    /// The database file is untouched. A listener that fails does not
    /// fail the delete.
    pub async fn delete(&self, tenant: &Tenant) -> laravel::Result<()> {
        if let Some(current) = TenantContext::current_id() {
            return Err(laravel::Error::msg(format!(
                "tenancy: cannot delete tenant `{}` while tenant `{current}` is current; \
                 delete tenants from central code, outside `run_as`",
                tenant.id
            )));
        }
        let central = self.tenancy.central_connection_name();
        // Secondary domains go with the tenant: the table has no
        // foreign-key cascade, and an orphaned row would block the
        // domain for every other tenant forever (and be inherited by
        // a future tenant reusing this id).
        let secondaries = TenantDomain::query()
            .connection(central.clone())
            .filter(TenantDomain::tenant_id.eq(tenant.id.clone()))
            .get()
            .await?;
        for row in secondaries {
            db::using_connection(central.clone(), async { row.delete().await }).await?;
        }
        db::using_connection(central, async { tenant.clone().delete().await }).await?;
        // Remove the runtime connection WITHOUT clearing the context:
        // the current tenant may be a different tenant.
        self.tenancy.databases().unregister(tenant);
        if let Err(error) = laravel::event::dispatch(crate::events::TenantDeleted {
            tenant: tenant.clone(),
        })
        .await
        {
            log::warn!("tenancy: TenantDeleted dispatch failed: {error}");
        }
        Ok(())
    }

    /// Validate a tenant's `database` value before it is stored.
    ///
    /// Bare names (no `://`, e.g. a configured template name) and
    /// `sqlite::memory:` pass through — the template is app-controlled
    /// and an in-memory database has no file to confine. Non-SQLite URLs
    /// (Postgres, MySQL, ...) pass through, because a URL is their only
    /// form. A SQLite file URL must resolve under the configured
    /// `database_directory` unless `allow_outside_directory` is set, and
    /// must never name another tenant's database file.
    async fn validate_tenant_database_url(
        &self,
        database: &str,
        allow_outside_directory: bool,
    ) -> laravel::Result<()> {
        // Only SQLite file URLs are confined. Bare names (no `://`,
        // e.g. a configured template name) and in-memory databases
        // pass through, as do non-SQLite URLs (Postgres, MySQL, ...),
        // for which a URL is the only form. The SQLite form is parsed
        // the way the framework parses it (`sqlite:` plus an optional
        // `//`, percent-decoded path), so `sqlite:/outside.db` and
        // `sqlite://dir/%2e%2e%2foutside.db` cannot slip past the
        // confinement the `sqlite://` spelling is held to.
        let Some(file) = sqlite_file_of(database) else {
            if database.starts_with("sqlite:") && !is_sqlite_memory(database) {
                return Err(laravel::Error::msg(format!(
                    "invalid SQLite database URL `{database}`: no file path"
                )));
            }
            return Ok(());
        };
        if !allow_outside_directory {
            let directory = resolve_symlinks(&resolve_lexical(Path::new(
                &self.tenancy.config().database_directory,
            ))?);
            if !file.starts_with(&directory) {
                return Err(laravel::Error::msg(format!(
                    "tenancy: database URL `{database}` is outside the tenant database \
                     directory `{}`; use `create_with_options` with \
                     `allow_outside_directory` (or `tenants:create --allow-outside-directory`) \
                     to allow it explicitly",
                    self.tenancy.config().database_directory
                )));
            }
        }
        let databases = self.tenancy.databases();
        for other in self.all().await? {
            let other_url = databases.url(&other);
            if let Some(other_file) = sqlite_file_of(&other_url) {
                if other_file == file {
                    return Err(laravel::Error::msg(format!(
                        "tenancy: database URL `{database}` names the database file \
                         already used by tenant `{}`",
                        other.id
                    )));
                }
            }
        }
        Ok(())
    }
}

/// Resolve a path lexically (`.` and `..` resolved, no filesystem
/// access) and make it absolute against the working directory when it
/// is relative.
fn resolve_lexical(path: &Path) -> laravel::Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| {
                laravel::Error::msg(format!(
                    "tenancy: could not resolve a relative path: {error}"
                ))
            })?
            .join(path)
    };
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(segment) => out.push(segment),
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
        }
    }
    Ok(out)
}

/// Resolve symlinks in the existing part of a path: canonicalize the
/// longest existing ancestor and re-append the rest. A symlink inside
/// the database directory pointing outside it (or at another tenant's
/// file) must not defeat confinement or the same-file check, and the
/// framework opens the file through the link. A path with no existing
/// ancestor (or a dangling link) is returned lexically resolved.
fn resolve_symlinks(path: &Path) -> PathBuf {
    let mut ancestor = path;
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(canonical) = std::fs::canonicalize(ancestor) {
            let mut out = canonical;
            for segment in rest.iter().rev() {
                out.push(segment);
            }
            return out;
        }
        match (ancestor.parent(), ancestor.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                ancestor = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Whether a `sqlite:` value names an in-memory database the way the
/// framework reads it: an empty path, `:memory:`, or `mode=memory`.
fn is_sqlite_memory(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("sqlite:") else {
        return false;
    };
    let (path, query) = match rest.split_once('?') {
        Some((path, query)) => (path, query),
        None => (rest, ""),
    };
    let path = path.strip_prefix("//").unwrap_or(path);
    path.is_empty() || path == ":memory:" || query.split('&').any(|pair| pair == "mode=memory")
}

/// The SQLite file a `sqlite:` value points at, parsed the way the
/// framework parses it (optional `//`, percent-decoded path) and
/// resolved lexically, or `None` when the value is not a SQLite file
/// (in-memory databases and bare template names have no file).
fn sqlite_file_of(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("sqlite:")?;
    if is_sqlite_memory(url) {
        return None;
    }
    // Only `?` ends the path, exactly as the framework parses it: a
    // `#` is part of the file name, so `dir/a.db#/../../other.db`
    // names a file outside `dir` and must be confined as such.
    let path = rest.split('?').next().unwrap_or("");
    let path = path.strip_prefix("//").unwrap_or(path);
    if path.is_empty() {
        return None;
    }
    resolve_lexical(Path::new(&percent_decode(path)))
        .ok()
        .map(|resolved| resolve_symlinks(&resolved))
}

/// Percent-decode a URL path the way the framework's SQLite URL
/// parser does, so `%2e%2e%2f` is seen as `../` by the confinement
/// check instead of as one harmless-looking segment. Invalid
/// sequences and non-UTF-8 bytes are left as-is (lossy), matching
/// the framework's `decode_utf8_lossy`.
fn percent_decode(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
