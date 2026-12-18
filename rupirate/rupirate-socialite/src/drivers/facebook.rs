//! The Facebook driver: OAuth login with a Facebook account.
//!
//! Set `FACEBOOK_CLIENT_ID`, `FACEBOOK_CLIENT_SECRET`, and
//! `FACEBOOK_REDIRECT_URI` in the environment, then send users to
//! `/auth/facebook`. The Graph API version is configurable through
//! `FACEBOOK_GRAPH_VERSION` and defaults to `v27.0`.

use laravel::auth::social::{Driver, Error, Profile, Tokens};
use laravel::config::Config;
use serde_json::Value;

use crate::config::{validate_facebook_graph_version, SocialiteConfig};
use crate::profile::{
    avatar_field, check_scopes, email_field, fetch_json, profile, require_id, string_field,
};

/// The Facebook Graph API version the driver calls by default,
/// when `FACEBOOK_GRAPH_VERSION` is not set. Meta removes old
/// versions on a public clock (v19.0 went in May 2026), so the
/// default lives in one place and the tests assert it: the next
/// sunset should break a test, not a login, and an application
/// can move first by setting the environment variable.
pub const DEFAULT_GRAPH_API_VERSION: &str = "v27.0";

/// Facebook login, through the Graph API.
///
/// The service provider registers this driver for you, reading
/// the Graph version from the [`SocialiteConfig`] section.
/// Register it yourself only to replace the default scopes or
/// pin a version in code:
///
/// ```ignore
/// app.social().extend("facebook", |_config| {
///     rupirate::socialite::FacebookDriver::new()
///         .with_scopes(&["email", "public_profile", "user_birthday"])
/// });
/// ```
///
/// Facebook does not state in the `/me` profile whether the
/// email address is verified, so the email is mapped as
/// unverified and `verified_email()` will not link an existing
/// account by it.
#[derive(Debug, Clone)]
pub struct FacebookDriver {
    version: String,
    scopes: &'static [&'static str],
}

impl Default for FacebookDriver {
    fn default() -> Self {
        Self::new()
    }
}

/// The pre-0.4.0 name of [`FacebookDriver`], kept for one minor
/// release so existing code keeps compiling while it renames.
#[deprecated(since = "0.4.0", note = "renamed to FacebookDriver; removed in 0.5.0")]
pub type Facebook = FacebookDriver;

impl FacebookDriver {
    /// The provider name this driver registers under: the
    /// `{provider}` in the routes and the prefix of its client
    /// variables.
    pub const NAME: &'static str = "facebook";

    /// A driver on the default Graph version
    /// ([`DEFAULT_GRAPH_API_VERSION`]) with the default scopes,
    /// `email` and `public_profile`.
    pub fn new() -> Self {
        Self {
            version: DEFAULT_GRAPH_API_VERSION.to_owned(),
            scopes: &["email", "public_profile"],
        }
    }

    /// A driver on the Graph version from the
    /// [`SocialiteConfig`] section (`FACEBOOK_GRAPH_VERSION`),
    /// falling back to the default version when the section is
    /// absent or invalid. The service provider validates the
    /// section at boot, so an invalid version fails startup
    /// instead of reaching this fallback.
    pub fn from_config(config: &Config) -> Self {
        let mut driver = Self::new();
        if let Some(section) = config.get::<SocialiteConfig>() {
            if let Ok(version) = section.facebook_version() {
                driver.version = version;
            }
        }
        driver
    }

    /// A driver on a specific Graph version, such as `v25.0`,
    /// keeping the scopes it already has.
    ///
    /// # Errors
    ///
    /// Fails when the value is not of the form
    /// `v<major>.<minor>`. The version is interpolated into
    /// request URLs, so anything else is refused.
    pub fn with_version(mut self, version: &str) -> Result<Self, String> {
        self.version = validate_facebook_graph_version(version)?;
        Ok(self)
    }

    /// Replaces the default scopes. Add scopes for one login
    /// instead with the framework's
    /// `social::provider("facebook").scopes(..)`.
    ///
    /// # Panics
    ///
    /// Panics when the list is empty or a scope contains
    /// whitespace.
    pub fn with_scopes(mut self, scopes: &'static [&'static str]) -> Self {
        check_scopes(scopes);
        self.scopes = scopes;
        self
    }

    /// The Graph API version this driver calls.
    pub fn version(&self) -> &str {
        &self.version
    }
}

impl Driver for FacebookDriver {
    fn authorize_url(&self) -> String {
        format!("https://www.facebook.com/{}/dialog/oauth", self.version)
    }

    fn token_url(&self) -> String {
        format!(
            "https://graph.facebook.com/{}/oauth/access_token",
            self.version
        )
    }

    fn scopes(&self) -> &[&str] {
        self.scopes
    }

