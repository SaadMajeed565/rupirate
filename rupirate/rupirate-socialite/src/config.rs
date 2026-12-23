use laravel::config::Section;

/// Configuration for the socialite package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
///
/// Provider credentials live in the framework's `social` section, not
/// here: `{PROVIDER}_CLIENT_ID`, `{PROVIDER}_CLIENT_SECRET`, and
/// `{PROVIDER}_REDIRECT_URI` (e.g. `GOOGLE_CLIENT_ID`). A provider is
/// configured only when both its client ID and secret are set.
#[derive(Debug, Clone, Section)]
pub struct SocialiteConfig {
    /// Register the package's routes (`{prefix}/{provider}` and
    /// `{prefix}/{provider}/callback`). Turn off when the app defines
    /// its own redirect/callback handlers.
    #[env("SOCIALITE_ROUTES", default = true)]
    pub routes: bool,

    /// The URL prefix of the package's routes. The framework's default
    /// callback URL is `/auth/{provider}/callback`, so the default here
    /// matches it. Change it only together with the providers'
    /// `{PROVIDER}_REDIRECT_URI` values.
    #[env("SOCIALITE_PREFIX", default = "/auth")]
    pub prefix: String,

    /// The Facebook Graph API version the Facebook driver calls,
    /// such as `v26.0`. Pinning a version keeps a Graph change
    /// from breaking logins without a code change on your side;
    /// set this to move to a newer version when Meta retires the
    /// default. It is validated at boot when the `facebook` feature is
    /// enabled, even when the package routes are off, because the
    /// driver is registered either way.
    #[env("FACEBOOK_GRAPH_VERSION", default = "v27.0")]
    pub facebook_graph_version: String,

    /// The GitLab server the `gitlab` driver logs users in with. Set
    /// it to a self-hosted GitLab's address. It must be an `https`
    /// URL, except for a loopback address in local development, and
    /// it must not carry credentials, a query, or a fragment: the
    /// driver sends access tokens to this host, so a URL that could
    /// point them somewhere else is rejected at boot when the
    /// `gitlab` feature is enabled.
    #[env("GITLAB_URL", default = "https://gitlab.com")]
    pub gitlab_url: String,
}

impl SocialiteConfig {
    /// The route prefix, normalized: one leading slash, no trailing
    /// slash, so `auth`, `/auth`, and `/auth/` all register the same
    /// routes. The root prefix `/` normalizes to empty, so the routes
    /// are `/{provider}` and `/{provider}/callback`.
    pub fn normalized_prefix(&self) -> String {
        let trimmed = self.prefix.trim().trim_matches('/');
        if trimmed.is_empty() {
            String::new()
        } else {
            format!("/{trimmed}")
        }
    }

    /// Why the configured prefix cannot be used, if it cannot. A
    /// prefix is a plain URL path: no scheme, no `//` (a
    /// protocol-relative URL), no query, fragment, whitespace, or
    /// route-parameter braces, which would register routes nobody
    /// can guess or that swallow other paths.
    pub fn prefix_error(&self) -> Option<String> {
        let prefix = self.prefix.trim();
        let bad = prefix.contains("://")
            || prefix.contains("//")
            || prefix.chars().any(|c| {
                c.is_whitespace() || c.is_control() || matches!(c, '?' | '#' | '{' | '}' | '\\')
            });
        bad.then(|| {
            format!("SOCIALITE_PREFIX {prefix:?} is not a plain URL path such as \"/auth\"")
        })
    }

    /// The Facebook Graph version, after validation.
    ///
    /// # Errors
    ///
    /// Fails when the value is not of the form `v<major>.<minor>`.
    /// The version is interpolated into request URLs, so anything
    /// else, including a path traversal such as `../me`, is
    /// refused.
    pub fn facebook_version(&self) -> Result<String, String> {
        validate_facebook_graph_version(&self.facebook_graph_version)
    }

    /// The GitLab base URL with any trailing slash removed, after
    /// validation.
    ///
    /// # Errors
    ///
    /// Fails when the URL is not `https` (loopback `http` aside),
    /// has no host, or carries credentials, a query, a fragment, or
    /// whitespace. The error never echoes the URL, which could carry
    /// a password in its userinfo.
    pub fn gitlab_base_url(&self) -> Result<String, String> {
        validate_base_url(&self.gitlab_url)
    }
}

/// Validates a Facebook Graph API version of the form
/// `v<major>.<minor>`, returning it trimmed. Shared by the config
/// section and the driver's `with_version`, so both enforce the
/// same shape before the version reaches a URL.
pub(crate) fn validate_facebook_graph_version(raw: &str) -> Result<String, String> {
    let version = raw.trim();
    let valid = version
        .strip_prefix('v')
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(major, minor)| {
            !major.is_empty()
                && major.len() <= 3
                && !minor.is_empty()
                && minor.len() <= 3
                && major.bytes().all(|b| b.is_ascii_digit())
                && minor.bytes().all(|b| b.is_ascii_digit())
        });
    if valid {
        Ok(version.to_owned())
    } else {
        Err("FACEBOOK_GRAPH_VERSION must look like v26.0 (a v, a major, a dot, a minor)".to_owned())
    }
}

