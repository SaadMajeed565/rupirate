//! Why a passkey ceremony was refused.

use std::fmt;

/// Why a passkey ceremony was refused.
///
/// [`VerificationFailed`](PasskeyError::VerificationFailed) carries a
/// short reason code for your logs. Never return it to the browser:
/// which check failed is exactly what an attacker probing the
/// endpoint wants to learn. Answer the browser with
/// [`public_message`](PasskeyError::public_message) instead, which is
/// the same for every verification failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasskeyError {
    /// No relying party is configured (`PASSKEYS_RP_ID` and
    /// `PASSKEYS_ORIGINS` are unset), so ceremonies fail closed.
    NotConfigured,
    /// The configuration is unsafe or inconsistent. The message
    /// names the setting, never a secret.
    InvalidConfiguration(String),
    /// Caller input did not pass validation: a user name, a
    /// credential name, a user handle. The message names the rule.
    InvalidInput(String),
    /// No ceremony is pending in this session, it expired, or it was
    /// already consumed. Challenges are single-use, so a replayed
    /// response lands here. Start the ceremony again.
    ChallengeExpired,
    /// The authenticator response did not verify: wrong origin,
    /// wrong challenge, bad signature, missing user verification, or
    /// malformed data. The reason code is for logs only.
    VerificationFailed(&'static str),
    /// The authenticator offered an algorithm this package does not
    /// accept. Only ES256 and Ed25519 are requested or accepted.
    UnsupportedAlgorithm,
    /// This credential is already registered, to this account or
    /// another. Credential IDs are globally unique.
    CredentialAlreadyRegistered,
    /// The account already holds the configured maximum number of
    /// credentials.
    CredentialLimitReached,
    /// The credential in the response is not one the application
    /// knows, or not one this ceremony allowed.
    UnknownCredential,
    /// The signature counter went backwards, which means the
    /// credential may have been cloned. The login is refused.
    /// Alert on this; do not retry silently.
    CloneDetected {
        /// The credential whose counter regressed.
        credential_id: String,
    },
}

impl PasskeyError {
    /// The message safe to show the browser. Identical for every
    /// verification failure, so it cannot be used as an oracle.
    #[must_use]
    pub fn public_message(&self) -> &'static str {
        match self {
            Self::NotConfigured | Self::InvalidConfiguration(_) => {
                "Passkeys are not available right now."
            }
            Self::InvalidInput(_) => "That passkey request was not valid.",
            Self::ChallengeExpired => "That passkey request expired. Please try again.",
            Self::VerificationFailed(_)
            | Self::UnsupportedAlgorithm
            | Self::UnknownCredential
            | Self::CloneDetected { .. } => "That passkey could not be verified.",
            Self::CredentialAlreadyRegistered => "That passkey is already registered.",
            Self::CredentialLimitReached => {
                "You have reached the maximum number of passkeys for this account."
            }
        }
    }

    /// The HTTP status this refusal maps to.
    #[must_use]
    pub fn status(&self) -> u16 {
        match self {
            Self::NotConfigured | Self::InvalidConfiguration(_) => 500,
            Self::ChallengeExpired | Self::CloneDetected { .. } => 403,
            Self::InvalidInput(_)
            | Self::VerificationFailed(_)
            | Self::UnsupportedAlgorithm
            | Self::CredentialAlreadyRegistered
            | Self::CredentialLimitReached
            | Self::UnknownCredential => 422,
        }
    }
}

impl fmt::Display for PasskeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConfigured => {
                write!(
                    f,
                    "passkeys are not configured (set PASSKEYS_RP_ID and PASSKEYS_ORIGINS)"
                )
            }
            Self::InvalidConfiguration(message) => {
                write!(f, "invalid passkeys configuration: {message}")
            }
            Self::InvalidInput(message) => write!(f, "{message}"),
            Self::ChallengeExpired => {
                write!(f, "the passkey challenge expired or was already used")
            }
            Self::VerificationFailed(reason) => {
                write!(f, "passkey verification failed ({reason})")
            }
            Self::UnsupportedAlgorithm => {
                write!(f, "the credential uses an unsupported algorithm")
            }
            Self::CredentialAlreadyRegistered => {
                write!(f, "this credential is already registered")
            }
            Self::CredentialLimitReached => {
                write!(f, "the account has reached the passkey limit")
            }
            Self::UnknownCredential => write!(f, "unknown credential"),
            Self::CloneDetected { credential_id } => {
                write!(f, "signature counter regressed for credential {credential_id}; possible cloned authenticator")
            }
        }
    }
}

impl std::error::Error for PasskeyError {}
