//! The [`Socialite`] service: the Socialite-style API over the
//! framework's social login.

use laravel::auth::social::{self, PendingRedirect, Provider, User};
use laravel::http::Redirect;
#[cfg(feature = "routes")]
use serde::Serialize;

use crate::config::SocialiteConfig;

/// The Socialite service. Resolve it from the container:
///
/// ```no_run
/// use laravel::auth::social::Provider;
/// use laravel::container::Inject;
/// use rupirate_socialite::Socialite;
///
/// pub async fn login(socialite: Inject<Socialite>) -> laravel::Result<laravel::http::Redirect> {
///     socialite.redirect(Provider::GOOGLE)
/// }
/// ```
///
/// The flow is the framework's social login: `driver(..)` / `redirect`
/// sends the user to the provider (with a random state and a PKCE
/// challenge kept in the session), and `user(..)` on the callback route
/// exchanges the code and returns the verified profile.
pub struct Socialite {
    routes: bool,
    prefix: String,
}

impl Socialite {
    /// Build from the package config.
    pub fn new(config: SocialiteConfig) -> Self {
        Self {
            routes: config.routes,
            prefix: config.normalized_prefix(),
        }
    }

    /// Whether the package registered its routes: the `routes`
    /// feature compiled in and `SOCIALITE_ROUTES` not turned off.
    pub fn routes_enabled(&self) -> bool {
        cfg!(feature = "routes") && self.routes
    }

    /// The URL prefix of the package's routes, normalized: one
    /// leading slash, no trailing slash, empty for the root prefix.
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The providers users can log in with: the framework's built-ins
    /// plus every driver this build enabled, in registration order.
    /// Handy for building "log in with" links that match the
    /// compiled drivers. A driver an app registers itself with
    /// `app.social().extend(..)` works in the flow but is not listed
    /// here: the framework keeps its driver registry private, so
    /// this list cannot read it. List custom drivers in the app's
    /// own code.
    pub fn drivers() -> &'static [&'static str] {
        &[
            "google",
            "github",
            "microsoft",
            #[cfg(feature = "facebook")]
            crate::FacebookDriver::NAME,
            #[cfg(feature = "discord")]
            crate::DiscordDriver::NAME,
            #[cfg(feature = "gitlab")]
            crate::GitLabDriver::NAME,
            #[cfg(feature = "linkedin")]
            crate::LinkedInDriver::NAME,
            #[cfg(feature = "spotify")]
            crate::SpotifyDriver::NAME,
            #[cfg(feature = "twitch")]
            crate::TwitchDriver::NAME,
            #[cfg(feature = "bitbucket")]
            crate::BitbucketDriver::NAME,
        ]
    }

    /// Start a login with a provider, with more scopes or authorization
    /// parameters: the Socialite `driver(..)` call:
    ///
    /// ```no_run
    /// use laravel::auth::social::Provider;
    /// use laravel::container::Inject;
    /// use rupirate_socialite::Socialite;
    ///
    /// pub async fn login(socialite: Inject<Socialite>) -> laravel::Result<laravel::http::Redirect> {
    ///     socialite.driver(Provider::GITHUB).scopes(["repo"]).redirect()
    /// }
    /// ```
    pub fn driver(&self, provider: impl Into<Provider>) -> PendingRedirect {
        social::provider(provider)
    }

    /// Send the user to the provider to log in, with the provider's
    /// default scopes: the Socialite `driver(..)->redirect()` call.
    ///
    /// # Errors
    ///
    /// Fails with a `404` for an unknown provider or one whose
    /// credentials aren't set, and with a server error when the request
    /// has no session (only routes in the `web` group start one).
    pub fn redirect(&self, provider: impl Into<Provider>) -> laravel::Result<Redirect> {
        social::redirect(provider)
    }

    /// The profile of the user the provider sent back, on the callback
    /// route. Each login's callback works once.
    ///
    /// # Errors
    ///
    /// Fails when the user cancelled, when the callback doesn't match a
    /// login this session started, when the provider isn't registered
    /// or configured, or when the provider's response can't be trusted.
    pub async fn user(&self, provider: impl Into<Provider>) -> Result<User, social::Error> {
        social::user(provider).await
    }
}

/// A social profile as JSON, for the package's default callback route.
/// Compiled only with the `routes` feature.
///
/// Tokens are deliberately left out: the callback route answers the
/// browser, and the access token belongs in server-side code, not in a
/// response body. Use [`Socialite::user`] in your own callback handler
/// when you need the token.
#[cfg(feature = "routes")]
#[derive(Debug, Clone, Serialize)]
pub struct ProfileResponse {
    /// The provider the user logged in with.
    pub provider: String,
    /// The user's ID at the provider, which never changes.
    pub id: String,
    /// The user's full name.
    pub name: Option<String>,
    /// The user's handle, such as a GitHub login.
    pub nickname: Option<String>,
    /// The user's email address, when the provider verified it.
    pub email: Option<String>,
    /// The URL of the user's avatar.
    pub avatar: Option<String>,
}

#[cfg(feature = "routes")]
impl From<User> for ProfileResponse {
    fn from(user: User) -> Self {
        let email = user.verified_email().map(str::to_owned);
        Self {
            provider: user.provider.as_str().to_owned(),
            id: user.id,
            name: user.name,
            nickname: user.nickname,
            email,
            avatar: user.avatar,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drivers_match_the_enabled_features() {
        let names = Socialite::drivers();
        for builtin in ["google", "github", "microsoft"] {
            assert!(names.contains(&builtin), "{builtin}");
        }
        #[cfg(feature = "facebook")]
        assert!(names.contains(&"facebook"));
        #[cfg(not(feature = "facebook"))]
        assert!(!names.contains(&"facebook"));
        #[cfg(feature = "discord")]
        assert!(names.contains(&"discord"));
        #[cfg(not(feature = "discord"))]
        assert!(!names.contains(&"discord"));
        #[cfg(feature = "gitlab")]
        assert!(names.contains(&"gitlab"));
        #[cfg(not(feature = "gitlab"))]
        assert!(!names.contains(&"gitlab"));
        #[cfg(feature = "linkedin")]
        assert!(names.contains(&"linkedin"));
        #[cfg(not(feature = "linkedin"))]
        assert!(!names.contains(&"linkedin"));
        #[cfg(feature = "spotify")]
        assert!(names.contains(&"spotify"));
        #[cfg(not(feature = "spotify"))]
        assert!(!names.contains(&"spotify"));
        #[cfg(feature = "twitch")]
        assert!(names.contains(&"twitch"));
        #[cfg(not(feature = "twitch"))]
        assert!(!names.contains(&"twitch"));
        #[cfg(feature = "bitbucket")]
        assert!(names.contains(&"bitbucket"));
        #[cfg(not(feature = "bitbucket"))]
        assert!(!names.contains(&"bitbucket"));
        let mut sorted = names.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len(), "no duplicate provider names");
    }
}
