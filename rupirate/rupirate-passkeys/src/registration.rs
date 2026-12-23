//! The registration ceremony: options out, verified credential back.

use std::sync::Arc;

use serde_json::Value;

use crate::ceremony::{now_seconds, PendingRegistration};
use crate::config::RelyingParty;
use crate::credential::{validate_credential_name, Credentials, StoredCredential};
use crate::encoding;
use crate::error::PasskeyError;
use crate::options::RegistrationOptions;
use crate::verify;

/// Registering a new passkey for a signed-in account.
///
/// Registration proves the authenticator created a credential for
/// this relying party, this origin, and this session's challenge.
/// It does not log anyone in, and it should only run for an account
/// that has already authenticated some other way (password, or an
/// existing passkey), ideally behind a password confirmation for
/// sensitive accounts.
#[derive(Clone)]
pub struct Registration {
    rp: Arc<RelyingParty>,
}

impl Registration {
    pub(crate) fn new(rp: Arc<RelyingParty>) -> Self {
        Self { rp }
    }

    /// Build the options for `navigator.credentials.create()` and
    /// the pending ceremony to store in the session.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::InvalidInput`] when the options ask
    /// to weaken configured user verification, or exclude more
    /// credentials than a ceremony may carry.
    pub fn options(
        &self,
        options: RegistrationOptions,
    ) -> Result<(Value, PendingRegistration), PasskeyError> {
        options.build(&self.rp)
    }

    /// Verify the browser's response and return the credential to
    /// store. The pending ceremony must be the one taken from the
    /// session for this response; taking it is what makes the
    /// challenge single-use.
    ///
    /// `existing_credential_ids` is every credential ID already
    /// registered, across all accounts, so a credential can never
    /// be attached to two accounts. Your unique index on the
    /// credential ID is the concurrent backstop for the same rule.
    /// `current_count` is how many credentials this account holds,
    /// checked against the configured limit. `name` is the label
    /// the user gave this passkey.
    ///
    /// # Errors
    ///
    /// [`PasskeyError::ChallengeExpired`] for a missing, expired, or
    /// replayed challenge; [`PasskeyError::VerificationFailed`] for
    /// any check the response fails;
    /// [`PasskeyError::CredentialAlreadyRegistered`] and
    /// [`PasskeyError::CredentialLimitReached`] for the management
    /// rules.
    pub fn finish<'a>(
        &self,
        pending: PendingRegistration,
        response: &Value,
        existing_credential_ids: impl IntoIterator<Item = &'a str>,
        current_count: usize,
        name: &str,
    ) -> Result<StoredCredential, PasskeyError> {
        validate_credential_name(name)?;
        let credentials = Credentials::new(self.rp.max_credentials_per_user);
        credentials.ensure_capacity(current_count)?;
        let (challenge, user_handle) = pending.checked()?;
        verify::check_response_size(response)?;
        let response: verify::RegistrationResponse = serde_json::from_value(response.clone())
            .map_err(|_| PasskeyError::VerificationFailed("response_shape"))?;
        let credential_id = verify::checked_credential_id(
            &response.id,
            response.raw_id.as_deref(),
            &response.kind,
        )?;
        credentials.ensure_unique(&response.id, existing_credential_ids)?;
        let client_data = verify::verify_client_data(
            &response.response.client_data_json,
            "webauthn.create",
            &challenge,
            &self.rp,
        )?;
        let _ = client_data;
        let auth_data = verify::parse_attestation_object(&response.response.attestation_object)?;
        let parsed = verify::parse_auth_data(&auth_data, &self.rp, true)?;
        let attested = parsed.attested.ok_or(PasskeyError::VerificationFailed(
            "attested_credential_data_presence",
        ))?;
        if attested.credential_id != credential_id {
            return Err(PasskeyError::VerificationFailed("credential_id_mismatch"));
        }
        let stored = StoredCredential {
            id: response.id.clone(),
            user_handle: user_handle.as_str().to_owned(),
            algorithm: attested.algorithm,
            public_key: encoding::encode(&attested.public_key),
            sign_count: parsed.sign_count,
            transports: verify::clean_transports(response.response.transports),
            backup_eligible: parsed.backup_eligible,
            backup_state: parsed.backup_state,
            name: name.trim().to_owned(),
            created_at: now_seconds(),
            last_used_at: None,
        };
        stored.validate()?;
        Ok(stored)
    }
}
