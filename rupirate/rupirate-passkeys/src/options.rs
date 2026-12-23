//! Ceremony options: what the browser hands to
//! `navigator.credentials.create()` and `.get()`.
//!
//! Builders produce the exact WebAuthn JSON shape (challenge and IDs
//! base64url) plus the pending ceremony to store server-side. The
//! frontend converts the base64url fields to `ArrayBuffer`s; the
//! documentation shows the few lines that takes.

use serde_json::{json, Value};

use crate::ceremony::{new_challenge, PendingAuthentication, PendingRegistration};
use crate::config::{RelyingParty, UserVerification};
use crate::credential::{Algorithm, StoredCredential, UserHandle};
use crate::encoding;
use crate::error::PasskeyError;

/// The account a passkey is being registered for, as the
/// authenticator sees it. `name` is typically the email or username
/// shown in the passkey picker; `display_name` is the human name.
/// Neither is a secret, and neither is the user handle.
#[derive(Debug, Clone)]
pub struct PasskeyUser {
    handle: UserHandle,
    name: String,
    display_name: String,
}

impl PasskeyUser {
    /// # Errors
    ///
    /// Returns [`PasskeyError::InvalidInput`] for an empty, overlong,
    /// or control-character name.
    pub fn new(
        handle: UserHandle,
        name: impl Into<String>,
        display_name: impl Into<String>,
    ) -> Result<Self, PasskeyError> {
        let name = name.into();
        let display_name = display_name.into();
        for value in [&name, &display_name] {
            if value.trim().is_empty() || value.len() > 128 || value.chars().any(char::is_control) {
                return Err(PasskeyError::InvalidInput(
                    "passkey user name and display name must be 1 to 128 bytes with no control characters"
                        .to_owned(),
                ));
            }
        }
        Ok(Self {
            handle,
            name,
            display_name,
        })
    }

    #[must_use]
    pub fn handle(&self) -> &UserHandle {
        &self.handle
    }
}

/// Builds registration options. Defaults are the passkey defaults:
/// discoverable credential required, user verification from
/// configuration, attestation `none`, ES256 and Ed25519 offered.
#[derive(Debug, Clone)]
pub struct RegistrationOptions {
    user: PasskeyUser,
    exclude_credential_ids: Vec<String>,
    timeout_ms: Option<u64>,
    resident_key_required: bool,
    user_verification: Option<UserVerification>,
    authenticator_attachment: Option<&'static str>,
}

impl RegistrationOptions {
    #[must_use]
    pub fn new(user: PasskeyUser) -> Self {
        Self {
            user,
            exclude_credential_ids: Vec::new(),
            timeout_ms: None,
            resident_key_required: true,
            user_verification: None,
            authenticator_attachment: None,
        }
    }

    /// The account's existing credentials, so the authenticator
    /// refuses to create a duplicate on the same device. Pass every
    /// credential the account holds.
    #[must_use]
    pub fn exclude_existing(mut self, existing: &[StoredCredential]) -> Self {
        self.exclude_credential_ids = existing.iter().map(|row| row.id.clone()).collect();
        self
    }

    /// Override the ceremony timeout for this registration.
    #[must_use]
    pub fn timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = Some(timeout_ms);
        self
    }

    /// Allow a non-discoverable credential. Discoverable is what
    /// makes passwordless login without a username work, so this is
    /// only for second-factor credentials next to a password.
    #[must_use]
    pub fn resident_key_preferred(mut self) -> Self {
        self.resident_key_required = false;
        self
    }

    /// Ask for a specific user-verification level. It may strengthen
    /// the configured level, never weaken it: asking for `preferred`
    /// while configuration requires verification is an error when
    /// the options are built.
    #[must_use]
    pub fn user_verification(mut self, verification: UserVerification) -> Self {
        self.user_verification = Some(verification);
        self
    }

    /// Only platform authenticators (this device's passkeys).
    #[must_use]
    pub fn platform_only(mut self) -> Self {
        self.authenticator_attachment = Some("platform");
        self
    }

    /// Only roaming authenticators (security keys).
    #[must_use]
    pub fn cross_platform_only(mut self) -> Self {
        self.authenticator_attachment = Some("cross-platform");
        self
    }

    pub(crate) fn build(
        self,
        rp: &RelyingParty,
    ) -> Result<(Value, PendingRegistration), PasskeyError> {
        let verification = resolve_verification(rp, self.user_verification)?;
        check_timeout(self.timeout_ms)?;
        if self
            .exclude_credential_ids
            .iter()
            .any(|id| encoding::decode(id, 1023).is_none_or(|bytes| bytes.is_empty()))
        {
            return Err(PasskeyError::InvalidInput(
                "excluded credential IDs must be base64url".to_owned(),
            ));
        }
        if self.exclude_credential_ids.len() > 100 {
            return Err(PasskeyError::InvalidInput(
                "too many existing credentials to exclude".to_owned(),
            ));
        }
        let challenge = new_challenge();
        let mut selection = json!({
            "residentKey": if self.resident_key_required { "required" } else { "preferred" },
            "requireResidentKey": self.resident_key_required,
            "userVerification": verification.as_str(),
        });
        if let Some(attachment) = self.authenticator_attachment {
            selection["authenticatorAttachment"] = json!(attachment);
        }
        let options = json!({
            "challenge": encoding::encode(&challenge),
            "rp": { "id": rp.rp_id, "name": rp.rp_name },
            "user": {
                "id": self.user.handle.as_str(),
                "name": self.user.name,
                "displayName": self.user.display_name,
            },
            "pubKeyCredParams": [
                { "type": "public-key", "alg": Algorithm::Es256.cose_id() },
                { "type": "public-key", "alg": Algorithm::EdDsa.cose_id() },
            ],
            "timeout": self.timeout_ms.unwrap_or(rp.timeout_ms),
            "attestation": "none",
            "excludeCredentials": self.exclude_credential_ids.iter().map(|id| json!({
                "type": "public-key",
                "id": id,
            })).collect::<Vec<_>>(),
            "authenticatorSelection": selection,
        });
        let pending =
            PendingRegistration::new(&challenge, &self.user.handle, rp.challenge_ttl_seconds);
        Ok((options, pending))
    }
}

