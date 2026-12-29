//! The authentication ceremony: options out, verified account back.
//! Logging the session in stays with the framework guard.

use std::sync::Arc;

use serde_json::Value;

use crate::ceremony::{now_seconds, PendingAuthentication};
use crate::config::RelyingParty;
use crate::credential::StoredCredential;
use crate::encoding;
use crate::error::PasskeyError;
use crate::options::AuthenticationOptions;
use crate::verify;

/// A verified passkey login, ready for the application to turn into
/// a session.
///
/// Persist [`updated_credential`](AuthenticatedPasskey::updated_credential)
/// (the signature counter and backup state moved) and only then log
/// the account in with the framework guard:
///
/// ```ignore
/// let authenticated = passkeys.authentication().finish(pending, &response, &stored)?;
/// credentials.update(authenticated.updated_credential.clone())?;
/// let user = users.find_by_handle(&authenticated.user_handle).await?;
/// auth.login(&user).await?;
/// ```
///
/// That composition is deliberate: this package proves who holds
/// the passkey, the framework guard owns the session, and
/// `rupirate-fortify` flows (distributed login budgets, the
/// two-factor gate over the framework challenge) compose around
/// both instead of being duplicated here.
#[derive(Debug, Clone)]
pub struct AuthenticatedPasskey {
    /// The credential that answered.
    pub credential_id: String,
    /// The account's opaque user handle. Look the account up by
    /// this, never by anything the browser sent.
    pub user_handle: String,
    /// Whether the authenticator verified the user (PIN or
    /// biometric), not merely presence.
    pub user_verified: bool,
    /// The stored row with counter, backup state, and last use
    /// updated. Persist it before logging in.
    pub updated_credential: StoredCredential,
}

/// Authenticating with a registered passkey, discoverable or
/// restricted to one account's credentials.
#[derive(Clone)]
pub struct Authentication {
    rp: Arc<RelyingParty>,
}

impl Authentication {
    pub(crate) fn new(rp: Arc<RelyingParty>) -> Self {
        Self { rp }
    }

    /// Build the options for `navigator.credentials.get()` and the
    /// pending ceremony to store in the session.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::InvalidInput`] when the options ask
    /// to weaken configured user verification.
    pub fn options(
        &self,
        options: AuthenticationOptions,
    ) -> Result<(Value, PendingAuthentication), PasskeyError> {
        options.build(&self.rp)
    }

    /// The credential ID a response claims, so the application can
    /// load the stored row to verify against. This is a lookup key,
    /// not proof of anything; [`finish`](Authentication::finish)
    /// does the proving.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::VerificationFailed`] when the
    /// response shape or ID encoding is malformed.
    pub fn credential_id(response: &Value) -> Result<String, PasskeyError> {
        verify::check_response_size(response)?;
        let parsed: verify::AuthenticationResponse = serde_json::from_value(response.clone())
            .map_err(|_| PasskeyError::VerificationFailed("response_shape"))?;
        verify::checked_credential_id(&parsed.id, parsed.raw_id.as_deref(), &parsed.kind)?;
        Ok(parsed.id)
    }

    /// Verify the browser's response against the stored credential
    /// the application loaded for it.
    ///
    /// Every check fails closed: single-use unexpired challenge,
    /// exact origin, RP ID hash, user presence and (when required)
    /// verification, signature over the authenticator data and
    /// client data hash, user-handle agreement, and a signature
    /// counter that never goes backwards. A regressed counter is
    /// [`PasskeyError::CloneDetected`], not a retryable failure.
    ///
    /// # Errors
    ///
    /// See [`PasskeyError`]. Answer the browser with
    /// [`PasskeyError::public_message`], never the reason code.
    pub fn finish(
        &self,
        pending: PendingAuthentication,
        response: &Value,
        stored: &StoredCredential,
    ) -> Result<AuthenticatedPasskey, PasskeyError> {
        stored.validate()?;
        let challenge = pending.checked()?;
        verify::check_response_size(response)?;
        let response: verify::AuthenticationResponse = serde_json::from_value(response.clone())
            .map_err(|_| PasskeyError::VerificationFailed("response_shape"))?;
        verify::checked_credential_id(&response.id, response.raw_id.as_deref(), &response.kind)?;
        if response.id != stored.id {
            return Err(PasskeyError::UnknownCredential);
        }
        if !pending.allows(&response.id) {
            return Err(PasskeyError::UnknownCredential);
        }
        let client_data = verify::verify_client_data(
            &response.response.client_data_json,
            "webauthn.get",
            &challenge,
            &self.rp,
        )?;
        let auth_data = encoding::decode(&response.response.authenticator_data, 16 * 1024)
            .ok_or(PasskeyError::VerificationFailed("auth_data_encoding"))?;
        let parsed = verify::parse_auth_data(&auth_data, &self.rp, false)?;
        // The user handle, when the authenticator returns one, must
        // be the account this credential belongs to. It identifies
        // the account in discoverable login, so a mismatch is a
        // refusal, never a hint to log someone else in.
        if let Some(handle) = &response.response.user_handle {
            if !handle.is_empty() && handle != &stored.user_handle {
                return Err(PasskeyError::VerificationFailed("user_handle_mismatch"));
            }
        }
        // Backup eligibility is a property of the credential: a
        // device-bound credential that suddenly claims to be
        // backup-eligible (or the reverse) is not the credential
        // that registered, whatever the signature says.
        if parsed.backup_eligible != stored.backup_eligible {
            return Err(PasskeyError::VerificationFailed(
                "backup_eligibility_changed",
            ));
        }
        verify::verify_signature(
            stored.algorithm,
            &stored.public_key_bytes(),
            &auth_data,
            &client_data,
            &response.response.signature,
        )?;
        // Clone detection. Synced passkeys report zero forever and
        // are exempt by necessity; a counter that ever moved must
        // keep moving forward.
        if (stored.sign_count > 0 || parsed.sign_count > 0)
            && parsed.sign_count <= stored.sign_count
        {
            return Err(PasskeyError::CloneDetected {
                credential_id: stored.id.clone(),
            });
        }
        let mut updated = stored.clone();
        updated.sign_count = parsed.sign_count;
        updated.backup_eligible = parsed.backup_eligible;
        updated.backup_state = parsed.backup_state;
        updated.last_used_at = Some(now_seconds());
        updated.validate()?;
        Ok(AuthenticatedPasskey {
            credential_id: stored.id.clone(),
            user_handle: stored.user_handle.clone(),
            user_verified: parsed.user_verified,
            updated_credential: updated,
        })
    }
}
