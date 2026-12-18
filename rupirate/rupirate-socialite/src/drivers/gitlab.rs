use laravel::auth::social::{Driver, Error, Profile, Tokens};
use laravel::config::Config;

use crate::config::{validate_base_url, SocialiteConfig};
use crate::profile::{check_scopes, fetch_json, map_oidc};

/// GitLab accounts, on gitlab.com or a self-hosted GitLab, through
/// OpenID Connect.
///
/// Register it under the name `gitlab` (the service provider does
/// this for you) and set `GITLAB_CLIENT_ID` and
/// `GITLAB_CLIENT_SECRET`. For a self-hosted server, also set
/// `GITLAB_URL` to its address; the profile is read from that
/// server's `/oauth/userinfo` endpoint, so `sub`, `name`,
/// `preferred_username`, `email`,
/// `email_verified`, and `picture` fill the profile.
#[derive(Debug, Clone)]
pub struct GitLabDriver {
    base_url: String,
    scopes: &'static [&'static str],
}

impl Default for GitLabDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl GitLabDriver {
    /// The provider name this driver registers under: the
    /// `{provider}` in the routes and the prefix of its client
    /// variables.
    pub const NAME: &'static str = "gitlab";

    /// A driver for gitlab.com with the default scopes, `openid`,
    /// `profile`, and `email`.
    pub fn new() -> Self {
        Self {
            base_url: "https://gitlab.com".to_owned(),
            scopes: &["openid", "profile", "email"],
        }
    }

    /// A driver for a self-hosted GitLab at `base_url`, such as
    /// `https://git.example.com`.
    ///
    /// # Errors
    ///
    /// Fails when the URL is not `https` (loopback `http` aside) or
    /// carries credentials, a query, or a fragment. Access tokens
    /// are sent to this host, so the URL is validated before it is
    /// trusted.
    pub fn at(base_url: &str) -> Result<Self, String> {
        Ok(Self {
            base_url: validate_base_url(base_url)?,
            ..Self::new()
        })
    }

    /// A driver reading `GITLAB_URL` from the
    /// [`SocialiteConfig`] section, falling back to
    /// gitlab.com when the section is absent or invalid. The
    /// service provider validates the section at boot, so an invalid
    /// URL fails startup instead of reaching this fallback.
    pub fn from_config(config: &Config) -> Self {
        if let Some(section) = config.get::<SocialiteConfig>() {
            if let Ok(driver) = Self::at(&section.gitlab_url) {
                return driver;
            }
        }
        Self::new()
    }

    /// Replaces the default scopes. Keep `openid`: without it the
    /// userinfo endpoint returns no standard claims.
    ///
    /// # Panics
    ///
    /// Panics when the list is empty or a scope contains whitespace.
    pub fn with_scopes(mut self, scopes: &'static [&'static str]) -> Self {
        check_scopes(scopes);
        self.scopes = scopes;
        self
    }
}

impl Driver for GitLabDriver {
    fn authorize_url(&self) -> String {
        format!("{}/oauth/authorize", self.base_url)
    }

    fn token_url(&self) -> String {
        format!("{}/oauth/token", self.base_url)
    }

    fn scopes(&self) -> &[&str] {
        self.scopes
    }

    async fn user(&self, tokens: &Tokens<'_>) -> Result<Profile, Error> {
        let raw = fetch_json(
            "GitLab",
            format!("{}/oauth/userinfo", self.base_url),
            tokens.access_token(),
        )
        .await?;
        map_oidc("GitLab", raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_for_gitlab_com_and_self_hosted() {
        let driver = GitLabDriver::new();
        assert_eq!(driver.authorize_url(), "https://gitlab.com/oauth/authorize");
        assert_eq!(driver.token_url(), "https://gitlab.com/oauth/token");
        assert_eq!(driver.scopes(), ["openid", "profile", "email"]);

        let driver = GitLabDriver::at("https://git.example.com/").unwrap();
        assert_eq!(
            driver.authorize_url(),
            "https://git.example.com/oauth/authorize"
        );
    }

    #[test]
    fn self_hosted_url_is_validated() {
        for bad in [
            "http://git.example.com",
            "https://user:pass@git.example.com",
            "https://git.example.com?next=evil",
            "javascript:alert(1)",
        ] {
            assert!(GitLabDriver::at(bad).is_err(), "{bad}");
        }
    }
}
