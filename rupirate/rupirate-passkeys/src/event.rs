//! Audit events for passkey activity. IDs and handles only, never
//! key material or challenges. The application logs or dispatches
//! them; this package emits nothing on its own.

use crate::authentication::AuthenticatedPasskey;
use crate::credential::StoredCredential;

/// A passkey was registered for an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasskeyRegistered {
    /// The new credential's ID.
    pub credential_id: String,
    /// The account's opaque user handle.
    pub user_handle: String,
    /// The label the user gave the credential.
    pub name: String,
}

impl From<&StoredCredential> for PasskeyRegistered {
    fn from(credential: &StoredCredential) -> Self {
        Self {
            credential_id: credential.id.clone(),
            user_handle: credential.user_handle.clone(),
            name: credential.name.clone(),
        }
    }
}

/// A passkey login verified. Log it next to the session login it
/// produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasskeyAuthenticated {
    /// The credential that answered.
    pub credential_id: String,
    /// The account's opaque user handle.
    pub user_handle: String,
    /// Whether the user was verified, not merely present.
    pub user_verified: bool,
}

impl From<&AuthenticatedPasskey> for PasskeyAuthenticated {
    fn from(authenticated: &AuthenticatedPasskey) -> Self {
        Self {
            credential_id: authenticated.credential_id.clone(),
            user_handle: authenticated.user_handle.clone(),
            user_verified: authenticated.user_verified,
        }
    }
}

/// A signature counter regressed: the credential may be cloned.
/// Alert on this event; consider revoking the credential and
/// notifying the account owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasskeyCloneDetected {
    /// The credential whose counter regressed.
    pub credential_id: String,
    /// The account's opaque user handle, when known.
    pub user_handle: String,
}
