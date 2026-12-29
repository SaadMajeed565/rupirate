//! Fortify: the authentication flows Laravel Rust does not ship,
//! and thin gates over the ones it now does.
//!
//! Since Laravel Rust 0.6/0.7 the framework itself provides the
//! session guard with login throttling, TOTP two-factor
//! authentication with recovery codes, and password confirmation
//! (`RequirePassword`). Fortify 0.4.0 therefore owns none of that:
//! no TOTP implementation, no secret or recovery-code storage, no
//! pending-challenge session state, no confirmation session state
//! or middleware, and no per-login-and-address throttle bucket.
//! What remains is what the framework still leaves to every
//! application, one concept per type:
//!
//! - [`Fortify`]: the entry point, one accessor per concept.
//! - [`RegisteredUsers`]: validate, hash, and store a new account
//!   through your closure; fortify owns no user table.
//! - [`Authentication`] and [`LoginAttempts`]: login through the
//!   framework guard (its pair throttle, its two-factor challenge)
//!   with fortify's distributed budgets — per login across
//!   addresses, per address across logins — a generic refusal, the
//!   fail-closed two-factor toggle, and audit events.
//! - [`LoginCodes`]: passwordless login with a one-time code the
//!   application delivers by email, SMS, or any other channel,
//!   hashed at rest, single-use, and still behind the framework
//!   two-factor challenge for enrolled accounts.
//! - [`PasswordReset`] and [`Verification`]: the framework token
//!   and link flows with request throttling, the password policy,
//!   and enumeration-safe responses.
//! - [`TwoFactorGate`]: the fail-closed toggle and audit events in
//!   front of the framework's `laravel::auth::TwoFactor`
//!   enrollment, challenge, and recovery codes.
//! - [`PasswordConfirmation`]: the shared current-password failure
//!   budget and configured timeout in front of the framework's
//!   `Auth::confirm_password` and `RequirePassword` middleware.
//! - [`Profile`]: profile changes (email change behind
//!   `RequirePassword`) and password update.
//! - [`PasswordPolicy`]: the rules every new password satisfies,
//!   including the identity checks the framework does not make.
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
pub use login::{Authentication, LoginAttempts, LoginOutcome};
pub use login_code::{LoginCode, LoginCodes, LOGIN_CODE_DIGITS, LOGIN_CODE_SENT};
pub use password_confirmation::PasswordConfirmation;
pub use password_policy::{normalize_email, normalize_name, PasswordPolicy};
pub use password_reset::{PasswordReset, RESET_LINK_SENT};
pub use profile::{PreparedProfile, Profile};
pub use provider::FortifyServiceProvider;
pub use registration::{CreateUserError, PreparedRegistration, RegisteredUsers, RegistrationInput};
pub use two_factor::TwoFactorGate;
pub use verification::{Verification, VERIFICATION_LINK_SENT};