/// Builds authentication options. Discoverable by default: the
/// browser offers the account's passkeys for this site and the
/// credential identifies the account. Use
/// [`allow_credentials`](AuthenticationOptions::allow_credentials)
/// when the account is already known, such as a second-factor step
/// after a password.
#[derive(Debug, Clone, Default)]
pub struct AuthenticationOptions {
    allow_credential_ids: Vec<String>,
    transports: Vec<(String, Vec<String>)>,
    timeout_ms: Option<u64>,
    user_verification: Option<UserVerification>,
}

impl AuthenticationOptions {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Restrict the ceremony to these credentials. An answer from
    /// any other credential is refused, even a valid one.
    #[must_use]
    pub fn allow_credentials(mut self, credentials: &[StoredCredential]) -> Self {
        self.allow_credential_ids = credentials.iter().map(|row| row.id.clone()).collect();
        self.transports = credentials
            .iter()
            .map(|row| (row.id.clone(), row.transports.clone()))
            .collect();
        self
    }

    /// Override the ceremony timeout for this login.
    #[must_use]
    pub fn timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = Some(timeout_ms);
        self
    }

    /// Ask for a specific user-verification level. It may strengthen
    /// the configured level, never weaken it.
    #[must_use]
    pub fn user_verification(mut self, verification: UserVerification) -> Self {
        self.user_verification = Some(verification);
        self
    }

    pub(crate) fn build(
        self,
        rp: &RelyingParty,
    ) -> Result<(Value, PendingAuthentication), PasskeyError> {
        let verification = resolve_verification(rp, self.user_verification)?;
        check_timeout(self.timeout_ms)?;
        if self
            .allow_credential_ids
            .iter()
            .any(|id| encoding::decode(id, 1023).is_none_or(|bytes| bytes.is_empty()))
        {
            return Err(PasskeyError::InvalidInput(
                "allowed credential IDs must be base64url".to_owned(),
            ));
        }
        if self.allow_credential_ids.len() > 100 {
            return Err(PasskeyError::InvalidInput(
                "too many credentials to allow".to_owned(),
            ));
        }
        let challenge = new_challenge();
        let allow: Vec<Value> = self
            .allow_credential_ids
            .iter()
            .map(|id| {
                // Stored rows are re-checked here: only known
                // transport hints reach the ceremony JSON, so a
                // tampered row cannot inject arbitrary strings
                // into the browser options.
                let transports: Vec<String> = self
                    .transports
                    .iter()
                    .find(|(row_id, _)| row_id == id)
                    .map(|(_, transports)| {
                        transports
                            .iter()
                            .filter(|t| crate::credential::KNOWN_TRANSPORTS.contains(&t.as_str()))
                            .take(6)
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                let mut entry = json!({ "type": "public-key", "id": id });
                if !transports.is_empty() {
                    entry["transports"] = json!(transports);
                }
                entry
            })
            .collect();
        let options = json!({
            "challenge": encoding::encode(&challenge),
            "timeout": self.timeout_ms.unwrap_or(rp.timeout_ms),
            "rpId": rp.rp_id,
            "allowCredentials": allow,
            "userVerification": verification.as_str(),
        });
        let pending = PendingAuthentication::new(
            &challenge,
            self.allow_credential_ids,
            rp.challenge_ttl_seconds,
        );
        Ok((options, pending))
    }
}

/// A per-ceremony timeout override stays inside the range
/// configuration validation enforces: a ceremony cannot be
/// weakened to no timeout, or stretched past the challenge TTL
/// ceiling, by a builder call.
fn check_timeout(timeout_ms: Option<u64>) -> Result<(), PasskeyError> {
    match timeout_ms {
        Some(timeout) if !(5_000..=600_000).contains(&timeout) => Err(PasskeyError::InvalidInput(
            "timeout_ms must be between 5000 and 600000".to_owned(),
        )),
        _ => Ok(()),
    }
}

fn resolve_verification(
    rp: &RelyingParty,
    requested: Option<UserVerification>,
) -> Result<UserVerification, PasskeyError> {
    match (rp.user_verification, requested) {
        (UserVerification::Required, Some(UserVerification::Preferred)) => {
            Err(PasskeyError::InvalidInput(
                "user verification is required by configuration and cannot be weakened per ceremony"
                    .to_owned(),
            ))
        }
        (_, Some(requested)) => Ok(requested),
        (configured, None) => Ok(configured),
    }
}
