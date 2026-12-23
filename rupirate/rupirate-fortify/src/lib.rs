//! Fortify: headless authentication flows for Laravel Rust.
//!
//! The framework provides the primitives: the session guard with
//! timing-equalized credential checks and session regeneration,
//! bcrypt hashing, [`Passwords`](laravel::auth::Passwords) reset
//! tokens, [`EmailVerification`](laravel::auth::EmailVerification)
//! signed links, rate limiting, and encryption. What it does not
//! provide is the flows every application hand-wires on top:
//! registration, throttled login, password confirmation, profile
//! and password update, and two-factor authentication. This package
//! is those flows, one concept per type:
//!
//! - [`Fortify`]: the entry point, one accessor per concept.
//! - [`RegisteredUsers`]: validate, hash, and store a new account
//!   through your closure; fortify owns no user table.
//! - [`Authentication`] and [`LoginAttempts`]: throttled login with
//!   a generic refusal, and the two-factor challenge in front of
//!   the session login.
//! - [`LoginCodes`]: passwordless login with a one-time code the
//!   application delivers by email, SMS, or any other channel,
//!   hashed at rest, single-use, and still behind the two-factor
//!   challenge for enrolled accounts.
//! - [`PasswordReset`] and [`Verification`]: the framework token
//!   and link flows with request throttling, the password policy,
//!   and enumeration-safe responses.
//! - [`TwoFactor`], [`TotpSecret`], [`RecoveryCodes`],
//!   [`StoredTwoFactor`]: TOTP enrollment and challenge, encrypted
//!   secrets, hashed single-use recovery codes, replay refusal.
//! - [`PasswordConfirmation`]: confirm the password before a
//!   sensitive action, with route middleware.
//! - [`Profile`]: profile changes and password update.
//! - [`PasswordPolicy`]: the rules every new password satisfies.
//! - [`FortifyConfig`], [`FortifyError`], and the audit events in
//!   [`event`].
//!
//! Fail closed throughout: a throttled login, an unknown login, and
//! a wrong password are indistinguishable; reset and verification
//! requests always answer the same message; disabling two-factor in
//! configuration refuses logins for enrolled accounts instead of
//! dropping their second factor.

pub mod config;
pub mod error;
pub mod event;
pub mod fortify;
pub mod login;
pub mod login_code;
pub mod password_confirmation;
pub mod password_policy;
pub mod password_reset;
pub mod profile;
pub mod provider;
pub mod registration;
pub mod two_factor;
pub mod verification;

pub use config::FortifyConfig;
pub use error::FortifyError;
pub use event::{
    LoginCodeSent, LoginFailed, LoginSucceeded, PasswordReset as PasswordResetEvent,
    PasswordUpdated, RecoveryCodeUsed, Registered, TwoFactorDisabled, TwoFactorEnabled,
};
pub use fortify::Fortify;
pub use login::{Authentication, LoginAttempts, LoginOutcome, PendingTwoFactor};
pub use login_code::{LoginCode, LoginCodes, LOGIN_CODE_DIGITS, LOGIN_CODE_SENT};
pub use password_confirmation::{
    require_password_confirmation, Confirmation, PasswordConfirmation,
};
pub use password_policy::{normalize_email, normalize_name, PasswordPolicy};
pub use password_reset::{PasswordReset, RESET_LINK_SENT};
pub use profile::{PreparedProfile, Profile};
pub use provider::FortifyServiceProvider;
pub use registration::{CreateUserError, PreparedRegistration, RegisteredUsers, RegistrationInput};
pub use two_factor::{Enrollment, RecoveryCodes, StoredTwoFactor, TotpSecret, TwoFactor};
pub use verification::{Verification, VERIFICATION_LINK_SENT};
