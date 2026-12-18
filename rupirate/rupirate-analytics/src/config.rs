use laravel::config::Section;

/// Configuration for the analytics package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
///
/// Authentication is either a Google service-account JSON file (the
/// upstream way) or a static access token. When a service account is
/// configured it wins: the package signs a JWT with its private key and
/// exchanges it for a short-lived token, cached until shortly before
/// expiry. A static token is used only when no service account is set.
/// The service-account value is a file path, or the JSON itself when it
/// starts with `{`. Never commit a service-account JSON file to git: it
/// holds a private key.
///
/// `property_id` is the GA4 property, e.g. `123456789`.
#[derive(Clone, Section)]
pub struct AnalyticsConfig {
    #[env("ANALYTICS_PROPERTY_ID", default = "")]
    pub property_id: String,

    #[env("ANALYTICS_ACCESS_TOKEN", default = "")]
    pub access_token: String,

    #[env(
        "ANALYTICS_BASE_URL",
        default = "https://analyticsdata.googleapis.com/v1beta"
    )]
    pub base_url: String,

    #[env("ANALYTICS_SERVICE_ACCOUNT_CREDENTIALS_JSON", default = "")]
    pub service_account_credentials_json: String,

    /// OAuth token endpoint. Empty means Google's default, or the
    /// `token_uri` from the service-account JSON when it names one.
    #[env("ANALYTICS_TOKEN_URL", default = "")]
    pub token_url: String,

    /// How long report responses stay cached, in seconds. Upstream's
    /// default is 24 hours (60 * 24 minutes). Zero disables the cache.
    #[env("ANALYTICS_CACHE_TTL_SECONDS", default = 86400)]
    pub cache_ttl_secs: u64,

    /// HTTP deadline for GA4 and token requests, in seconds.
    #[env("ANALYTICS_TIMEOUT_SECONDS", default = 30)]
    pub timeout_secs: u64,
}

impl std::fmt::Debug for AnalyticsConfig {
    /// Redacted: the access token and the service-account JSON (which
    /// holds a private key) must never reach a log line through `{:?}`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnalyticsConfig")
            .field("property_id", &self.property_id)
            .field(
                "access_token",
                &if self.access_token.is_empty() {
                    "[empty]"
                } else {
                    "[redacted]"
                },
            )
            .field("base_url", &self.base_url)
            .field(
                "service_account_credentials_json",
                &if self.service_account_credentials_json.is_empty() {
                    "[empty]"
                } else {
                    "[redacted]"
                },
            )
            .field("token_url", &self.token_url)
            .field("cache_ttl_secs", &self.cache_ttl_secs)
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}
