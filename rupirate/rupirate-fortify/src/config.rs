use laravel::config::Section;

/// Configuration for the fortify package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
/// Every limit fails closed: a value outside its safe range fails the
/// boot instead of silently weakening a flow.
///
/// Two-factor parameters are not configured here any more: since
/// 0.4.0 the framework owns TOTP enrollment, the challenge, and
/// recovery codes, with its own fixed parameters (eight recovery
/// codes, five code attempts per minute per account, a ten-minute
/// challenge, the application name as the authenticator issuer).
/// The old `FORTIFY_ISSUER`, `FORTIFY_TWO_FACTOR_WINDOW`,
/// `FORTIFY_RECOVERY_CODE_COUNT`, `FORTIFY_TWO_FACTOR_MAX_ATTEMPTS`,
/// and `FORTIFY_TWO_FACTOR_CHALLENGE_SECONDS` variables are ignored;
/// remove them.
#[derive(Clone, Section)]
pub struct FortifyConfig {
    /// Whether new accounts may register. Turn it off to close
    /// sign-ups without removing routes; existing users still log in.
    #[env("FORTIFY_REGISTRATION_ENABLED", default = true)]
    pub registration_enabled: bool,

    /// Whether two-factor authentication may be enrolled and
    /// challenged through fortify's gate. Turning it off refuses new
    /// enrollments, confirmations, recovery-code regeneration, and
    /// challenges, and fail closed, refuses logins for accounts that
    /// already have framework credentials until it is turned back on
    /// (or the user disables two-factor behind a password
    /// confirmation), so a config flip never silently drops the
    /// second factor. The framework challenge itself stays reachable
    /// only through [`TwoFactorGate`](crate::TwoFactorGate) for this
    /// to hold: route challenge and enrollment handlers through the
    /// gate, not the framework extractor directly.
    #[env("FORTIFY_TWO_FACTOR_ENABLED", default = true)]
    pub two_factor_enabled: bool,

    /// Attempts allowed per login-and-client-network pair inside the
    /// decay window. This is handed to the framework guard as its
    /// login throttle
    /// ([`PendingAttempt::throttle`](laravel::auth::PendingAttempt::throttle));
    /// the framework counts each attempt before checking the
    /// password and clears the count when the password matches. The
    /// same value also seeds fortify's wider distributed budgets
    /// (per login across addresses, per address across logins).
    #[env("FORTIFY_LOGIN_MAX_ATTEMPTS", default = 5)]
    pub login_max_attempts: u32,

    /// The login throttle window, in seconds.
    #[env("FORTIFY_LOGIN_DECAY_SECONDS", default = 60)]
    pub login_decay_seconds: u64,

    /// The shortest password registration, reset, and password
    /// update accept, in characters. The framework's bcrypt ceiling
    /// of 72 bytes is always enforced as the maximum.
    #[env("FORTIFY_PASSWORD_MIN_LENGTH", default = 12)]
    pub password_min_length: usize,

    /// Require both upper- and lower-case letters in new passwords.
    #[env("FORTIFY_PASSWORD_REQUIRE_MIXED_CASE", default = false)]
    pub password_require_mixed_case: bool,

    /// Require a digit in new passwords.
    #[env("FORTIFY_PASSWORD_REQUIRE_NUMBERS", default = false)]
    pub password_require_numbers: bool,

    /// Require a symbol in new passwords.
    #[env("FORTIFY_PASSWORD_REQUIRE_SYMBOLS", default = false)]
    pub password_require_symbols: bool,

    /// How long a password confirmation stays valid, in seconds.
    /// Three hours, as upstream Fortify and the framework's
    /// `RequirePassword` default. Fortify hands this to the
    /// framework middleware through
    /// [`PasswordConfirmation::require_password`](crate::PasswordConfirmation::require_password);
    /// the confirmation itself is the framework's session state.
    #[env("FORTIFY_CONFIRMATION_TIMEOUT_SECONDS", default = 10800)]
    pub confirmation_timeout_seconds: u64,

    /// Whether one-time login codes may be requested and verified.
    /// Turning it off refuses new requests and, fail closed, refuses
    /// codes issued before it was turned off.
    #[env("FORTIFY_LOGIN_CODE_ENABLED", default = true)]
    pub login_code_enabled: bool,

    /// How long a one-time login code stays valid, in seconds.
    #[env("FORTIFY_LOGIN_CODE_EXPIRES_SECONDS", default = 600)]
    pub login_code_expires_seconds: u64,

    /// Failed verifications allowed per issued login code before
    /// the code is destroyed and a new one must be requested.
    #[env("FORTIFY_LOGIN_CODE_MAX_ATTEMPTS", default = 5)]
    pub login_code_max_attempts: u32,

    /// How long after a login code is issued another request for
    /// the same login sends nothing and leaves the issued code
    /// valid, in seconds. Zero allows an immediate resend, which
    /// replaces the issued code.
    #[env("FORTIFY_LOGIN_CODE_RESEND_SECONDS", default = 60)]
    pub login_code_resend_seconds: u64,
}

impl FortifyConfig {
    /// Check the configuration at boot.
    ///
    /// # Errors
    ///
    /// Returns an error naming the first unsafe setting, so a bad
    /// value fails the boot instead of weakening a flow at runtime.
    pub fn validate(&self) -> laravel::Result<()> {
        let bad = |message: &str| Err(laravel::Error::msg(message.to_owned()));
        if self.login_max_attempts == 0 || self.login_max_attempts > 100 {
            return bad("FORTIFY_LOGIN_MAX_ATTEMPTS must be between 1 and 100");
        }
        if self.login_decay_seconds == 0 || self.login_decay_seconds > 86_400 {
            return bad("FORTIFY_LOGIN_DECAY_SECONDS must be between 1 and 86400");
        }
        if !(8..=72).contains(&self.password_min_length) {
            return bad("FORTIFY_PASSWORD_MIN_LENGTH must be between 8 and 72");
        }
        if self.confirmation_timeout_seconds == 0 || self.confirmation_timeout_seconds > 86_400 {
            return bad("FORTIFY_CONFIRMATION_TIMEOUT_SECONDS must be between 1 and 86400");
        }
        if !(60..=3600).contains(&self.login_code_expires_seconds) {
            return bad("FORTIFY_LOGIN_CODE_EXPIRES_SECONDS must be between 60 and 3600");
        }
        if self.login_code_max_attempts == 0 || self.login_code_max_attempts > 20 {
            return bad("FORTIFY_LOGIN_CODE_MAX_ATTEMPTS must be between 1 and 20");
        }
        if self.login_code_resend_seconds > 3600 {
            return bad("FORTIFY_LOGIN_CODE_RESEND_SECONDS must be between 0 and 3600");
        }
        Ok(())
    }
}
