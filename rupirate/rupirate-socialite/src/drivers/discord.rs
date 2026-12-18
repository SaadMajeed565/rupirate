use laravel::auth::social::{Driver, Error, Profile, Tokens};
use serde_json::Value;

use crate::profile::{check_scopes, email_field, fetch_json, profile, require_id, string_field};

/// Discord accounts.
///
/// Register it under the name `discord` (the service provider does
/// this for you) and set `DISCORD_CLIENT_ID` and
/// `DISCORD_CLIENT_SECRET`. The default scopes are `identify` and
/// `email`; the profile comes from `GET /users/@me`, and Discord
/// states whether the email is verified, so a verified address can
/// link an existing account.
#[derive(Debug, Clone)]
pub struct DiscordDriver {
    scopes: &'static [&'static str],
}

impl Default for DiscordDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl DiscordDriver {
    /// The provider name this driver registers under: the
    /// `{provider}` in the routes and the prefix of its client
    /// variables.
    pub const NAME: &'static str = "discord";

    /// A driver with the default scopes, `identify` and `email`.
    pub fn new() -> Self {
        Self {
            scopes: &["identify", "email"],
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
        let id = require_id("Discord", &raw, "id")?;
        let verified = raw.get("verified").and_then(Value::as_bool) == Some(true);
        let avatar = avatar_url(&id, string_field(&raw, "avatar").as_deref());
        let mut mapped = profile(id, raw.clone());
        mapped.name = string_field(&raw, "global_name").or_else(|| string_field(&raw, "username"));
        mapped.nickname = string_field(&raw, "username");
        mapped.email = email_field(&raw, "email", verified);
        mapped.avatar = avatar;
        Ok(mapped)
    }
}

/// The CDN avatar for a user. The hash comes from the provider, so
/// it is accepted only as plain alphanumeric text; anything else
/// falls back to Discord's default avatar for the account, or to no
/// avatar when the ID is not a snowflake.
fn avatar_url(id: &str, hash: Option<&str>) -> Option<String> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if let Some(hash) = hash.filter(|hash| {
        hash.len() <= 64 && hash.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }) {
        let extension = if hash.starts_with("a_") { "gif" } else { "png" };
        return Some(format!(
            "https://cdn.discordapp.com/avatars/{id}/{hash}.{extension}"
        ));
    }
    let snowflake: u64 = id.parse().ok()?;
    Some(format!(
        "https://cdn.discordapp.com/embed/avatars/{}.png",
        (snowflake >> 22) % 6
    ))
}

impl Driver for DiscordDriver {
    fn authorize_url(&self) -> String {
        "https://discord.com/oauth2/authorize".to_owned()
    }

    fn token_url(&self) -> String {
        "https://discord.com/api/oauth2/token".to_owned()
    }

    fn scopes(&self) -> &[&str] {
        self.scopes
    }

    async fn user(&self, tokens: &Tokens<'_>) -> Result<Profile, Error> {
        let raw = fetch_json(
            "Discord",
            "https://discord.com/api/users/@me".to_owned(),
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
    fn maps_a_discord_profile() {
        let mapped = DiscordDriver::map_profile(json!({
            "id": "80351110224678912",
            "username": "ada",
            "global_name": "Ada Lovelace",
            "avatar": "a_1a2b3c",
            "email": "ada@example.com",
            "verified": true
        }))
        .unwrap();
        assert_eq!(mapped.name.as_deref(), Some("Ada Lovelace"));
        assert_eq!(mapped.nickname.as_deref(), Some("ada"));
        assert!(mapped.email.unwrap().verified);
        assert_eq!(
            mapped.avatar.as_deref(),
            Some("https://cdn.discordapp.com/avatars/80351110224678912/a_1a2b3c.gif")
        );
    }

    #[test]
    fn unverified_and_hostile_shapes() {
        let mapped = DiscordDriver::map_profile(json!({
            "id": "80351110224678912",
            "username": "ada",
            "avatar": "../../etc/passwd",
            "email": "ada@example.com",
            "verified": "yes"
        }))
        .unwrap();
        assert!(
            !mapped.email.unwrap().verified,
            "only boolean true verifies"
        );
        assert!(
            mapped
                .avatar
                .unwrap()
                .starts_with("https://cdn.discordapp.com/embed/avatars/"),
            "a path-traversal hash falls back to the default avatar"
        );
        assert!(DiscordDriver::map_profile(json!({"username": "ada"})).is_err());
        // A hostile ID cannot smuggle path segments into the CDN URL.
        let mapped = DiscordDriver::map_profile(json!({
            "id": "../../evil",
            "username": "ada",
            "avatar": "a_1a2b3c"
        }))
        .unwrap();
        assert_eq!(mapped.avatar, None);
    }
}
