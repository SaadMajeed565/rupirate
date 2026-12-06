//! Tenant id generation.
//!
//! [`Tenancy::generate_id`] returns a UUID v4 string, for tenants
//! whose id is not a human-readable slug. A UUID v4 is lowercase hex
//! digits and hyphens only, 36 characters, so it passes
//! [`crate::validate_tenant_id`] — the slug validation applies to
//! every id, however produced, and a generated id is no exception.
//!
//! ```ignore
//! let id = Tenancy::generate_id();
//! let tenant = tenancy.create(&id, "acme.example.com", "sqlite::memory:").await?;
//! ```

use crate::Tenancy;

impl Tenancy {
    /// Generate a tenant id: a UUID v4 string (`uuid::Uuid::new_v4`).
    /// It always passes [`crate::validate_tenant_id`].
    pub fn generate_id() -> String {
        uuid::Uuid::new_v4().to_string()
    }
}