/// Validates a provider base URL the driver will send tokens to.
pub(crate) fn validate_base_url(raw: &str) -> Result<String, String> {
    let url = raw.trim().trim_end_matches('/');
    let invalid = || {
        "the provider base URL must be an https URL without credentials, a query, or a fragment"
            .to_owned()
    };
    if url.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid());
    }
    let (scheme, rest) = url.split_once("://").ok_or_else(invalid)?;
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, path),
        None => (rest, ""),
    };
    if authority.is_empty()
        || authority.contains('@')
        || url.contains('?')
        || url.contains('#')
        || url.contains('\\')
        || path.split('/').any(|segment| {
            let decoded = segment
                .replace("%2e", ".")
                .replace("%2E", ".")
                .replace("%2f", "/")
                .replace("%2F", "/");
            decoded.split('/').any(|part| matches!(part, "." | ".."))
        })
    {
        return Err(invalid());
    }
    // The authority is a host with an optional port, or a bracketed
    // IPv6 literal with an optional port. Anything else (a percent
    // escape, a second colon outside brackets, a port out of range)
    // is refused here instead of failing obscurely at login time.
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']').ok_or_else(invalid)?;
        let port = match tail.strip_prefix(':') {
            Some(port) => Some(port),
            None if tail.is_empty() => None,
            None => return Err(invalid()),
        };
        (host, port)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if let Some(port) = port {
        if port.is_empty()
            || !port.bytes().all(|b| b.is_ascii_digit())
            || !matches!(port.parse::<u32>(), Ok(1..=65535))
        {
            return Err(invalid());
        }
    }
    // Host labels are ordinary DNS labels (or an IPv6 literal):
    // no underscores, empty labels, or hyphen edges for a token
    // endpoint.
    let host_ok = if host.contains(':') {
        host.parse::<std::net::Ipv6Addr>().is_ok()
    } else {
        !host.is_empty()
            && host.len() <= 253
            && host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
    };
    if !host_ok {
        return Err(invalid());
    }
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1");
    match scheme {
        "https" => Ok(url.to_owned()),
        "http" if loopback => Ok(url.to_owned()),
        _ => Err(invalid()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(prefix: &str) -> SocialiteConfig {
        SocialiteConfig {
            routes: true,
            prefix: prefix.to_owned(),
            facebook_graph_version: "v26.0".to_owned(),
            gitlab_url: "https://gitlab.com".to_owned(),
        }
    }

    #[test]
    fn prefix_normalizes_to_one_shape() {
        assert_eq!(config("/auth").normalized_prefix(), "/auth");
        assert_eq!(config("auth").normalized_prefix(), "/auth");
        assert_eq!(config("/auth/").normalized_prefix(), "/auth");
        assert_eq!(
            config(" /auth/social/ ").normalized_prefix(),
            "/auth/social"
        );
        assert_eq!(config("/").normalized_prefix(), "");
        assert_eq!(config("").normalized_prefix(), "");
    }

    #[test]
    fn prefix_rejects_urls_and_route_syntax() {
        for prefix in [
            "https://evil.example/auth",
            "//evil.example/auth",
            "/auth?next=/admin",
            "/auth#fragment",
            "/auth/{provider}",
            "/auth\\admin",
            "/auth admin",
        ] {
            assert!(config(prefix).prefix_error().is_some(), "{prefix}");
        }
        assert!(config("/auth").prefix_error().is_none());
        assert!(config("/auth/social").prefix_error().is_none());
    }

    #[test]
    fn facebook_graph_version_defaults_and_shape_is_enforced() {
        // The config default and the driver's default constant
        // must stay in step.
        #[cfg(feature = "facebook")]
        assert_eq!(
            SocialiteConfig::default().facebook_graph_version,
            crate::drivers::facebook::DEFAULT_GRAPH_API_VERSION
        );
        for good in ["v26.0", "v2.10", " v25.0 "] {
            let config = SocialiteConfig {
                facebook_graph_version: good.to_owned(),
                ..Default::default()
            };
            assert_eq!(config.facebook_version().unwrap(), good.trim(), "{good}");
        }
        for bad in [
            "26.0",
            "v26",
            "v26.0/me",
            "../me",
            "v26.0?x=1",
            "",
            "latest",
        ] {
            let config = SocialiteConfig {
                facebook_graph_version: bad.to_owned(),
                ..Default::default()
            };
            assert!(config.facebook_version().is_err(), "{bad}");
        }
    }

    #[test]
    fn gitlab_url_defaults_and_trims() {
        let config = SocialiteConfig::default();
        assert_eq!(config.gitlab_base_url().unwrap(), "https://gitlab.com");
        let config = SocialiteConfig {
            gitlab_url: "https://git.example.com/gitlab/".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            config.gitlab_base_url().unwrap(),
            "https://git.example.com/gitlab"
        );
    }

    #[test]
    fn gitlab_url_rejects_token_leak_shapes() {
        for raw in [
            "http://git.example.com",
            "https://user:pass@git.example.com",
            "https://git.example.com/?next=https://evil.example",
            "https://git.example.com/#fragment",
            "git.example.com",
            "https://",
            "https://git.example.com\\@evil.example",
            "https://git.example.com:99999",
            "https://git.example.com:0x50",
            "https://git%2eexample.com",
            "https://git.example.com/../admin",
            "https://[::1",
            " https://git.example.com ",
            "",
        ] {
            let config = SocialiteConfig {
                gitlab_url: raw.to_owned(),
                ..Default::default()
            };
            // A merely padded URL is trimmed and accepted; every
            // other shape must fail without echoing the input.
            if raw.trim() == "https://git.example.com" {
                assert!(config.gitlab_base_url().is_ok(), "{raw}");
            } else {
                let error = config.gitlab_base_url().unwrap_err();
                assert!(!error.contains("pass"), "{raw}: {error}");
            }
        }
        let config = SocialiteConfig {
            gitlab_url: "http://127.0.0.1:8080".to_owned(),
            ..Default::default()
        };
        assert_eq!(config.gitlab_base_url().unwrap(), "http://127.0.0.1:8080");
    }
}
