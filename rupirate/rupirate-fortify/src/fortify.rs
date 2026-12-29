//! The entry point: one accessor per concept.

use crate::config::FortifyConfig;
use crate::login::{Authentication, LoginAttempts};
use crate::login_code::LoginCodes;
use crate::password_confirmation::PasswordConfirmation;
use crate::password_policy::PasswordPolicy;
use crate::password_reset::PasswordReset;
use crate::profile::Profile;
use crate::registration::RegisteredUsers;
use crate::two_factor::TwoFactorGate;
use crate::verification::Verification;

/// Headless authentication flows for one application.
///
/// Resolve it from the container after registering
/// [`FortifyServiceProvider`](crate::FortifyServiceProvider), then
/// take the concept you need. Each concept is its own type with its
/// own rules; this struct only holds the shared configuration.
///
/// ```ignore
/// use laravel::container::Inject;
/// use rupirate::fortify::Fortify;
///
/// async fn login(fortify: Inject<Fortify>, /* ... */) -> laravel::Result<()> {
///     let outcome = fortify.authentication().attempt(/* ... */).await?;
///     Ok(())
/// }
/// ```
#[derive(Clone)]
pub struct Fortify {
    config: FortifyConfig,
}

impl Fortify {
    /// Build from configuration. The provider does this for the
    /// container; construct it directly in tests or when one
    /// application runs several configurations.
    #[must_use]
    pub fn new(config: FortifyConfig) -> Self {
        Self { config }
    }

    /// The configuration every concept runs under.
    #[must_use]
    pub fn config(&self) -> &FortifyConfig {
        &self.config
    }

    /// Registering new accounts.
    #[must_use]
    pub fn registration(&self) -> RegisteredUsers {
        RegisteredUsers::new(self.config.clone())
    }

    /// Logging in and out through the framework guard, with the
    /// distributed budgets and audit events.
    #[must_use]
    pub fn authentication(&self) -> Authentication {
        Authentication::new(self.config.clone())
    }

    /// The distributed login budgets on their own, for a custom
    /// login handler. The pair throttle is the framework guard's.
    #[must_use]
    pub fn login_attempts(&self) -> LoginAttempts {
        LoginAttempts::new(self.config.clone())
    }

    /// One-time login codes: request, delivery, and verification.
    #[must_use]
    pub fn login_codes(&self) -> LoginCodes {
        LoginCodes::new(self.config.clone())
    }

    /// Password reset requests and completions.
    #[must_use]
    pub fn password_reset(&self) -> PasswordReset {
        PasswordReset::new(self.config.clone())
    }

    /// Email verification resends and completion.
    #[must_use]
    pub fn verification(&self) -> Verification {
        Verification::new(self.config.clone())
    }

    /// The fail-closed gate over the framework's two-factor
    /// enrollment, challenge, and recovery codes.
    #[must_use]
    pub fn two_factor(&self) -> TwoFactorGate {
        TwoFactorGate::new(self.config.clone())
    }

    /// Password confirmation for sensitive actions, delegated to
    /// the framework guard and `RequirePassword` middleware.
    #[must_use]
    pub fn password_confirmation(&self) -> PasswordConfirmation {
        PasswordConfirmation::new(self.config.clone())
    }

    /// Profile and password updates.
    #[must_use]
    pub fn profile(&self) -> Profile {
        Profile::new(self.config.clone())
    }

    /// The password policy every flow enforces.
    #[must_use]
    pub fn password_policy(&self) -> PasswordPolicy {
        PasswordPolicy::from_config(&self.config)
    }
}
