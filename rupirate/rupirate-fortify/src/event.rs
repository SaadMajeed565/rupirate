//! Audit events the flows dispatch.
//!
//! Listen with `with_events` and write the trail wherever your
//! application keeps it:
//!
//! ```ignore
//! Application::configure().with_events(|events, _| {
//!     events.listen(|event: Event<LoginFailed>| async move {
//!         tracing::warn!(login = %event.login, "login failed");
//!     });
//! });
//! ```
//!
//! Events carry identifiers and the login as typed, never a password,
//! a two-factor secret, a recovery code, a login code, or a reset token.

/// A new account was registered.
#[derive(Debug, Clone, PartialEq)]
pub struct Registered {
    /// The new user's ID, in its JSON form.
    pub user_id: serde_json::Value,
    /// The normalized email the account registered with.
    pub email: String,
}

/// A login succeeded, including after a two-factor challenge.
#[derive(Debug, Clone, PartialEq)]
pub struct LoginSucceeded {
    /// The user's ID, in its JSON form.
    pub user_id: serde_json::Value,
    /// The login as typed, normalized. On a two-factor challenge
    /// completion it is the account name the framework shows in
    /// the authenticator app, since the login was typed in an
    /// earlier request.
    pub login: String,
    /// Whether a two-factor code or recovery code was required.
    pub two_factor: bool,
}

/// A login failed. Dispatched for unknown logins too, with the login
/// as typed, so credential stuffing is visible in the audit trail.
#[derive(Debug, Clone, PartialEq)]
pub struct LoginFailed {
    /// The login as typed, normalized.
    pub login: String,
    /// Whether the attempt was refused by the throttle without
    /// checking the password.
    pub throttled: bool,
}

/// Framework two-factor authentication was confirmed for an account, through fortify's gate.
#[derive(Debug, Clone, PartialEq)]
pub struct TwoFactorEnabled {
    /// The user's ID, in its JSON form.
    pub user_id: serde_json::Value,
}

/// Framework two-factor authentication was disabled for an account, through fortify's gate.
#[derive(Debug, Clone, PartialEq)]
pub struct TwoFactorDisabled {
    /// The user's ID, in its JSON form.
    pub user_id: serde_json::Value,
}

/// A recovery code was spent instead of a TOTP code.
#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryCodeUsed {
    /// The user's ID, in its JSON form.
    pub user_id: serde_json::Value,
    /// How many recovery codes remain.
    pub remaining: usize,
}

/// The logged-in user changed their password.
#[derive(Debug, Clone, PartialEq)]
pub struct PasswordUpdated {
    /// The user's ID, in its JSON form.
    pub user_id: serde_json::Value,
}

/// A password was reset through a reset link.
#[derive(Debug, Clone, PartialEq)]
pub struct PasswordReset {
    /// The user's ID, in its JSON form.
    pub user_id: serde_json::Value,
}

/// A one-time login code was issued and handed to the application's
/// delivery closure. Dispatched only when a code was actually sent,
/// never for an unknown login or a throttled or cooling-down
/// request, and it never carries the code itself.
#[derive(Debug, Clone, PartialEq)]
pub struct LoginCodeSent {
    /// The user's ID, in its JSON form.
    pub user_id: serde_json::Value,
    /// The login as typed, normalized.
    pub login: String,
}
