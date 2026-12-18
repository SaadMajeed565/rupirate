//! Tenant id generation moved to the registry class:
//! [`Tenants::generate_id`](crate::Tenants::generate_id) returns a
//! UUID v4 string that always passes
//! [`validate_tenant_id`](crate::validate_tenant_id).
//!
//! This module remains so existing `rupirate_tenancy::ids` paths keep
//! compiling; it holds no items of its own.
