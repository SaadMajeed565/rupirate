use laravel::auth::social::{Driver, Error, Profile, Tokens};
use serde_json::Value;

use crate::profile::{
    avatar_field, check_scopes, email_field, fetch_json, profile, require_id, string_field,
};

/// Spotify accounts.
///
/// Register it under the name `spotify` (the service provider does
/// this for you) and set `SPOTIFY_CLIENT_ID` and
/// `SPOTIFY_CLIENT_SECRET`. The default scopes are
/// `user-read-private` and `user-read-email`; the profile comes
/// from `GET /v1/me`. Spotify does not state whether the email is
/// verified, so it is mapped as unverified.
#[derive(Debug, Clone)]
pub struct SpotifyDriver {
    scopes: &'static [&'static str],
}

impl Default for SpotifyDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl SpotifyDriver {
    /// The provider name this driver registers under: the
    /// `{provider}` in the routes and the prefix of its client
    /// variables.
    pub const NAME: &'static str = "spotify";

    /// A driver with the default scopes, `user-read-private` and
    /// `user-read-email`.
    pub fn new() -> Self {
        Self {
            scopes: &["user-read-private", "user-read-email"],
        }
    }

    /// Replaces the default scopes.
    ///
    /// # Panics
    ///
    /// Panics when the list is empty or a scope contains whitespace.
    pub fn with_scopes(mut self, scopes: &'static [&'static str]) -> Self {
        check_scopes(scopes);
        self.scopes = scopes;
        self
    }

    pub(crate) fn map_profile(raw: Value) -> Result<Profile, Error> {
        let id = require_id("Spotify", &raw, "id")?;
        let avatar = raw
            .get("images")
            .and_then(Value::as_array)
            .and_then(|images| images.iter().find_map(|image| avatar_field(image, "url")));
        let mut mapped = profile(id, raw.clone());
        mapped.name = string_field(&raw, "display_name");
        mapped.email = email_field(&raw, "email", false);
        mapped.avatar = avatar;
        Ok(mapped)
    }
}

impl Driver for SpotifyDriver {
    fn authorize_url(&self) -> String {
        "https://accounts.spotify.com/authorize".to_owned()
    }

    fn token_url(&self) -> String {
        "https://accounts.spotify.com/api/token".to_owned()
    }

    fn scopes(&self) -> &[&str] {
        self.scopes
    }

    async fn user(&self, tokens: &Tokens<'_>) -> Result<Profile, Error> {
        let raw = fetch_json(
            "Spotify",
            "https://api.spotify.com/v1/me".to_owned(),
            tokens.access_token(),
        )
        .await?;
        Self::map_profile(raw)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn maps_a_spotify_profile() {
        let mapped = SpotifyDriver::map_profile(json!({
            "id": "ada123",
            "display_name": "Ada",
            "email": "ada@example.com",
            "images": [{"url": "https://i.scdn.co/image/abc", "height": 300, "width": 300}]
        }))
        .unwrap();
        assert_eq!(mapped.name.as_deref(), Some("Ada"));
        assert!(!mapped.email.unwrap().verified);
        assert_eq!(
            mapped.avatar.as_deref(),
            Some("https://i.scdn.co/image/abc")
        );
    }

    #[test]
    fn hostile_profile_shapes() {
        assert!(SpotifyDriver::map_profile(json!({"display_name": "Ada"})).is_err());
        let mapped = SpotifyDriver::map_profile(json!({
            "id": "ada123",
            "images": [{"url": "data:image/svg+xml,<script>"}]
        }))
        .unwrap();
        assert_eq!(mapped.avatar, None);
    }
}
