//! The entry point: one accessor per concept.

use std::sync::Arc;

use crate::authentication::Authentication;
use crate::config::{PasskeysConfig, RelyingParty};
use crate::credential::Credentials;
use crate::error::PasskeyError;
use crate::registration::Registration;

/// Passkeys for one relying party.
///
/// Resolve it from the container after registering
/// [`PasskeysServiceProvider`](crate::PasskeysServiceProvider), then
/// take the concept you need. Each concept is its own type with its
/// own rules; this struct only holds the validated relying party.
///
/// ```ignore
/// use laravel::container::Inject;
/// use rupirate::passkeys::{AuthenticationOptions, Passkeys, PendingAuthentication};
///
/// async fn options(passkeys: Inject<Passkeys>, session: Session) -> laravel::Result<()> {
///     let (options, pending) = passkeys.authentication().options(AuthenticationOptions::new())?;
///     pending.store(&session);
///     // Send `options` to the browser as JSON.
///     Ok(())
/// }
/// ```
#[derive(Clone)]
pub struct Passkeys {
    rp: Arc<RelyingParty>,
}

impl Passkeys {
    /// Build from configuration, validating the relying party.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::NotConfigured`] when no relying party
    /// is set, and [`PasskeyError::InvalidConfiguration`] when what
    /// is set is unsafe.
    pub fn new(config: &PasskeysConfig) -> Result<Self, PasskeyError> {
        match config.validate()? {
            Some(rp) => Ok(Self { rp: Arc::new(rp) }),
            None => Err(PasskeyError::NotConfigured),
        }
    }

    /// Build from configuration if a relying party is set. The
    /// provider uses this so an installed but unconfigured package
    /// boots and fails closed where it is used.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::InvalidConfiguration`] for a
    /// half-configured or unsafe relying party.
    pub fn from_config(config: &PasskeysConfig) -> Result<Option<Self>, PasskeyError> {
        match config.validate()? {
            Some(rp) => Ok(Some(Self { rp: Arc::new(rp) })),
            None => Ok(None),
        }
    }

    /// The relying party ID credentials are bound to.
    #[must_use]
    pub fn rp_id(&self) -> &str {
        &self.rp.rp_id
    }

    /// Registering a new passkey for a signed-in account.
    #[must_use]
    pub fn registration(&self) -> Registration {
        Registration::new(Arc::clone(&self.rp))
    }

    /// Authenticating with a registered passkey.
    #[must_use]
    pub fn authentication(&self) -> Authentication {
        Authentication::new(Arc::clone(&self.rp))
    }

    /// Credential-management rules: uniqueness, capacity, naming.
    #[must_use]
    pub fn credentials(&self) -> Credentials {
        Credentials::new(self.rp.max_credentials_per_user)
    }
}
