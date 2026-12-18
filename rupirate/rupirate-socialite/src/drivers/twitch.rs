use laravel::auth::social::{Driver, Error, Profile, Tokens};

use crate::profile::{check_scopes, fetch_json, map_oidc};

/// Twitch accounts, through OpenID Connect.
///
/// Register it under the name `twitch` (the service provider does
/// this for you) and set `TWITCH_CLIENT_ID` and
/// `TWITCH_CLIENT_SECRET`. The default scopes are `openid` and
/// `user:read:email`; the profile is read from Twitch's userinfo
/// endpoint, so `sub`
/// is the Twitch user ID and `preferred_username` the login name.
/// Twitch returns the email claim only when the login asked for
/// `user:read:email`, so keep that scope if you need the address.
#[derive(Debug, Clone)]
pub struct TwitchDriver {
    scopes: &'static [&'static str],
}

impl Default for TwitchDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl TwitchDriver {
    /// The provider name this driver registers under: the
    /// `{provider}` in the routes and the prefix of its client
    /// variables.
    pub const NAME: &'static str = "twitch";

    /// A driver with the default scopes, `openid` and
    /// `user:read:email`.
    pub fn new() -> Self {
        Self {
            scopes: &["openid", "user:read:email"],
        }
    }

    /// Replaces the default scopes. Keep `openid`: without it the
    /// userinfo endpoint returns no claims.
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

impl Driver for TwitchDriver {
    fn authorize_url(&self) -> String {
        "https://id.twitch.tv/oauth2/authorize".to_owned()
    }

    fn token_url(&self) -> String {
        "https://id.twitch.tv/oauth2/token".to_owned()
    }

    fn scopes(&self) -> &[&str] {
        self.scopes
    }

    async fn user(&self, tokens: &Tokens<'_>) -> Result<Profile, Error> {
        let raw = fetch_json(
            "Twitch",
            "https://id.twitch.tv/oauth2/userinfo".to_owned(),
            tokens.access_token(),
        )
        .await?;
        map_oidc("Twitch", raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_scopes() {
        let driver = TwitchDriver::new();
        assert_eq!(
            driver.authorize_url(),
            "https://id.twitch.tv/oauth2/authorize"
        );
        assert_eq!(driver.token_url(), "https://id.twitch.tv/oauth2/token");
        assert_eq!(driver.scopes(), ["openid", "user:read:email"]);
    }
}
