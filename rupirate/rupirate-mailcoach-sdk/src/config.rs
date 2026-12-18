use laravel::config::Section;

/// Configuration for the Mailcoach client and, with the `mailer`
/// feature, the `mailcoach` mail transport. One section for one
/// Mailcoach account: the API client and the transport read the same
/// token, endpoint, and timeout.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
///
/// Endpoint precedence is `api_base_url` over `url` over `domain`, so
/// deployments configured for either former crate (`MAILCOACH_URL` for
/// the SDK, `MAILCOACH_DOMAIN` / `MAILCOACH_API_BASE_URL` for the
/// mailer) keep working unchanged through 0.4.x. The two legacy fields
/// are deprecated and will be removed in 0.5.0, leaving `MAILCOACH_URL`
/// as the one endpoint setting.
#[derive(Clone, Section)]
pub struct MailcoachConfig {
    /// Mailcoach API base URL, e.g. `https://my-app.mailcoach.app/api`.
    /// The `/api` suffix is appended when missing.
    #[env("MAILCOACH_URL", default = "")]
    pub url: String,

    /// Deprecated legacy form: bare Mailcoach domain, e.g.
    /// `my-app.mailcoach.app` (without scheme). Used as the API host
    /// over HTTPS when neither `api_base_url` nor `url` is set. Prefer
    /// `MAILCOACH_URL`; this field is removed in 0.5.0.
    #[env("MAILCOACH_DOMAIN", default = "")]
    pub domain: String,

    /// Deprecated legacy form: full base URL of a self-hosted
    /// Mailcoach, e.g. `http://mailcoach-service:8080`. A path prefix
    /// is kept and `/api` is appended when missing. Overrides `url` and
    /// `domain` when set. Prefer `MAILCOACH_URL`; this field is
    /// removed in 0.5.0.
    #[env("MAILCOACH_API_BASE_URL", default = "")]
    pub api_base_url: String,

    /// Mailcoach API token (create one in Mailcoach settings).
    #[env("MAILCOACH_API_TOKEN", default = "")]
    pub token: String,

    /// Total timeout for every API request and mail send, in seconds.
    /// Zero is rejected; the default is 30.
    #[env("MAILCOACH_TIMEOUT_SECONDS", default = 30)]
    pub timeout_secs: u64,
}

/// The pre-0.4.0 name of [`MailcoachConfig`]. Kept for one release so
/// SDK users can rename at their own pace; removed in 0.5.0.
#[deprecated(since = "0.4.0", note = "renamed to MailcoachConfig")]
pub type MailcoachSdkConfig = MailcoachConfig;

impl std::fmt::Debug for MailcoachConfig {
    /// Redacted: the API token must never reach a log line via `{:?}`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MailcoachConfig")
            .field("url", &self.url)
            .field("domain", &self.domain)
            .field("api_base_url", &self.api_base_url)
            .field(
                "token",
                &if self.token.is_empty() {
                    "[empty]"
                } else {
                    "[redacted]"
                },
            )
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}
