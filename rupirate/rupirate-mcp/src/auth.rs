//! Who is calling, and what they may use.
//!
//! Authentication (who) and authorization (what) are separate:
//! an [`Authenticator`] turns transport credentials into a
//! [`Principal`], and each tool, resource, and prompt declares the
//! scopes it requires. A principal only ever sees, in lists and in
//! calls, the items its scopes allow.
//!
//! Over HTTP there is no anonymous access by default: with no
//! authenticator configured the endpoint fails closed. The stdio
//! transport is a local process the user launched, so it carries an
//! explicit local principal whose scopes you can narrow.

use std::future::Future;
use std::pin::Pin;
use std::sync::RwLock;

use crate::error::{validate_scope, McpError};

/// A verified caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    id: String,
    scopes: Vec<String>,
}

impl Principal {
    /// A principal with an identifier and granted scopes. The
    /// scope `"*"` grants everything; grant it only to a caller
    /// you would trust with every tool, including future ones.
    pub fn new(id: impl Into<String>, scopes: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            id: id.into(),
            scopes: scopes.into_iter().map(Into::into).collect(),
        }
    }

    /// The local stdio caller. Defaults to every scope because the
    /// process already runs with the user's own permissions;
    /// narrow it with [`crate::McpServer::stdio_scopes`].
    pub fn local() -> Self {
        Self::new("stdio", ["*"])
    }

    /// An explicitly anonymous caller, with no scopes. Only items
    /// that require no scope are visible to it.
    pub fn anonymous() -> Self {
        Self::new("anonymous", Vec::<String>::new())
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn scopes(&self) -> &[String] {
        &self.scopes
    }

    /// Whether every required scope is granted.
    pub fn allows(&self, required: &[String]) -> bool {
        required.iter().all(|scope| {
            self.scopes
                .iter()
                .any(|granted| granted == "*" || granted == scope)
        })
    }
}

/// Credentials presented by a transport, before verification.
#[derive(Clone, Default)]
pub struct Credentials {
    /// The bearer token from `Authorization: Bearer ...`, if any.
    pub bearer_token: Option<String>,
    /// The client IP as text, when the transport knows it.
    pub client_ip: Option<String>,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the bearer token: Debug output ends up in
        // logs and panic messages.
        f.debug_struct("Credentials")
            .field(
                "bearer_token",
                &self.bearer_token.as_ref().map(|_| "[redacted]"),
            )
            .field("client_ip", &self.client_ip)
            .finish()
    }
}

/// Turns credentials into a principal. Return `Ok(None)` for
/// missing or invalid credentials; the endpoint answers 401
/// without saying which part failed.
///
/// Implement this over your own user or token store (Sanctum-style
/// personal access tokens, Passport OAuth tokens, an API key
/// table) to give each caller its own principal and scopes.
pub trait Authenticator: Send + Sync {
    fn authenticate<'a>(
        &'a self,
        credentials: &'a Credentials,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Principal>, McpError>> + Send + 'a>>;
}

/// Bearer tokens compared in constant time, each mapped to a
/// principal. Suitable for a small fixed set of machine callers;
/// for per-user tokens implement [`Authenticator`] over your store.
///
/// Tokens must be at least 16 characters. Generate them with a
/// password manager or `openssl rand -hex 32`; never reuse a
/// session cookie or a password.
#[derive(Default)]
pub struct BearerTokens {
    tokens: RwLock<Vec<(String, Principal)>>,
}

impl BearerTokens {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one token for a principal with the given scopes.
    pub fn add(
        &self,
        token: impl Into<String>,
        principal_id: impl Into<String>,
        scopes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<(), McpError> {
        let token = token.into();
        if token.len() < 16 || token.len() > 512 || token.chars().any(|c| c.is_control()) {
            return Err(McpError::invalid(
                "bearer token must be 16 to 512 characters without controls",
            ));
        }
        let principal_id = principal_id.into();
        if principal_id.is_empty() || principal_id.len() > 128 {
            return Err(McpError::invalid(
                "principal id must be 1 to 128 characters",
            ));
        }
        let principal = Principal::new(principal_id, scopes);
        for scope in principal.scopes() {
            validate_scope(scope)?;
        }
        let mut tokens = self.tokens.write().unwrap_or_else(|e| e.into_inner());
        if tokens.iter().any(|(existing, _)| existing == &token) {
            return Err(McpError::invalid("bearer token is already registered"));
        }
        if tokens.len() >= 10_000 {
            return Err(McpError::invalid("too many bearer tokens"));
        }
        tokens.push((token, principal));
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.tokens
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    /// Verify a presented token without early exit on mismatch.
    pub fn verify(&self, presented: &str) -> Option<Principal> {
        let tokens = self.tokens.read().unwrap_or_else(|e| e.into_inner());
        let mut found = None;
        for (token, principal) in tokens.iter() {
            if constant_time_eq(token.as_bytes(), presented.as_bytes()) {
                found = Some(principal.clone());
            }
        }
        found
    }
}

impl Authenticator for BearerTokens {
    fn authenticate<'a>(
        &'a self,
        credentials: &'a Credentials,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Principal>, McpError>> + Send + 'a>> {
        let principal = credentials
            .bearer_token
            .as_deref()
            .and_then(|token| self.verify(token));
        Box::pin(async move { Ok(principal) })
    }
}

/// An authenticator backed by a closure, for token stores that are
/// a lookup away. The closure receives the bearer token.
pub struct TokenLookup<F> {
    lookup: F,
}

impl<F> TokenLookup<F> {
    pub fn new(lookup: F) -> Self {
        Self { lookup }
    }
}

impl<F, Fut> Authenticator for TokenLookup<F>
where
    F: Fn(String) -> Fut + Send + Sync,
    Fut: Future<Output = Result<Option<Principal>, McpError>> + Send + 'static,
{
    fn authenticate<'a>(
        &'a self,
        credentials: &'a Credentials,
    ) -> Pin<Box<dyn Future<Output = Result<Option<Principal>, McpError>> + Send + 'a>> {
        match &credentials.bearer_token {
            Some(token) => Box::pin((self.lookup)(token.clone())),
            None => Box::pin(async { Ok(None) }),
        }
    }
}

/// Constant-time byte comparison. Length difference still leaks
/// through timing of the loop bound, which is the standard
/// accepted trade for token comparison.
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = (a.len() ^ b.len()) as u64;
    let len = a.len().max(b.len());
    for i in 0..len {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= u64::from(x ^ y);
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poisoned_token_lock_recovers_instead_of_panicking() {
        let tokens = BearerTokens::new();
        tokens
            .add("0123456789abcdef0123456789abcdef", "admin", ["admin"])
            .unwrap();
        // Poison the RwLock by panicking while holding the write guard.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = tokens.tokens.write().unwrap();
            panic!("poison the lock");
        }));
        assert!(tokens.verify("0123456789abcdef0123456789abcdef").is_some());
        assert!(!tokens.is_empty());
    }
}