    async fn user(&self, tokens: &Tokens<'_>) -> Result<Profile, Error> {
        // Facebook's `/me` isn't an OpenID Connect userinfo endpoint,
        // it answers `id`, `name`, `email`, and `picture.data.url`, so
        // it is read directly instead of through `Tokens::user_info`,
        // through the shared hardened fetch every driver uses: token
        // in the header, no redirects, a 1 MiB cap, and errors that
        // name the status without echoing the body.
        let claims = fetch_json(
            "Facebook",
            format!(
                "https://graph.facebook.com/{}/me?fields=id,name,email,picture.type(large)",
                self.version
            ),
            tokens.access_token(),
        )
        .await?;
        map_profile(&claims)
    }
}

/// Map a Facebook `/me` response to a profile. The response is
/// untrusted input: a missing or blank `id` fails the login (an
/// empty id would link every such login to one account), the avatar
/// is kept only as an `https` URL, and blank or oversized fields
/// become `None` instead of values later code treats as present.
fn map_profile(claims: &Value) -> Result<Profile, Error> {
    let id = require_id("Facebook", claims, "id")?;
    let avatar = claims
        .get("picture")
        .and_then(|picture| picture.get("data"))
        .and_then(|data| avatar_field(data, "url"));
    let mut mapped = profile(id, claims.clone());
    mapped.name = string_field(claims, "name");
    // Facebook's `/me` response carries no `email_verified`
    // field, so nothing here attests the address. Mark it
    // unverified and let the app decide: `verified_email()`
    // filters it out, so a Facebook login never links an
    // account by email on its own. (Facebook does require
    // email confirmation at signup, but that is the account
    // process, not an attestation in this response.)
    mapped.email = email_field(claims, "email", false);
    mapped.avatar = avatar;
    Ok(mapped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facebook_endpoints_use_the_default_graph_version() {
        assert_eq!(DEFAULT_GRAPH_API_VERSION, "v27.0");
        for driver in [FacebookDriver::new(), FacebookDriver::default()] {
            assert_eq!(driver.version(), DEFAULT_GRAPH_API_VERSION);
            assert_eq!(
                driver.authorize_url(),
                format!("https://www.facebook.com/{DEFAULT_GRAPH_API_VERSION}/dialog/oauth")
            );
            assert_eq!(
                driver.token_url(),
                format!(
                    "https://graph.facebook.com/{DEFAULT_GRAPH_API_VERSION}/oauth/access_token"
                )
            );
            assert_eq!(driver.scopes(), ["email", "public_profile"]);
        }
    }

    #[test]
    fn facebook_endpoints_use_a_custom_graph_version() {
        let driver = FacebookDriver::new().with_version("v25.0").unwrap();
        assert_eq!(driver.version(), "v25.0");
        assert_eq!(
            driver.authorize_url(),
            "https://www.facebook.com/v25.0/dialog/oauth"
        );
        assert_eq!(
            driver.token_url(),
            "https://graph.facebook.com/v25.0/oauth/access_token"
        );
        // A custom version keeps the scopes, and custom scopes
        // keep the version.
        let driver = driver.with_scopes(&["email", "public_profile", "user_birthday"]);
        assert_eq!(driver.version(), "v25.0");
        assert_eq!(
            driver.scopes(),
            ["email", "public_profile", "user_birthday"]
        );
    }

    #[test]
    fn facebook_custom_graph_version_shape_is_enforced() {
        for bad in ["25.0", "v25", "v25.0/me", "../me", "latest", ""] {
            assert!(FacebookDriver::new().with_version(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn profile_without_an_id_fails_the_login() {
        for claims in [
            serde_json::json!({"name": "Ada"}),
            serde_json::json!({"id": ""}),
            serde_json::json!({"id": "   "}),
            serde_json::json!({"id": null}),
            serde_json::json!(["not", "an", "object"]),
        ] {
            assert!(map_profile(&claims).is_err(), "{claims}");
        }
    }

    #[test]
    fn profile_mapping_drops_untrusted_fields() {
        let profile = map_profile(&serde_json::json!({
            "id": "1023456789",
            "name": "  Ada Lovelace  ",
            "email": "not an address",
            "picture": {"data": {"url": "javascript:alert(1)"}},
        }))
        .expect("a profile with an id maps");
        assert_eq!(profile.id, "1023456789");
        assert_eq!(profile.name.as_deref(), Some("Ada Lovelace"));
        assert!(profile.email.is_none());
        assert!(profile.avatar.is_none());
    }

    #[test]
    fn profile_email_is_never_verified() {
        let profile = map_profile(&serde_json::json!({
            "id": 1023456789,
            "email": "ada@example.com",
            "picture": {"data": {"url": "https://example.com/ada.jpg"}},
        }))
        .expect("a numeric id maps");
        assert_eq!(profile.id, "1023456789");
        let email = profile.email.expect("the address is carried");
        assert_eq!(email.address, "ada@example.com");
        assert!(!email.verified);
        assert_eq!(
            profile.avatar.as_deref(),
            Some("https://example.com/ada.jpg")
        );
    }
}
