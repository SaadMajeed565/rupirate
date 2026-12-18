//! Tenant-scoped sessions: session keys namespaced per tenant.
//!
//! [`TenantSession`] wraps the framework's [`Session`], prefixing
//! keys with `tenant:{id}:` while a tenant is current, so two tenants
//! sharing one session store never read each other's values. Central
//! requests (no tenant current) use the escaped key alone — the same
//! convention as [`crate::TenantCache`] — so central code cannot
//! craft a literal `tenant:{id}:{key}` into a tenant's values.
//!
//! Key segments are percent-escaped (`%` → `%25`, `:` → `%3A`) before
//! they are joined, the same escaping [`crate::TenantCache`] uses, so
//! a `:` in a key can never collide with a `:` in a tenant id.
//!
//! Keys are dot-notation paths, as the underlying [`Session`] defines
//! them: `put("cart.items", ...)` stores a nested value, and the
//! tenant prefix is the first segment (`tenant:acme:cart.items`).
//! The session itself is unchanged — [`TenantSession`] only renames
//! keys — so values are saved by `StartSession` exactly as usual.

use laravel::session::Session;
use serde::{de::DeserializeOwned, Serialize};

use crate::context::TenantContext;

/// Escape one key segment: `%` first, then `:`, so the join separator
/// can never appear inside a segment. The same escaping
/// [`crate::TenantCache`] uses.
fn escape_segment(value: &str) -> String {
    value.replace('%', "%25").replace(':', "%3A")
}

/// A session that scopes its keys to the current tenant.
pub struct TenantSession {
    session: Session,
}

impl TenantSession {
    /// Wrap a framework session, scoping its keys to the current
    /// tenant. Take the session as a handler argument, as usual:
    ///
    /// ```ignore
    /// async fn store(session: Session) -> Redirect {
    ///     let session = TenantSession::from_session(session);
    ///     session.put("cart", &items);
    ///     Redirect::back()
    /// }
    /// ```
    pub fn from_session(session: Session) -> Self {
        Self { session }
    }

    /// The wrapped framework session, for anything the tenant scope
    /// does not cover (flash data, regeneration, invalidation).
    pub fn inner(&self) -> &Session {
        &self.session
    }

    /// The key as stored: `tenant:{tenant}:{key}` while a tenant is
    /// current (both segments escaped), the escaped key alone for
    /// central requests. Escaping the central key too is what stops
    /// central code crafting the literal key `tenant:acme:cart` into
    /// tenant acme's value: it is stored as `tenant%3Aacme%3Acart`.
    pub fn key(&self, key: &str) -> String {
        match TenantContext::current_id() {
            Some(id) => format!("tenant:{}:{}", escape_segment(&id), escape_segment(key)),
            None => escape_segment(key),
        }
    }

    /// Read a value, or `None` on a miss (or when the stored value is
    /// not a `T`).
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        self.session.get(&self.key(key))
    }

    /// Store a value.
    pub fn put(&self, key: &str, value: impl Serialize) {
        self.session.put(&self.key(key), value);
    }

    /// Remove a key.
    pub fn forget(&self, key: &str) {
        self.session.forget(&self.key(key));
    }

    /// Whether a key exists.
    pub fn has(&self, key: &str) -> bool {
        self.session.has(&self.key(key))
    }
}
