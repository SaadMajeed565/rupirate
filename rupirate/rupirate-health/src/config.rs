//! Configuration, read from `HEALTH_*` environment variables.

use laravel::config::Section;

/// The built-in check names `HEALTH_CHECKS` accepts.
pub const BUILTIN_CHECKS: &[&str] = &["database", "cache", "queue", "disk", "environment", "http"];

/// Configuration for the health package.
///
/// The endpoint is on by default because load balancers and uptime
/// monitors need it, but it answers with statuses only. Detailed
/// messages and metadata require `HEALTH_ACCESS_TOKEN`, and with
/// no token set the detailed view refuses everyone. There is
/// deliberately no `Debug` implementation on this section: it
/// holds the token.
#[derive(Clone, Section)]
pub struct HealthConfig {
    /// Whether the health endpoint route is registered at all.
    /// The framework liveness route (`/up`) is separate and stays
    /// untouched either way.
    #[env("HEALTH_ENDPOINT_ENABLED", default = true)]
    pub endpoint_enabled: bool,

    /// The path the endpoint is served at, without slashes at the
    /// ends, such as `health` or `internal/health`.
    #[env("HEALTH_ENDPOINT_PATH", default = "health")]
    pub endpoint_path: String,

    /// The token a request must present in the `X-Health-Token`
    /// header to receive the detailed view (messages, metadata,
    /// durations). Empty means the detailed view is never served.
    #[env("HEALTH_ACCESS_TOKEN", default = "")]
    pub access_token: String,

    /// Seconds a report is reused before checks run again. This
    /// bounds how often polling can make the application run
    /// checks; concurrent polls share one run. Zero disables
    /// reuse.
    #[env("HEALTH_CACHE_SECONDS", default = 10)]
    pub cache_seconds: u64,

    /// The longest one check may run before it counts as failed.
    /// Every check is bounded, so a hung dependency cannot hang
    /// the endpoint.
    #[env("HEALTH_CHECK_TIMEOUT_MS", default = 5000)]
    pub check_timeout_ms: u64,

    /// The built-in checks to register, comma separated: any of
    /// `database`, `cache`, `queue`, `disk`, `environment`,
    /// `http`. Empty registers none; custom checks are added in
    /// code. The `http` check also needs `HEALTH_HTTP_URLS` and
    /// `HEALTH_HTTP_ALLOWED_HOSTS`.
    #[env("HEALTH_CHECKS", default = "database,cache")]
    pub checks: String,

    /// Whether `health:check` stores its report in
    /// `health_check_results` for history.
    #[env("HEALTH_STORE_RESULTS", default = true)]
    pub store_results: bool,

    /// Days of stored results `health:prune` keeps.
    #[env("HEALTH_RETENTION_DAYS", default = 30)]
    pub retention_days: u32,

    /// Whether a warning report answers the endpoint with 503
    /// instead of 200.
    #[env("HEALTH_FAIL_ON_WARNING", default = false)]
    pub fail_on_warning: bool,

    /// Whether alerts fire on warnings as well as failures.
    #[env("HEALTH_ALERT_ON_WARNING", default = false)]
    pub alert_on_warning: bool,

    /// The directory the `disk` check probes for writability.
    /// Empty probes the working directory.
    #[env("HEALTH_DISK_PATH", default = "")]
    pub disk_path: String,

    /// Environment variable names the `environment` check requires
    /// to be set and non-empty, comma separated. Only names are
    /// ever reported, never values.
    #[env("HEALTH_ENV_VARS", default = "")]
    pub env_vars: String,

    /// The queue the `queue` check watches, as `connection:queue`
    /// or a bare queue name on the default connection.
    #[env("HEALTH_QUEUE", default = "default")]
    pub queue: String,

    /// Pending jobs above this count make the `queue` check warn.
    #[env("HEALTH_QUEUE_MAX_PENDING", default = 10000)]
    pub queue_max_pending: u64,

    /// Oldest pending job age, in seconds, above which the
    /// `queue` check warns. Zero disables the age threshold.
    #[env("HEALTH_QUEUE_MAX_AGE_SECONDS", default = 900)]
    pub queue_max_age_seconds: i64,

    /// URLs the `http` check probes, comma separated. Every host
    /// must also appear in `HEALTH_HTTP_ALLOWED_HOSTS`: a URL that
    /// is not allowlisted fails the check without any request
    /// being made.
    #[env("HEALTH_HTTP_URLS", default = "")]
    pub http_urls: String,

    /// Hosts the `http` check may contact, comma separated. This
    /// allowlist is the SSRF guard: checks are configured by the
    /// operator, never by request input, and redirects are not
    /// followed.
    #[env("HEALTH_HTTP_ALLOWED_HOSTS", default = "")]
    pub http_allowed_hosts: String,

