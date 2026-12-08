use laravel::config::Section;

/// Configuration for the Mailcoach SDK.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct MailcoachSdkConfig {
    /// Mailcoach API base URL, e.g. `https://my-app.mailcoach.app/api`.
    /// The `/api` suffix is appended when missing.
    #[env("MAILCOACH_URL", default = "")]
    pub url: String,

    /// Mailcoach API token (create one in Mailcoach settings).
    #[env("MAILCOACH_API_TOKEN", default = "")]
    pub token: String,

    /// Total timeout for every API request, in seconds. Zero is rejected
    /// at client construction; the default is 30.
    #[env("MAILCOACH_TIMEOUT_SECONDS", default = 30)]
    pub timeout_secs: u64,
}
