use laravel::auth::social::{Driver, Email, Error, Profile, Tokens};
use serde_json::Value;

use crate::profile::{check_scopes, email_field, fetch_json, profile, require_id, string_field};

/// Bitbucket accounts.
///
/// Register it under the name `bitbucket` (the service provider
/// does this for you) and set `BITBUCKET_CLIENT_ID` and
/// `BITBUCKET_CLIENT_SECRET` to the OAuth consumer's key and
/// secret. The default scopes are `account` and `email`; the
/// profile comes from `GET /2.0/user`, and the email from
/// `GET /2.0/user/emails`, where Bitbucket states which address is
/// primary and confirmed. The profile ID is the account UUID with
/// its braces removed, which never changes when a username does.
#[derive(Debug, Clone)]
pub struct BitbucketDriver {
    scopes: &'static [&'static str],
}

impl Default for BitbucketDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl BitbucketDriver {
    /// The provider name this driver registers under: the
    /// `{provider}` in the routes and the prefix of its client
    /// variables.
    pub const NAME: &'static str = "bitbucket";

    /// A driver with the default scopes, `account` and `email`.
    pub fn new() -> Self {
        Self {
            scopes: &["account", "email"],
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

    pub(crate) fn map_profile(raw: Value, emails: Option<&Value>) -> Result<Profile, Error> {
        let uuid = require_id("Bitbucket", &raw, "uuid")?;
        let id = uuid
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
            .unwrap_or(&uuid)
            .to_owned();
        if id.is_empty()
            || id.len() > 64
            || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(Error::Provider(
                "Bitbucket's profile has no `uuid`".to_owned(),
            ));
        }
        let avatar = raw
            .pointer("/links/avatar")
            .and_then(|avatar| crate::profile::avatar_field(avatar, "href"));
        let mut mapped = profile(id, raw.clone());
        mapped.name = string_field(&raw, "display_name");
        mapped.nickname = string_field(&raw, "nickname").or_else(|| string_field(&raw, "username"));
        mapped.email = emails.and_then(map_email);
        mapped.avatar = avatar;
        Ok(mapped)
    }
}

/// The primary email from the `/user/emails` response, verified
/// only when Bitbucket says it is confirmed. Without a primary
/// address there is no email: picking an arbitrary secondary
/// address to link accounts by would be guessing.
fn map_email(emails: &Value) -> Option<Email> {
    let values = emails.get("values")?.as_array()?;
    let mut primaries = values
        .iter()
        .filter(|entry| entry.get("is_primary").and_then(Value::as_bool) == Some(true));
    let primary = primaries.next()?;
    if primaries.next().is_some() {
        // Two primaries are ambiguous; never first-wins an
        // account-linking address.
        return None;
    }
    let verified = primary.get("is_confirmed").and_then(Value::as_bool) == Some(true);
    // Confirmed or not, the address still has to be one
    // plausible address before it can link an account.
    email_field(primary, "email", verified)
}

impl Driver for BitbucketDriver {
    fn authorize_url(&self) -> String {
        "https://bitbucket.org/site/oauth2/authorize".to_owned()
    }

    fn token_url(&self) -> String {
        "https://bitbucket.org/site/oauth2/access_token".to_owned()
    }

    fn scopes(&self) -> &[&str] {
        self.scopes
    }

    async fn user(&self, tokens: &Tokens<'_>) -> Result<Profile, Error> {
        let raw = fetch_json(
            "Bitbucket",
            "https://api.bitbucket.org/2.0/user".to_owned(),
            tokens.access_token(),
        )
        .await?;
        // The email lookup is best-effort, like the framework's
        // GitHub driver: a profile without an email still logs in.
        let emails = fetch_json(
            "Bitbucket",
            "https://api.bitbucket.org/2.0/user/emails".to_owned(),
            tokens.access_token(),
        )
        .await
        .ok();
        Self::map_profile(raw, emails.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn maps_a_bitbucket_profile() {
        let emails = json!({"values": [
            {"email": "old@example.com", "is_primary": false, "is_confirmed": true},
            {"email": "ada@example.com", "is_primary": true, "is_confirmed": true}
        ]});
        let mapped = BitbucketDriver::map_profile(
            json!({
                "uuid": "{12345678-1234-1234-1234-123456789abc}",
                "display_name": "Ada Lovelace",
                "nickname": "ada",
                "links": {"avatar": {"href": "https://secure.gravatar.com/avatar/abc"}}
            }),
            Some(&emails),
        )
        .unwrap();
        assert_eq!(mapped.id, "12345678-1234-1234-1234-123456789abc");
        assert_eq!(mapped.nickname.as_deref(), Some("ada"));
        let email = mapped.email.unwrap();
        assert_eq!(email.address, "ada@example.com");
        assert!(email.verified);
    }

    #[test]
    fn audit_confirmed_primary_email_is_still_validated() {
        // A "confirmed" primary that is not one plausible address
        // must never become a verified account-linking email.
        for bad in [
            "ada@example.com, victim@example.com",
            "ada@@example.com",
            "ada@example.com\r\nBcc: victim@example.com",
        ] {
            let emails = json!({"values": [
                {"email": bad, "is_primary": true, "is_confirmed": true}
            ]});
            let mapped =
                BitbucketDriver::map_profile(json!({"uuid": "{abc}"}), Some(&emails)).unwrap();
            assert_eq!(mapped.email, None, "{bad:?}");
        }
        // Two primaries are ambiguous: no email, not first-wins.
        let emails = json!({"values": [
            {"email": "ada@example.com", "is_primary": true, "is_confirmed": true},
            {"email": "victim@example.com", "is_primary": true, "is_confirmed": true}
        ]});
        let mapped = BitbucketDriver::map_profile(json!({"uuid": "{abc}"}), Some(&emails)).unwrap();
        assert_eq!(mapped.email, None);
    }

    #[test]
    fn unconfirmed_primary_and_missing_uuid() {
        let emails = json!({"values": [
            {"email": "ada@example.com", "is_primary": true, "is_confirmed": false}
        ]});
        let mapped = BitbucketDriver::map_profile(json!({"uuid": "{abc}"}), Some(&emails)).unwrap();
        assert!(!mapped.email.unwrap().verified);
        assert!(BitbucketDriver::map_profile(json!({"uuid": "{}"}), None).is_err());
        assert!(BitbucketDriver::map_profile(json!({"uuid": "{{abc}}"}), None).is_err());
        assert!(BitbucketDriver::map_profile(json!({"uuid": "{a/b}"}), None).is_err());
        assert!(BitbucketDriver::map_profile(json!({}), None).is_err());
        // No primary address means no email, never a guessed one.
        let emails = json!({"values": [
            {"email": "ada@example.com", "is_primary": false, "is_confirmed": true}
        ]});
        let mapped = BitbucketDriver::map_profile(json!({"uuid": "{abc}"}), Some(&emails)).unwrap();
        assert_eq!(mapped.email, None);
    }
}
