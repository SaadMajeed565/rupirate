use laravel::config::Section;

/// Configuration for the impersonate package.
///
/// Read from the environment when the provider's `config` hook
/// runs. Applications override it in `src/config/` like any other
/// section.
#[derive(Clone, Section)]
pub struct ImpersonateConfig {
    /// Whether impersonation is allowed at all. Turn it off to
    /// kill the feature without removing code, such as during an
    /// incident. Leaving an impersonation that is already running
    /// is always allowed, so nobody is trapped inside one.
    #[env("IMPERSONATE_ENABLED", default = true)]
    pub enabled: bool,

    /// The session key the impersonation state is stored under.
    /// Change it only if it collides with a key your application
    /// already uses. It must be a plain name (letters, digits,
    /// `-`, `_`, starting with a letter): a dotted or `_`-prefixed
    /// key could overwrite framework session state such as the
    /// auth record or the CSRF token, so it fails the boot.
    #[env("IMPERSONATE_SESSION_KEY", default = "impersonate")]
    pub session_key: String,

    /// The guard name recorded in audit events and in the session
    /// state, such as `web`. The framework's session guard is per
    /// user type; this name is how your audit trail tells guards
    /// apart when an application has more than one, and leaving
    /// refuses state recorded under a different guard name, so
    /// one guard's impersonation cannot be left through another.
    /// It must be a plain name, like the session key.
    #[env("IMPERSONATE_GUARD", default = "web")]
    pub guard: String,

    /// Whether a user who can impersonate may themselves be
    /// impersonated. Off by default: impersonating another admin
    /// is the privilege-escalation path, and it stays closed
    /// unless you open it on purpose.
    #[env("IMPERSONATE_ALLOW_IMPERSONATORS", default = false)]
    pub allow_impersonators: bool,

    /// How long an impersonation may run, in minutes. The
    /// [`ExpireImpersonation`](crate::ExpireImpersonation)
    /// middleware ends an impersonation older than this; without
    /// that middleware the limit is only reported by
    /// [`Impersonation::is_expired`](crate::Impersonation::is_expired),
    /// so attach the middleware wherever impersonation is used.
    /// `0` turns expiry off. The default is 60: an impersonated
    /// session can leave back into the impersonator, so it is as
    /// sensitive as the impersonator's own session and must not
    /// live forever.
    #[env("IMPERSONATE_TTL_MINUTES", default = 60)]
    pub ttl_minutes: u64,
}

impl ImpersonateConfig {
    /// Check the configuration at boot.
    ///
    /// # Errors
    ///
    /// Returns an error when the session key or guard name is not
    /// a plain name, or the TTL is over a week, so a bad setting
    /// fails the boot instead of storing state under a framework
    /// key, writing a forgeable guard name into the audit trail,
    /// or quietly disabling expiry with a huge number.
    pub fn validate(&self) -> laravel::Result<()> {
        if !is_plain_name(&self.session_key) {
            return Err(laravel::Error::msg(
                "IMPERSONATE_SESSION_KEY must be a plain name: letters, digits, '-' and '_', starting with a letter",
            ));
        }
        if !is_plain_name(&self.guard) {
            return Err(laravel::Error::msg(
                "IMPERSONATE_GUARD must be a plain name: letters, digits, '-' and '_', starting with a letter",
            ));
        }
        if self.ttl_minutes > 7 * 24 * 60 {
            return Err(laravel::Error::msg(
                "IMPERSONATE_TTL_MINUTES must be at most 10080 (one week), or 0 to turn expiry off",
            ));
        }
        Ok(())
    }
}

/// A plain name: no dots (session keys are dot-notation paths, so
/// `a.b` writes nested state and `_auth.web` is the framework's
/// auth record), no leading `_` (framework keys such as `_token`,
/// the CSRF token, live there), no whitespace or control
/// characters (a guard name lands in audit logs).
pub(crate) fn is_plain_name(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    value.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}