    /// Whether the `http` check may contact private, loopback, or
    /// link-local IP literal hosts. Off by default; turn it on
    /// only to probe an internal service by address.
    #[env("HEALTH_HTTP_ALLOW_PRIVATE", default = false)]
    pub http_allow_private: bool,
}

impl HealthConfig {
    /// The endpoint path without leading or trailing slashes.
    #[must_use]
    pub fn path(&self) -> &str {
        self.endpoint_path.trim_matches('/')
    }

    /// The built-in check names to register, parsed and
    /// deduplicated, in the order given.
    #[must_use]
    pub fn check_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for name in split_list(&self.checks) {
            let name = name.to_ascii_lowercase();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// Environment variable names the environment check requires.
    #[must_use]
    pub fn required_env_vars(&self) -> Vec<String> {
        split_list(&self.env_vars)
    }

    /// URLs the HTTP check probes.
    #[must_use]
    pub fn http_url_list(&self) -> Vec<String> {
        split_list(&self.http_urls)
    }

    /// Hosts the HTTP check may contact, lowercased.
    #[must_use]
    pub fn http_allowed_host_list(&self) -> Vec<String> {
        split_list(&self.http_allowed_hosts)
            .into_iter()
            .map(|host| host.to_ascii_lowercase())
            .collect()
    }

    /// The watched queue as `(connection, queue)`; the connection
    /// is empty for the default connection.
    #[must_use]
    pub fn watched_queue(&self) -> (String, String) {
        match self.queue.split_once(':') {
            Some((connection, queue)) => (connection.trim().to_owned(), queue.trim().to_owned()),
            None => (String::new(), self.queue.trim().to_owned()),
        }
    }

    /// Check the configuration at boot.
    ///
    /// # Errors
    ///
    /// Returns an error naming the first unsafe setting, so a bad
    /// value fails the boot instead of exposing details, hanging
    /// the endpoint, or probing a host nobody allowlisted.
    pub fn validate(&self) -> laravel::Result<()> {
        let bad = |message: &str| Err(laravel::Error::msg(message.to_owned()));
        if self.path().is_empty()
            || self.path().len() > 128
            || !self
                .path()
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '/')
            || self
                .path()
                .split('/')
                .any(|part| part.is_empty() || part == "..")
        {
            return bad("HEALTH_ENDPOINT_PATH must be a plain path");
        }
        if !self.access_token.is_empty() && self.access_token.len() < 16 {
            return bad("HEALTH_ACCESS_TOKEN must be at least 16 characters");
        }
        if self.cache_seconds > 3600 {
            return bad("HEALTH_CACHE_SECONDS must be at most 3600");
        }
        if !(100..=60_000).contains(&self.check_timeout_ms) {
            return bad("HEALTH_CHECK_TIMEOUT_MS must be between 100 and 60000");
        }
        if self.retention_days == 0 || self.retention_days > 365 {
            return bad("HEALTH_RETENTION_DAYS must be between 1 and 365");
        }
        for name in self.check_names() {
            if !BUILTIN_CHECKS.contains(&name.as_str()) {
                return bad(
                    "HEALTH_CHECKS may only name database, cache, queue, disk, environment, http",
                );
            }
        }
        let (_, queue) = self.watched_queue();
        if queue.is_empty() || queue.len() > 255 {
            return bad("HEALTH_QUEUE must name a queue");
        }
        if self.http_url_list().len() > 16 {
            return bad("HEALTH_HTTP_URLS may name at most 16 URLs");
        }
        if self.check_names().iter().any(|name| name == "http")
            && (self.http_url_list().is_empty() || self.http_allowed_host_list().is_empty())
        {
            return bad("the http check needs HEALTH_HTTP_URLS and HEALTH_HTTP_ALLOWED_HOSTS");
        }
        if self.required_env_vars().len() > 64 {
            return bad("HEALTH_ENV_VARS may name at most 64 variables");
        }
        Ok(())
    }
}

/// Split a comma-separated setting, trimming and dropping empties,
/// capped so a pathological value cannot register unbounded work.
pub(crate) fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .take(128)
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_validate() {
        HealthConfig::default().validate().unwrap();
        assert_eq!(HealthConfig::default().check_names(), ["database", "cache"]);
    }

    #[test]
    fn unsafe_settings_are_refused() {
        let mut config = HealthConfig {
            access_token: "short".to_owned(),
            ..HealthConfig::default()
        };
        assert!(config.validate().is_err());
        config.access_token = String::new();
        config.endpoint_path = "../etc".to_owned();
        assert!(config.validate().is_err());
        config.endpoint_path = "health".to_owned();
        config.checks = "database,teleport".to_owned();
        assert!(config.validate().is_err());
        config.checks = "database".to_owned();
        config.check_timeout_ms = 0;
        assert!(config.validate().is_err());
    }
}
