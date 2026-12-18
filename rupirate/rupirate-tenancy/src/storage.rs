//! Tenant-scoped storage: files live under a per-tenant directory.
//!
//! While a tenant is current, every path is prefixed with
//! `{prefix}/{tenant}/` (`tenants/acme/invoices/1.pdf`) on the configured
//! disk, so tenants never see each other's files. Central requests (no
//! tenant) use the path unchanged.
//!
//! ```ignore
//! let storage = tenancy.storage();
//! storage.put("invoices/1.pdf", pdf_bytes).await?;
//! let bytes = storage.get("invoices/1.pdf").await?;
//! ```

use laravel::storage::{self, Contents};

use crate::context::TenantContext;

/// Storage scoped to the current tenant's directory.
pub struct TenantStorage {
    disk: String,
    prefix: String,
}

impl TenantStorage {
    pub fn new(disk: &str, prefix: &str) -> Self {
        Self {
            disk: disk.to_owned(),
            prefix: prefix.to_owned(),
        }
    }

    /// The path as stored: under the tenant's directory while one is current.
    pub fn path(&self, path: &str) -> String {
        match TenantContext::current_id() {
            Some(id) => scoped_path(&self.prefix, &id, path),
            None => path.to_owned(),
        }
    }

    /// Write a file.
    pub async fn put(&self, path: &str, contents: impl Contents) -> laravel::Result<()> {
        storage::disk(&self.disk)?
            .put(&self.path(path), contents)
            .await
    }

    /// Read a file's bytes.
    pub async fn get(&self, path: &str) -> laravel::Result<Vec<u8>> {
        Ok(storage::disk(&self.disk)?
            .get(&self.path(path))
            .await?
            .to_vec())
    }

    /// Whether a file exists.
    pub async fn exists(&self, path: &str) -> laravel::Result<bool> {
        storage::disk(&self.disk)?.exists(&self.path(path)).await
    }

    /// Delete a file (missing files delete without error).
    pub async fn delete(&self, path: &str) -> laravel::Result<()> {
        storage::disk(&self.disk)?.delete(&self.path(path)).await
    }

    /// Delete a tenant's whole directory, with everything in it.
    pub async fn delete_tenant_directory(&self, tenant_id: &str) -> laravel::Result<()> {
        // The id is one path segment: separators become `_`, and `.`
        // / `..` become `_` too, so a crafted (or pre-validation) id
        // cannot widen the deletion to another directory.
        let safe_id = sanitize_tenant_id(tenant_id);
        storage::disk(&self.disk)?
            .delete_directory(&format!("{}/{}", self.prefix, safe_id))
            .await
    }
}

/// Sanitize a tenant id for use as one path segment: separators become
/// `_`, and an id that is exactly `.` or `..` becomes `_`, so a
/// pre-validation id can never escape its directory.
fn sanitize_tenant_id(tenant_id: &str) -> String {
    let safe_id = tenant_id.replace(['/', '\\'], "_");
    if safe_id == ".." || safe_id == "." {
        "_".to_owned()
    } else {
        safe_id
    }
}

/// Join a prefix, tenant id, and relative path while keeping the
/// result inside the tenant's directory: `..` components in the path
/// are dropped, and separators in the tenant id become `_` (with `.`
/// and `..` ids becoming `_`), so a crafted path or id can never escape
/// to another tenant's directory (or the central one).
fn scoped_path(prefix: &str, tenant_id: &str, path: &str) -> String {
    use std::path::{Component, Path};
    let safe_id = sanitize_tenant_id(tenant_id);
    let mut out = format!("{prefix}/{safe_id}");
    for component in Path::new(path).components() {
        if let Component::Normal(segment) = component {
            out.push('/');
            out.push_str(&segment.to_string_lossy());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tenant_paths_cannot_escape_with_dotdot() {
        // SECURITY (Phase 3): a ../ in a tenant storage path must not
        // reach another tenant's (or the central) directory.
        assert_eq!(
            scoped_path("tenants", "acme", "invoices/1.pdf"),
            "tenants/acme/invoices/1.pdf"
        );
        assert_eq!(
            scoped_path("tenants", "acme", "../../other/x.pdf"),
            "tenants/acme/other/x.pdf"
        );
        assert_eq!(
            scoped_path("tenants", "acme", "/invoices/1.pdf"),
            "tenants/acme/invoices/1.pdf"
        );
        assert_eq!(
            scoped_path("tenants", "acme", "a/../../b.pdf"),
            "tenants/acme/a/b.pdf"
        );
        assert_eq!(scoped_path("tenants", "a/b", "x.pdf"), "tenants/a_b/x.pdf");
        assert_eq!(scoped_path("tenants", "acme", ""), "tenants/acme");
        // A pre-validation `..` / `.` id is sanitized to `_`, never
        // an escape: `tenants/..` would be the parent directory.
        assert_eq!(scoped_path("tenants", "..", "x.pdf"), "tenants/_/x.pdf");
        assert_eq!(scoped_path("tenants", ".", "x.pdf"), "tenants/_/x.pdf");
        assert_eq!(sanitize_tenant_id(".."), "_");
        assert_eq!(sanitize_tenant_id("a/b"), "a_b");
    }
}
