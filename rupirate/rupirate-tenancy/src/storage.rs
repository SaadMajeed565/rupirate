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
        // The id is one path segment (see `sanitize_tenant_id`),
        // so a crafted (or pre-validation) id cannot widen the
        // deletion to another directory.
        let safe_id = sanitize_tenant_id(tenant_id);
        storage::disk(&self.disk)?
            .delete_directory(&format!("{}/{}", self.prefix, safe_id))
            .await
    }
}

/// Sanitize a tenant id for use as one path segment, injectively:
/// ordinary slug characters (`A-Za-z0-9_-`) pass through, so
/// normal ids keep their directory names, and every other byte
/// is percent-encoded (`a/b` becomes `a%2Fb`, distinct from the
/// tenant literally named `a_b`, and from `a%2Fb` itself, whose
/// `%` encodes to `%25`). Replacing separators with `_` made
/// distinct tenants share one directory. Only an empty id
/// becomes `_` (it must not scope to every tenant's directory);
/// `.` and `..` encode to `%2E` / `%2E%2E`, so a
/// pre-validation id can never escape its directory either.
fn sanitize_tenant_id(tenant_id: &str) -> String {
    if tenant_id.is_empty() {
        return "_".to_owned();
    }
    let mut safe_id = String::with_capacity(tenant_id.len());
    for byte in tenant_id.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_') {
            safe_id.push(byte as char);
        } else {
            safe_id.push_str(&format!("%{byte:02X}"));
        }
    }
    // A dot-only or empty result cannot occur (`.`/`..` handled
    // above, dots encode), but never hand back a segment that
    // could mean "this directory" or "the parent".
    if safe_id.is_empty() || safe_id == "." || safe_id == ".." {
        "_".to_owned()
    } else {
        safe_id
    }
}

/// Join a prefix, tenant id, and relative path while keeping the
/// result inside the tenant's directory: `..` components in the path
/// are dropped, and the tenant id is encoded as one segment (see
/// `sanitize_tenant_id`), so a crafted path or id can never escape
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
        assert_eq!(
            scoped_path("tenants", "a/b", "x.pdf"),
            "tenants/a%2Fb/x.pdf"
        );
        assert_eq!(scoped_path("tenants", "acme", ""), "tenants/acme");
        // A pre-validation `..` / `.` id is encoded, never an
        // escape: `tenants/..` would be the parent directory.
        assert_eq!(
            scoped_path("tenants", "..", "x.pdf"),
            "tenants/%2E%2E/x.pdf"
        );
        assert_eq!(scoped_path("tenants", ".", "x.pdf"), "tenants/%2E/x.pdf");
        assert_eq!(sanitize_tenant_id(".."), "%2E%2E");
        assert_eq!(sanitize_tenant_id("a/b"), "a%2Fb");
    }

    #[test]
    fn sanitizer_is_injective() {
        // SECURITY: `a/b` and `a_b` used to share one directory.
        assert_ne!(sanitize_tenant_id("a/b"), sanitize_tenant_id("a_b"));
        assert_ne!(sanitize_tenant_id("a/b"), sanitize_tenant_id("a%2Fb"));
        assert_ne!(sanitize_tenant_id("a\\b"), sanitize_tenant_id("a/b"));
        assert_ne!(sanitize_tenant_id("a.b"), sanitize_tenant_id("a_b"));
        // Normal slug ids keep their directory names.
        assert_eq!(sanitize_tenant_id("acme-1_2"), "acme-1_2");
    }

    #[test]
    fn empty_tenant_id_cannot_scope_to_all_tenants() {
        // SECURITY PoC: "" scoped to tenants/ (every tenant) and
        // delete_tenant_directory("") would delete that whole tree.
        assert_eq!(scoped_path("tenants", "", "x.pdf"), "tenants/_/x.pdf");
        assert_eq!(sanitize_tenant_id(""), "_");
        assert_eq!(sanitize_tenant_id("   "), "%20%20%20");
    }
}
