//! Stored credentials and the rules around them. The application
//! owns the database table; this module owns the shape of a row and
//! every check that must hold for it, whoever stored it.

use std::collections::HashMap;
use std::sync::Mutex;

use rand::RngCore;
use serde::{Deserialize, Serialize};

use crate::encoding;
use crate::error::PasskeyError;

/// The signature algorithms this package requests and accepts.
///
/// ES256 is what platform passkeys (Apple, Google, Windows Hello)
/// create; Ed25519 covers security keys that offer it. RS256 is not
/// requested, so no credential this package registers can use it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Algorithm {
    /// ECDSA over NIST P-256 with SHA-256 (COSE -7).
    #[serde(rename = "ES256")]
    Es256,
    /// Ed25519 (COSE -8).
    #[serde(rename = "EdDSA")]
    EdDsa,
}

impl Algorithm {
    /// The COSE algorithm identifier.
    #[must_use]
    pub fn cose_id(self) -> i64 {
        match self {
            Self::Es256 => -7,
            Self::EdDsa => -8,
        }
    }

    /// The exact public-key byte length stored for this algorithm:
    /// an uncompressed P-256 point, or a raw Ed25519 key.
    pub(crate) fn public_key_len(self) -> usize {
        match self {
            Self::Es256 => 65,
            Self::EdDsa => 32,
        }
    }
}

/// The opaque handle an authenticator stores for an account.
///
/// Generate one per account with [`UserHandle::generate`] and store
/// it next to the user. Never derive it from an email address, a
/// user ID, or anything else guessable or identifying: the handle
/// lives on the authenticator, is returned during discoverable
/// login, and must reveal nothing about who the account belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UserHandle(String);

impl UserHandle {
    /// A fresh random handle: 32 bytes from the operating system
    /// CSPRNG, base64url encoded.
    #[must_use]
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        rand::rng().fill_bytes(&mut bytes);
        Self(encoding::encode(&bytes))
    }

    /// Wrap a handle read back from storage.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::InvalidInput`] when the value is not
    /// base64url of 16 to 64 bytes. WebAuthn allows 1 to 64; this
    /// package requires at least 16 so a handle is never guessable.
    pub fn from_stored(value: impl Into<String>) -> Result<Self, PasskeyError> {
        let value = value.into();
        match encoding::decode(&value, 64) {
            Some(bytes) if bytes.len() >= 16 => Ok(Self(value)),
            _ => Err(PasskeyError::InvalidInput(
                "user handle must be base64url of 16 to 64 random bytes".to_owned(),
            )),
        }
    }

    /// The base64url spelling, as stored and as sent to the browser.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One registered passkey, as the application stores it.
///
/// Serialize it into a database row (one column per field, or one
/// JSON column) with a unique index on `id`: credential IDs are
/// globally unique across accounts, and the index is what makes
/// that true under concurrency. [`validate`](StoredCredential::validate)
/// re-checks every field, so a tampered or half-written row fails
/// closed instead of verifying against attacker-chosen key material.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredCredential {
    /// The credential ID, base64url. Globally unique.
    pub id: String,
    /// The account's opaque [`UserHandle`], base64url.
    pub user_handle: String,
    /// The signature algorithm of the public key.
    pub algorithm: Algorithm,
    /// The public key, base64url: an uncompressed P-256 point for
    /// ES256, a raw Ed25519 key for EdDSA.
    pub public_key: String,
    /// The last signature counter the authenticator reported. Zero
    /// for synced passkeys, which do not maintain one.
    pub sign_count: u32,
    /// Transports the authenticator reported (`internal`, `hybrid`,
    /// `usb`, `nfc`, `ble`), as hints for future ceremonies.
    pub transports: Vec<String>,
    /// Whether the credential may be backed up (synced passkey).
    pub backup_eligible: bool,
    /// Whether the credential was backed up at last use.
    pub backup_state: bool,
    /// A label the user gave this passkey, such as "iPhone".
    pub name: String,
    /// Registration time, seconds since the Unix epoch.
    pub created_at: u64,
    /// Last successful authentication, seconds since the epoch.
    pub last_used_at: Option<u64>,
}

/// Transports WebAuthn defines. Anything else is refused at
/// registration and on stored rows, so the column cannot become a
/// free-text channel back into a ceremony.
pub(crate) const KNOWN_TRANSPORTS: [&str; 6] =
    ["usb", "nfc", "ble", "internal", "hybrid", "smart-card"];

impl StoredCredential {
    /// Re-check every field of a stored row.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::VerificationFailed`] when the row is
    /// malformed. The application should treat that as a corrupt
    /// credential, never as a login.
    pub fn validate(&self) -> Result<(), PasskeyError> {
        let bad = || PasskeyError::VerificationFailed("stored_credential_malformed");
        match encoding::decode(&self.id, 1023) {
            Some(bytes) if !bytes.is_empty() => {}
            _ => return Err(bad()),
        }
        UserHandle::from_stored(self.user_handle.clone()).map_err(|_| bad())?;
        match encoding::decode(&self.public_key, 65) {
            Some(bytes) if bytes.len() == self.algorithm.public_key_len() => {
                if self.algorithm == Algorithm::Es256 && bytes[0] != 0x04 {
                    return Err(bad());
                }
            }
            _ => return Err(bad()),
        }
        if self.transports.len() > KNOWN_TRANSPORTS.len()
            || self
                .transports
                .iter()
                .any(|t| !KNOWN_TRANSPORTS.contains(&t.as_str()))
        {
            return Err(bad());
        }
        if self.backup_state && !self.backup_eligible {
            return Err(bad());
        }
        validate_credential_name(&self.name).map_err(|_| bad())?;
        Ok(())
    }

