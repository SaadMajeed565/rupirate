//! Pending ceremonies: the server-side half of a challenge.
//!
//! A challenge is only worth anything if the server issued it, binds
//! it to this session, expires it, and accepts it once. The pending
//! ceremony is that record. Store it in the session with
//! [`store`](PendingRegistration::store) when you send the options,
//! and [`take`](PendingRegistration::take) it back when the response
//! arrives: taking removes it, so the same response can never be
//! replayed, even when verification fails.

use std::time::{SystemTime, UNIX_EPOCH};

use laravel::session::Session;
use rand::RngCore;
use serde::{Deserialize, Serialize};

use crate::credential::UserHandle;
use crate::encoding;
use crate::error::PasskeyError;

pub(crate) fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn new_challenge() -> Vec<u8> {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    bytes.to_vec()
}

/// A registration ceremony waiting for the authenticator's answer.
/// Bound to one account's user handle, so a response created for a
/// different account cannot be finished into this session.
#[derive(Clone, Serialize, Deserialize)]
pub struct PendingRegistration {
    challenge: String,
    user_handle: String,
    expires_at: u64,
}

impl PendingRegistration {
    pub(crate) fn new(challenge: &[u8], user_handle: &UserHandle, ttl_seconds: u64) -> Self {
        Self {
            challenge: encoding::encode(challenge),
            user_handle: user_handle.as_str().to_owned(),
            expires_at: now_seconds().saturating_add(ttl_seconds),
        }
    }

    /// The session key this ceremony is stored under.
    pub const SESSION_KEY: &'static str = "passkeys.registration";

    /// Keep the ceremony in the session until the response arrives.
    pub fn store(&self, session: &Session) {
        session.put(Self::SESSION_KEY, self);
    }

    /// Remove and return the pending ceremony, if any. Removal is
    /// what makes the challenge single-use: call this before
    /// verifying, and a failed or replayed response cannot try the
    /// same challenge again.
    #[must_use]
    pub fn take(session: &Session) -> Option<Self> {
        session.pull(Self::SESSION_KEY)
    }

    /// Serialize for a store of your own instead of the session.
    /// The value is a bearer secret for the ceremony window: keep
    /// it server-side, never in a cookie the client can replay.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::InvalidInput`] if serialization
    /// fails, which it does not for this shape.
    pub fn to_json(&self) -> Result<String, PasskeyError> {
        serde_json::to_string(self)
            .map_err(|_| PasskeyError::InvalidInput("ceremony could not be stored".to_owned()))
    }

