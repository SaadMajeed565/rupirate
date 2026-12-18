use laravel::auth::social::{Driver, Error, Profile, Tokens};

use crate::profile::{check_scopes, fetch_json, map_oidc};

/// LinkedIn accounts, through OpenID Connect ("Sign In with
/// LinkedIn using OpenID Connect").
///
/// Register it under the name `linkedin` (the service provider does
/// this for you) and set `LINKEDIN_CLIENT_ID` and
/// `LINKEDIN_CLIENT_SECRET`. The default scopes are `openid`,
/// `profile`, and `email`; the profile is read from LinkedIn's
/// userinfo endpoint.
/// Your LinkedIn app needs the OpenID Connect product enabled, or
/// LinkedIn refuses the scopes.
#[derive(Debug, Clone)]
pub struct LinkedInDriver {
    scopes: &'static [&'static str],
}

impl Default for LinkedInDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl LinkedInDriver {
    /// The provider name this driver registers under: the
    /// `{provider}` in the routes and the prefix of its client
    /// variables.
    pub const NAME: &'static str = "linkedin";

    /// A driver with the default scopes, `openid`, `profile`, and
    /// `email`.
    pub fn new() -> Self {
        Self {
            scopes: &["openid", "profile", "email"],
        }
    }

    /// Replaces the default scopes. Keep `openid`: without it the
    /// userinfo endpoint is not available.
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

impl Driver for LinkedInDriver {
    fn authorize_url(&self) -> String {
        "https://www.linkedin.com/oauth/v2/authorization".to_owned()
    }

    fn token_url(&self) -> String {
        "https://www.linkedin.com/oauth/v2/accessToken".to_owned()
    }

    fn scopes(&self) -> &[&str] {
        self.scopes
    }

    async fn user(&self, tokens: &Tokens<'_>) -> Result<Profile, Error> {
        let raw = fetch_json(
            "LinkedIn",
            "https://api.linkedin.com/v2/userinfo".to_owned(),
            tokens.access_token(),
        )
        .await?;
        map_oidc("LinkedIn", raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_scopes() {
        let driver = LinkedInDriver::new();
        assert_eq!(
            driver.authorize_url(),
            "https://www.linkedin.com/oauth/v2/authorization"
        );
        assert_eq!(
            driver.token_url(),
            "https://www.linkedin.com/oauth/v2/accessToken"
        );
        assert_eq!(driver.scopes(), ["openid", "profile", "email"]);
    }
}