    pub(crate) fn public_key_bytes(&self) -> Vec<u8> {
        encoding::decode(&self.public_key, 65).unwrap_or_default()
    }
}

/// Check a user-chosen credential label.
///
/// # Errors
///
/// Returns [`PasskeyError::InvalidInput`] for an empty, overlong, or
/// control-character name.
pub fn validate_credential_name(name: &str) -> Result<(), PasskeyError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 64 || trimmed.chars().any(char::is_control) {
        return Err(PasskeyError::InvalidInput(
            "credential name must be 1 to 64 bytes with no control characters".to_owned(),
        ));
    }
    Ok(())
}

/// The credential-management rules, as their own concept: uniqueness,
/// capacity, and naming. Storage stays with the application; these
/// checks are the same whoever stores the rows.
#[derive(Debug, Clone, Copy)]
pub struct Credentials {
    max_per_user: usize,
}

impl Credentials {
    pub(crate) fn new(max_per_user: usize) -> Self {
        Self { max_per_user }
    }

    /// Refuse a credential ID that is already registered anywhere.
    /// Pass every existing ID, not just this account's: a credential
    /// belongs to exactly one account.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::CredentialAlreadyRegistered`].
    pub fn ensure_unique<'a>(
        &self,
        credential_id: &str,
        existing_ids: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), PasskeyError> {
        if existing_ids.into_iter().any(|id| id == credential_id) {
            return Err(PasskeyError::CredentialAlreadyRegistered);
        }
        Ok(())
    }

    /// Refuse registration past the configured per-account limit.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::CredentialLimitReached`].
    pub fn ensure_capacity(&self, current_count: usize) -> Result<(), PasskeyError> {
        if current_count >= self.max_per_user {
            return Err(PasskeyError::CredentialLimitReached);
        }
        Ok(())
    }

    /// Rename a credential, validating the new label.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::InvalidInput`] for a bad label.
    pub fn rename(
        &self,
        credential: &mut StoredCredential,
        name: &str,
    ) -> Result<(), PasskeyError> {
        validate_credential_name(name)?;
        credential.name = name.trim().to_owned();
        Ok(())
    }
}

/// An in-memory credential store for tests and demos.
///
/// It enforces the same global-uniqueness rule a database unique
/// index would. It is not production storage: it loses everything
/// on restart and shares nothing between processes.
#[derive(Debug, Default)]
pub struct MemoryCredentials {
    rows: Mutex<HashMap<String, StoredCredential>>,
}

impl MemoryCredentials {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert a credential, refusing a duplicate ID.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::CredentialAlreadyRegistered`] or a
    /// malformed-row error from
    /// [`StoredCredential::validate`].
    pub fn insert(&self, credential: StoredCredential) -> Result<(), PasskeyError> {
        credential.validate()?;
        let mut rows = self.rows.lock().unwrap_or_else(|e| e.into_inner());
        if rows.contains_key(&credential.id) {
            return Err(PasskeyError::CredentialAlreadyRegistered);
        }
        rows.insert(credential.id.clone(), credential);
        Ok(())
    }

    /// One credential by ID.
    #[must_use]
    pub fn get(&self, credential_id: &str) -> Option<StoredCredential> {
        self.rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(credential_id)
            .cloned()
    }

    /// Every credential belonging to one account.
    #[must_use]
    pub fn for_user(&self, user_handle: &UserHandle) -> Vec<StoredCredential> {
        self.rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|row| row.user_handle == user_handle.as_str())
            .cloned()
            .collect()
    }

    /// Replace a row after authentication (counter, backup state,
    /// last use). The ID, user handle, algorithm, public key,
    /// backup eligibility, and creation time may not change, and
    /// the counter may not rewind: an update is bookkeeping for
    /// the same credential, never a key swap.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::UnknownCredential`] when no such row
    /// exists, or a malformed-row error.
    pub fn update(&self, credential: StoredCredential) -> Result<(), PasskeyError> {
        credential.validate()?;
        let mut rows = self.rows.lock().unwrap_or_else(|e| e.into_inner());
        match rows.get(&credential.id) {
            Some(existing)
                if existing.user_handle == credential.user_handle
                    && existing.algorithm == credential.algorithm
                    && existing.public_key == credential.public_key
                    && existing.backup_eligible == credential.backup_eligible
                    && existing.created_at == credential.created_at
                    && (existing.sign_count == 0
                        || credential.sign_count > existing.sign_count) =>
            {
                rows.insert(credential.id.clone(), credential);
                Ok(())
            }
            _ => Err(PasskeyError::UnknownCredential),
        }
    }

    /// Remove a credential. Returns whether one existed. The
    /// application checks ownership before calling this.
    pub fn remove(&self, credential_id: &str) -> bool {
        self.rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(credential_id)
            .is_some()
    }
}
