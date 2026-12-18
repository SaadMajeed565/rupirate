use laravel::config::Section;

/// Configuration for the csp package.
///
/// These settings build the policy the provider registers for the
/// [`add_csp_headers`](crate::add_csp_headers) middleware. A policy
/// you build in code and pass to
/// [`add_csp_policy`](crate::add_csp_policy) does not read this
/// configuration.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct CspConfig {
    /// Whether the configured policy is sent at all. When false,
    /// the `add_csp_headers` middleware is a no-op. A policy passed
    /// to `add_csp_policy` in code is explicit and still sent.
    #[env("CSP_ENABLED", default = true)]
    pub enabled: bool,

    /// Send the policy as `Content-Security-Policy-Report-Only`:
    /// browsers report violations but block nothing. Start here,
    /// watch the reports, then turn it off to enforce.
    #[env("CSP_REPORT_ONLY", default = false)]
    pub report_only: bool,

    /// Which preset the configured policy starts from: `basic` for
    /// [`CspPolicy::basic`](crate::CspPolicy::basic), or `none` for
    /// an empty policy that sends no header. Anything else fails
    /// the boot.
    #[env("CSP_PRESET", default = "basic")]
    pub preset: String,

    /// Where violation reports are POSTed, as an absolute URL or a
    /// path on your own origin. Empty sends no `report-uri`.
    #[env("CSP_REPORT_URI", default = "")]
    pub report_uri: String,
}
