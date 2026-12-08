use laravel::config::Section;

/// Configuration for the Mailcoach mailer.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct MailcoachMailerConfig {
    /// Mailcoach domain, e.g. `my-app.mailcoach.app` (without scheme).
    /// Used as the API host unless `api_base_url` is set.
    #[env("MAILCOACH_DOMAIN", default = "")]
    pub domain: String,

    /// Mailcoach API token (create one in Mailcoach settings).
    #[env("MAILCOACH_API_TOKEN", default = "")]
    pub token: String,

    /// Full base URL of a self-hosted Mailcoach, e.g.
    /// `http://mailcoach-service:8080`. Overrides `domain` when set.
    #[env("MAILCOACH_API_BASE_URL", default = "")]
    pub api_base_url: String,

    /// Total timeout for every send, in seconds. Zero is rejected when
    /// a mail is sent; the default is 30.
    #[env("MAILCOACH_TIMEOUT_SECONDS", default = 30)]
    pub timeout_secs: u64,
}
