//! Why a fortify flow was refused.

use std::fmt;

/// Why a fortify flow was refused.
///
/// Messages are deliberately generic. A failed login, a refused
/// registration, and a failed two-factor challenge never say whether
/// an account exists, which field was wrong beyond what the caller
/// typed, or what was stored, so a refusal shown to a browser leaks
/// nothing an attacker can enumerate with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FortifyError {
    /// Registration is turned off in configuration.
    RegistrationDisabled,
    /// Two-factor authentication is turned off in configuration.
    TwoFactorDisabled,
    /// One-time login codes are turned off in configuration.
    LoginCodeDisabled,
    /// The name, email, or password did not pass validation. The
    /// message names the rule, never another account.
    InvalidInput(String),
    /// The account could not be created. A duplicate email and any
    /// other creation failure the application reports as a conflict
    /// produce this same refusal, so registration cannot be used to
    /// probe which emails are taken beyond what the application
    /// itself chooses to reveal.
    RegistrationFailed,
    /// The login and password did not match an account. The same
    /// refusal covers an unknown login, a wrong password, and an
    /// account with no password.
    InvalidCredentials,
    /// Too many failed attempts. `retry_after_seconds` is how long
    /// to wait; it is the same for known and unknown logins.
    TooManyAttempts {
        /// Seconds until another attempt is allowed.
        retry_after_seconds: u64,
    },
    /// No two-factor challenge is pending in this session, or it
    /// expired, or its attempts ran out. Start again with the
    /// password.
    ChallengeExpired,
    /// The two-factor code or recovery code did not match.
    InvalidTwoFactorCode,
    /// The one-time login code did not match. The same refusal
    /// covers an unknown login, no code pending, a wrong code, an
    /// expired code, and a code whose attempts ran out.
    InvalidLoginCode,
    /// The current password did not match, or nobody is logged in.
    PasswordConfirmationFailed,
    /// A sensitive action needs a fresh password confirmation.
    PasswordConfirmationRequired,
}

impl FortifyError {
    /// The HTTP status this refusal maps to.
    pub fn status(&self) -> u16 {
        match self {
            Self::RegistrationDisabled | Self::TwoFactorDisabled | Self::LoginCodeDisabled => 403,
            Self::InvalidInput(_)
            | Self::RegistrationFailed
            | Self::InvalidCredentials
            | Self::InvalidTwoFactorCode
            | Self::InvalidLoginCode
            | Self::PasswordConfirmationFailed => 422,
            Self::TooManyAttempts { .. } => 429,
            Self::ChallengeExpired | Self::PasswordConfirmationRequired => 403,
        }
    }

    /// Convert into a framework error carrying the status above.
    pub fn into_laravel_error(self) -> laravel::Error {
        let status = self.status();
        laravel::Error::new(status, self)
    }
}

impl fmt::Display for FortifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RegistrationDisabled => f.write_str("registration is disabled"),
            Self::TwoFactorDisabled => f.write_str("two-factor authentication is disabled"),
            Self::LoginCodeDisabled => f.write_str("one-time login codes are disabled"),
            Self::InvalidInput(message) => f.write_str(message),
            Self::RegistrationFailed => f.write_str("this account could not be registered"),
            Self::InvalidCredentials => f.write_str("these credentials do not match our records"),
            Self::TooManyAttempts {
                retry_after_seconds,
            } => write!(
                f,
                "too many attempts; try again in {retry_after_seconds} seconds"
            ),
            Self::ChallengeExpired => {
                f.write_str("this two-factor challenge has expired; log in again")
            }
            Self::InvalidTwoFactorCode => f.write_str("this code is invalid"),
            Self::InvalidLoginCode => f.write_str("this code is invalid"),
            Self::PasswordConfirmationFailed => f.write_str("the password is incorrect"),
            Self::PasswordConfirmationRequired => {
                f.write_str("please confirm your password to continue")
            }
        }
    }
}

impl FortifyError {
    /// Convert into a framework error carrying this error's HTTP status.
    /// The framework's blanket conversion would render every refusal
    /// as a 500, so fortify/horizon refusals go through here.
    pub fn into_laravel(self) -> laravel::Error {
        let status = self.status();
        laravel::Error::new(status, self)
    }
}

impl std::error::Error for FortifyError {}