    /// Read back a ceremony stored with
    /// [`to_json`](PendingRegistration::to_json).
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::ChallengeExpired`] for anything that
    /// is not a well-formed pending registration.
    pub fn from_json(json: &str) -> Result<Self, PasskeyError> {
        if json.len() > 4096 {
            return Err(PasskeyError::ChallengeExpired);
        }
        let pending: Self =
            serde_json::from_str(json).map_err(|_| PasskeyError::ChallengeExpired)?;
        pending.checked()?;
        Ok(pending)
    }

    pub(crate) fn checked(&self) -> Result<(Vec<u8>, UserHandle), PasskeyError> {
        check_expiry(self.expires_at)?;
        let challenge = encoding::decode(&self.challenge, 64)
            .filter(|bytes| bytes.len() == 32)
            .ok_or(PasskeyError::ChallengeExpired)?;
        let user_handle = UserHandle::from_stored(self.user_handle.clone())
            .map_err(|_| PasskeyError::ChallengeExpired)?;
        Ok((challenge, user_handle))
    }
}

/// An authentication ceremony waiting for the authenticator's
/// answer. An empty allowed list means a discoverable login: any
/// credential for this relying party may answer, and the account is
/// identified by the credential that does.
#[derive(Clone, Serialize, Deserialize)]
pub struct PendingAuthentication {
    challenge: String,
    allowed_credential_ids: Vec<String>,
    expires_at: u64,
}

impl PendingAuthentication {
    pub(crate) fn new(
        challenge: &[u8],
        allowed_credential_ids: Vec<String>,
        ttl_seconds: u64,
    ) -> Self {
        Self {
            challenge: encoding::encode(challenge),
            allowed_credential_ids,
            expires_at: now_seconds().saturating_add(ttl_seconds),
        }
    }

    /// The session key this ceremony is stored under.
    pub const SESSION_KEY: &'static str = "passkeys.authentication";

    /// Keep the ceremony in the session until the response arrives.
    pub fn store(&self, session: &Session) {
        session.put(Self::SESSION_KEY, self);
    }

    /// Remove and return the pending ceremony, if any. Removal is
    /// what makes the challenge single-use.
    #[must_use]
    pub fn take(session: &Session) -> Option<Self> {
        session.pull(Self::SESSION_KEY)
    }

    /// Serialize for a store of your own instead of the session.
    /// Keep it server-side, never in a cookie the client can replay.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::InvalidInput`] if serialization
    /// fails, which it does not for this shape.
    pub fn to_json(&self) -> Result<String, PasskeyError> {
        serde_json::to_string(self)
            .map_err(|_| PasskeyError::InvalidInput("ceremony could not be stored".to_owned()))
    }

    /// Read back a ceremony stored with
    /// [`to_json`](PendingAuthentication::to_json).
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::ChallengeExpired`] for anything that
    /// is not a well-formed pending authentication.
    pub fn from_json(json: &str) -> Result<Self, PasskeyError> {
        if json.len() > 65_536 {
            return Err(PasskeyError::ChallengeExpired);
        }
        let pending: Self =
            serde_json::from_str(json).map_err(|_| PasskeyError::ChallengeExpired)?;
        pending.checked()?;
        Ok(pending)
    }

    /// Whether this ceremony was discoverable (no allowed list).
    #[must_use]
    pub fn is_discoverable(&self) -> bool {
        self.allowed_credential_ids.is_empty()
    }

    pub(crate) fn checked(&self) -> Result<Vec<u8>, PasskeyError> {
        check_expiry(self.expires_at)?;
        let challenge = encoding::decode(&self.challenge, 64)
            .filter(|bytes| bytes.len() == 32)
            .ok_or(PasskeyError::ChallengeExpired)?;
        if self.allowed_credential_ids.len() > 100
            || self
                .allowed_credential_ids
                .iter()
                .any(|id| encoding::decode(id, 1023).is_none_or(|bytes| bytes.is_empty()))
        {
            return Err(PasskeyError::ChallengeExpired);
        }
        Ok(challenge)
    }

    pub(crate) fn allows(&self, credential_id: &str) -> bool {
        self.allowed_credential_ids.is_empty()
            || self
                .allowed_credential_ids
                .iter()
                .any(|id| id == credential_id)
    }
}

/// A pending ceremony is valid only inside a real challenge
/// window: not expired, and not dated so far ahead that it
/// outlives the configured TTL ceiling (3600s) plus clock skew.
/// A far-future expiry restored from storage is corrupted state,
/// not a long-lived challenge.
fn check_expiry(expires_at: u64) -> Result<(), PasskeyError> {
    let now = now_seconds();
    if now >= expires_at || expires_at > now.saturating_add(3600 + 60) {
        return Err(PasskeyError::ChallengeExpired);
    }
    Ok(())
}

impl std::fmt::Debug for PendingRegistration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The challenge is a bearer value for the ceremony
        // window; it never belongs in a log line.
        f.debug_struct("PendingRegistration")
            .field("challenge", &"[redacted]")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for PendingAuthentication {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingAuthentication")
            .field("challenge", &"[redacted]")
            .field("allowed_credential_ids", &self.allowed_credential_ids.len())
            .field("expires_at", &self.expires_at)
            .finish()
    }
}
