use laravel::config::Section;

/// Configuration for the honeypot strategy.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
///
/// The env names follow upstream `spatie/laravel-honeypot`, except
/// `HONEYPOT_SECRET` and `HONEYPOT_MAX_SECONDS`, which this port adds:
/// upstream encrypts its timestamp with the app key, while this port
/// signs it with an HMAC secret.
#[derive(Clone, Section)]
pub struct HoneypotConfig {
    /// Whether the honeypot check runs at all.
    #[env("HONEYPOT_ENABLED", default = true)]
    pub enabled: bool,

    /// Whether the honeypot fields must be present on every protected
    /// submission. When false, a submission with both fields absent
    /// passes, but a partially supplied pair still fails.
    #[env("HONEYPOT_FIELDS_REQUIRED", default = true)]
    pub required: bool,

    /// Name of the honeypot field. Humans never see it; bots fill it in.
    /// Pick something tempting, e.g. a second email field.
    #[env("HONEYPOT_NAME", default = "extra_email")]
    pub field: String,

    /// Name of the hidden field carrying the signed form-render time.
    #[env("HONEYPOT_VALID_FROM", default = "honeypot_time")]
    pub time_field: String,

    /// Whether a random suffix is added to the honeypot field name on
    /// every render, so bots cannot learn one fixed field name.
    #[env("HONEYPOT_RANDOMIZE", default = true)]
    pub randomize: bool,

    /// Whether the submission-timing check runs. When false, only the
    /// empty honeypot field is checked; the time token is ignored.
    #[env("HONEYPOT_VALID_FROM_TIMESTAMP", default = true)]
    pub check_timing: bool,

    /// Minimum seconds between rendering the form and submitting it.
    /// Submissions faster than this are bots.
    #[env("HONEYPOT_SECONDS", default = 1)]
    pub min_seconds: u64,

    /// Maximum age of a form, in seconds (stale tokens are rejected).
    #[env("HONEYPOT_MAX_SECONDS", default = 7200)]
    pub max_seconds: u64,

    /// Scope the time token is bound to, so a token rendered for one
    /// form cannot be replayed on another. Use one scope per form,
    /// e.g. `register` or `contact`.
    #[env("HONEYPOT_SCOPE", default = "honeypot")]
    pub scope: String,

    /// HMAC secret signing the time token. When empty, a random secret is
    /// generated per process — set it in production so tokens survive a
    /// restart and work across servers.
    #[env("HONEYPOT_SECRET", default = "")]
    pub secret: String,
}
