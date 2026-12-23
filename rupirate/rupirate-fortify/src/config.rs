use laravel::config::Section;

/// Configuration for the fortify package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
/// Every limit fails closed: a value outside its safe range fails the
/// boot instead of silently weakening a flow.
#[derive(Clone, Section)]
pub struct FortifyConfig {
    /// Whether new accounts may register. Turn it off to close
    /// sign-ups without removing routes; existing users still log in.
    #[env("FORTIFY_REGISTRATION_ENABLED", default = true)]
    pub registration_enabled: bool,

    /// Whether two-factor authentication may be enrolled and
    /// challenged. Turning it off refuses new enrollments and, fail
    /// closed, refuses logins for accounts that already have a
    /// confirmed secret until it is turned back on, so a config flip
    /// never silently drops the second factor.
    #[env("FORTIFY_TWO_FACTOR_ENABLED", default = true)]
    pub two_factor_enabled: bool,

    /// The name authenticator apps show for this application, as the
    /// TOTP issuer. Empty uses `Fortify`.
    #[env("FORTIFY_ISSUER", default = "")]
    pub issuer: String,

    /// Failed logins allowed per login-and-address pair inside the
    /// decay window before further attempts are refused. The same
    /// limit applies whether or not the account exists, so the
    /// refusal reveals nothing.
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
    /// Three hours, as upstream Fortify.
    #[env("FORTIFY_CONFIRMATION_TIMEOUT_SECONDS", default = 10800)]
    pub confirmation_timeout_seconds: u64,

    /// How many 30-second steps either side of now a TOTP code may
    /// come from. One step tolerates clock drift; more weakens the
    /// code, so values above 2 fail the boot.
    #[env("FORTIFY_TWO_FACTOR_WINDOW", default = 1)]
    pub two_factor_window: u64,

    /// How many single-use recovery codes an enrollment issues.
    #[env("FORTIFY_RECOVERY_CODE_COUNT", default = 8)]
    pub recovery_code_count: usize,

    /// Failed two-factor challenges allowed per pending login before
    /// the pending login is destroyed and the user must start over
    /// with their password.
    #[env("FORTIFY_TWO_FACTOR_MAX_ATTEMPTS", default = 5)]
    pub two_factor_max_attempts: u32,

    /// How long a pending two-factor login stays valid, in seconds.
    #[env("FORTIFY_TWO_FACTOR_CHALLENGE_SECONDS", default = 300)]
    pub two_factor_challenge_seconds: u64,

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
    /// The TOTP issuer shown in authenticator apps.
    #[must_use]
    pub fn issuer_name(&self) -> &str {
        let issuer = self.issuer.trim();
        if issuer.is_empty() {
            "Fortify"
        } else {
            issuer
        }
    }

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
        if self.two_factor_window > 2 {
            return bad("FORTIFY_TWO_FACTOR_WINDOW must be 0, 1, or 2");
        }
        if !(4..=32).contains(&self.recovery_code_count) {
            return bad("FORTIFY_RECOVERY_CODE_COUNT must be between 4 and 32");
        }
        if self.two_factor_max_attempts == 0 || self.two_factor_max_attempts > 20 {
            return bad("FORTIFY_TWO_FACTOR_MAX_ATTEMPTS must be between 1 and 20");
        }
        if !(30..=3600).contains(&self.two_factor_challenge_seconds) {
            return bad("FORTIFY_TWO_FACTOR_CHALLENGE_SECONDS must be between 30 and 3600");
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
        if self.issuer.chars().any(char::is_control) || self.issuer.len() > 128 {
            return bad("FORTIFY_ISSUER must be at most 128 bytes with no control characters");
        }
        Ok(())
    }
}
