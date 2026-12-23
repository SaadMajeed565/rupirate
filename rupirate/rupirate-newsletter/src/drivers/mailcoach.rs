//! The Mailcoach driver.
//!
//! Mailcoach is self-hostable, so this is the one driver with a
//! configurable endpoint. The base URL is validated hard: `https`
//! only (plain `http` only for a loopback development install),
//! no credentials, query, or fragment, and cloud metadata
//! addresses are refused outright, so a configuration value
//! cannot turn the driver into a server-side request forgery
//! tool. The token travels in the `Authorization` header only.
//!
//! For everything beyond list membership (campaigns, templates,
//! automations, transactional mail) use `rupirate-mailcoach-sdk`;
//! this driver deliberately covers only the newsletter layer so
//! the two packages compose instead of duplicating each other.

use std::sync::Arc;
use std::time::Duration;

use crate::address::{percent_encode, validate_tags, EmailAddress, ListId};
use crate::drivers::{
    data_object, id_field, text_field, DriverCore, DriverFuture, NewsletterDriver,
};
use crate::error::NewsletterError;
use crate::secret::ApiKey;
use crate::transport::NewsletterTransport;
use crate::types::{MailingList, SubscribeOptions, Subscriber, SubscriberStatus};

/// Mailcoach email lists.
///
/// A list id is the email-list UUID. Tags, merge fields (as
/// `extra_attributes`), and double opt-in (Mailcoach sends its
/// confirmation mail unless `skip_confirmation` is set) are all
/// native.
pub struct Mailcoach {
    core: DriverCore,
    /// Normalized API base, no trailing slash, ends with `/api`.
    base_url: String,
}

impl std::fmt::Debug for Mailcoach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mailcoach")
            .field("base_url", &self.base_url)
            .field("key", &self.core.key)
            .finish()
    }
}

impl Mailcoach {
    /// Build the driver from an API token and the Mailcoach base
    /// URL (`https://my-app.mailcoach.app`, with or without the
    /// `/api` suffix).
    ///
    /// # Errors
    ///
    /// [`NewsletterError::Configuration`] for an empty or
    /// malformed token, or a base URL outside the accepted shape
    /// described in the module documentation.
    pub fn new(api_token: &str, base_url: &str) -> Result<Self, NewsletterError> {
        Ok(Self {
            core: DriverCore::new("mailcoach", ApiKey::new(api_token)?),
            base_url: normalize_base_url(base_url)?,
        })
    }

    #[must_use]
    pub fn with_transport(mut self, transport: Arc<dyn NewsletterTransport>) -> Self {
        self.core = self.core.with_transport(transport);
        self
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.core = self.core.with_timeout(timeout);
        self
    }

    fn headers(&self) -> Vec<(String, String)> {
        vec![
            (
                "Authorization".to_string(),
                format!("Bearer {}", self.core.key.expose()),
            ),
            ("Accept".to_string(), "application/json".to_string()),
        ]
    }

    fn parse_subscriber(
        &self,
        list: &ListId,
        email: &EmailAddress,
        object: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<Subscriber, NewsletterError> {
        match text_field(object, "email") {
            Some(returned) if returned.eq_ignore_ascii_case(email.as_str()) => {}
            _ => return Err(self.core.malformed()),
        }
        let status = match text_field(object, "status").as_deref() {
            Some("subscribed") => SubscriberStatus::Subscribed,
            Some("unconfirmed" | "pending") => SubscriberStatus::Pending,
            Some("unsubscribed") => SubscriberStatus::Unsubscribed,
            Some(other) => SubscriberStatus::Unknown(other.to_string()),
            // A fresh create can omit status; the caller knows
            // whether confirmation was skipped, and subscribe
            // fills that in. Everywhere else a missing status is
            // unknown, never assumed subscribed.
            None => SubscriberStatus::Unknown("unknown".to_string()),
        };
        let tags = object
            .get("tags")
            .and_then(|value| value.as_array())
            .map(|tags| {
                tags.iter()
                    .filter_map(|tag| match tag {
                        serde_json::Value::String(name) => {
                            Some(crate::address::sanitize_provider_text(name, 100))
                        }
                        serde_json::Value::Object(tag) => text_field(tag, "name"),
                        _ => None,
                    })
                    .filter(|tag| !tag.is_empty())
                    .take(crate::address::MAX_TAGS)
                    .collect()
            })
            .unwrap_or_default();
        Ok(Subscriber {
            email: email.clone(),
            list_id: list.clone(),
            status,
            provider_id: id_field(object, "uuid"),
            first_name: text_field(object, "first_name"),
            last_name: text_field(object, "last_name"),
            tags,
        })
    }

    /// Find the subscriber UUID for an address on a list. The
    /// returned record's email must match the address asked
    /// about: acting on a different subscriber because a filter
    /// misbehaved would unsubscribe the wrong person.
    async fn find_uuid(
        &self,
        list: &ListId,
        email: &EmailAddress,
    ) -> Result<Option<(String, serde_json::Map<String, serde_json::Value>)>, NewsletterError> {
        let url = format!(
            "{}/email-lists/{}/subscribers?filter[email]={}",
            self.base_url,
            list.as_str(),
            percent_encode(email.as_str())
        );
        let answer = self
            .core
            .execute("GET", url, self.headers(), None, true)
            .await?;
        if answer.status == 404 {
            return Ok(None);
        }
        let object = self.core.json_object(&answer)?;
        let data = object
            .get("data")
            .and_then(|value| value.as_array())
            .ok_or_else(|| self.core.malformed())?;
        for entry in data.iter().take(10) {
            let Some(entry) = entry.as_object() else {
                return Err(self.core.malformed());
            };
            let matches = text_field(entry, "email")
                .is_some_and(|returned| returned.eq_ignore_ascii_case(email.as_str()));
            if matches {
                let uuid = id_field(entry, "uuid").ok_or_else(|| self.core.malformed())?;
                // The UUID goes into a request path; hold it to
                // the same shape as a list id.
                ListId::new(&uuid).map_err(|_| self.core.malformed())?;
                return Ok(Some((uuid, entry.clone())));
            }
        }
        Ok(None)
    }
}

/// Validate and normalize the Mailcoach base URL, appending
/// `/api` when missing. See the module documentation for the
/// rules; every refusal is a configuration error that does not
/// echo the URL.
fn normalize_base_url(raw: &str) -> Result<String, NewsletterError> {
    let invalid = || {
        NewsletterError::Configuration(
            "mailcoach endpoint must be an https url without credentials, query, or fragment",
        )
    };
    let url = raw.trim().trim_end_matches('/');
    if url.is_empty()
        || url.len() > 2048
        || url.contains(['?', '#', '\\'])
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(invalid());
    }
    let (scheme, rest) = url.split_once("://").ok_or_else(invalid)?;
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, format!("/{path}")),
        None => (rest, String::new()),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err(invalid());
    }
    // Split host and port properly, brackets included: ad-hoc
    // trimming is how `[::ffff:127.0.0.1]` smuggled loopback in.
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']').ok_or_else(invalid)?;
        let port = match tail.strip_prefix(':') {
            Some(port) => Some(port),
            None if tail.is_empty() => None,
            None => return Err(invalid()),
        };
        (host.to_ascii_lowercase(), port)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_ascii_lowercase(), Some(port)),
            None => (authority.to_ascii_lowercase(), None),
        }
    };
    if let Some(port) = port {
        match port.parse::<u32>() {
            Ok(1..=65535) => {}
            _ => return Err(invalid()),
        }
    }
    let host = host.trim_end_matches('.').to_string();
    // Cloud metadata endpoints are never a Mailcoach install,
    // trailing dot or not.
    if host == "169.254.169.254"
        || host == "metadata.google.internal"
        || host == "metadata"
        || host == "100.100.100.200"
    {
        return Err(invalid());
    }
    let loopback = host == "localhost" || host == "127.0.0.1" || host == "::1";
    match scheme {
        "https" => {}
        "http" if loopback => {}
        _ => return Err(invalid()),
    }
    if !loopback {
        // IP literals must be public: private, loopback,
        // link-local, translated/mapped forms, and alternate
        // IPv4 spellings (127.1, 0x7f.0.0.1) are refused.
        // Hostnames must be ordinary dotted DNS names. A public
        // name resolving privately (DNS rebinding) cannot be
        // pinned by the framework client and stays an egress-
        // control concern, as documented.
        if let Ok(ip) = host.parse::<std::net::IpAddr>() {
            let public = match ip {
                std::net::IpAddr::V4(v4) => {
                    !v4.is_private()
                        && !v4.is_loopback()
                        && !v4.is_link_local()
                        && !v4.is_multicast()
                        && !v4.is_unspecified()
                        && !v4.is_broadcast()
                        && !v4.is_documentation()
                        && v4.octets()[0] != 0
                        && v4.octets()[0] < 240
                        && !(v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]))
                        && !(v4.octets()[0] == 198 && (18..=19).contains(&v4.octets()[1]))
                }
                std::net::IpAddr::V6(v6) => {
                    let seg = v6.segments();
                    v6.to_ipv4_mapped().is_none()
                        && !(seg[0..4] == [0, 0, 0, 0] && seg[4] == 0xffff)
                        && !v6.is_loopback()
                        && !v6.is_unspecified()
                        && !v6.is_multicast()
                        && (seg[0] & 0xfe00) != 0xfc00
                        && (seg[0] & 0xffc0) != 0xfe80
                        && (seg[0] & 0xffc0) != 0xfec0
                        && !(seg[0] == 0x0064 && seg[1] == 0xff9b)
                        && !(seg[0] == 0x2001 && seg[1] == 0x0db8)
                        && !(seg[0] == 0x2002)
                        // IPv4-compatible ::a.b.c.d (judged as
                        // never-public here: a Mailcoach install
                        // has a real hostname), Teredo
                        // 2001::/32, benchmarking 2001:2::/48,
                        // ORCHID 2001:20::/28, discard-only
                        // 100::/64, SRv6 SIDs 5f00::/16, and
                        // documentation 3fff::/20.
                        && seg[0..6] != [0, 0, 0, 0, 0, 0]
                        && !(seg[0] == 0x2001 && seg[1] == 0x0000)
                        && !(seg[0] == 0x2001 && seg[1] == 0x0002)
                        && !(seg[0] == 0x2001 && (0x0010..=0x003f).contains(&seg[1]))
                        && !(seg[0] == 0x0100 && seg[1..4] == [0, 0, 0])
                        && seg[0] != 0x5f00
                        && !(seg[0] == 0x3fff && seg[1] < 0x1000)
                }
            };
            if !public {
                return Err(invalid());
            }
        } else {
            // Alternate IPv4 spellings and malformed labels.
            let labels: Vec<&str> = host.split('.').collect();
            let numericish = labels.iter().all(|label| {
                label
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || b == b'x' || b == b'X')
            });
            if !host.contains('.')
                || numericish
                || labels.iter().any(|label| {
                    label.is_empty()
                        || label.len() > 63
                        || label.starts_with('-')
                        || label.ends_with('-')
                        || !label
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
            {
                return Err(invalid());
            }
        }
    }
    // Path segments: no dot segments, encoded or not.
    if path.split('/').any(|segment| {
        let decoded = segment.replace("%2e", ".").replace("%2E", ".");
        decoded == ".." || decoded == "."
    }) {
        return Err(invalid());
    }
    let base = format!("{scheme}://{authority}{path}");
    if base.ends_with("/api") {
        Ok(base)
    } else {
        Ok(format!("{base}/api"))
    }
}

impl NewsletterDriver for Mailcoach {
    fn name(&self) -> &'static str {
        "mailcoach"
    }

    fn subscribe<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
        options: &'a SubscribeOptions,
    ) -> DriverFuture<'a, Subscriber> {
        Box::pin(async move {
            let validated = options.validated()?;
            if !options.updates_existing() {
                // Mailcoach create-or-update is the API's shape;
                // refusing beats pretending a check happened.
                return Err(NewsletterError::Unsupported {
                    provider: "mailcoach",
                    feature: "subscribe without updating an existing subscriber",
                });
            }
            let mut body = serde_json::Map::new();
            body.insert("email".into(), email.as_str().into());
            // Double opt-in sends no profile data: this endpoint
            // create-or-updates, so names, tags, and extra
            // attributes from an unconfirmed submission would
            // overwrite an existing subscriber's profile. The
            // caller can set them after confirmation.
            let profile = !options.is_double_opt_in();
            if profile {
                if let Some(first) = &validated.first_name {
                    body.insert("first_name".into(), first.clone().into());
                }
                if let Some(last) = &validated.last_name {
                    body.insert("last_name".into(), last.clone().into());
                }
            }
            if profile && !validated.tags.is_empty() {
                body.insert("tags".into(), serde_json::json!(validated.tags));
            }
            if profile && !validated.merge_fields.is_empty() {
                let attributes: serde_json::Map<String, serde_json::Value> = validated
                    .merge_fields
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone().into()))
                    .collect();
                body.insert("extra_attributes".into(), attributes.into());
            }
            // Double opt-in is Mailcoach's default confirmation
            // mail; single opt-in is the explicit skip. The flag
            // is always sent so the account default cannot flip
            // the semantics under the caller.
            body.insert(
                "skip_confirmation".into(),
                (!options.is_double_opt_in()).into(),
            );
            let answer = self
                .core
                .execute(
                    "POST",
                    format!(
                        "{}/email-lists/{}/subscribers",
                        self.base_url,
                        list.as_str()
                    ),
                    self.headers(),
                    Some(body.into()),
                    false,
                )
                .await?;
            let object = data_object(&self.core, &answer)?;
            let mut subscriber = self.parse_subscriber(list, email, &object)?;
            if matches!(subscriber.status, SubscriberStatus::Unknown(_))
                && text_field(&object, "status").is_none()
            {
                subscriber.status = if options.is_double_opt_in() {
                    SubscriberStatus::Pending
                } else {
                    SubscriberStatus::Subscribed
                };
            }
            if subscriber.tags.is_empty() && !options.is_double_opt_in() {
                subscriber.tags = validated.tags;
            }
            Ok(subscriber)
        })
    }

    fn unsubscribe<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
    ) -> DriverFuture<'a, ()> {
        Box::pin(async move {
            let Some((uuid, _)) = self.find_uuid(list, email).await? else {
                return Ok(());
            };
            self.core
                .execute(
                    "POST",
                    format!("{}/subscribers/{uuid}/unsubscribe", self.base_url),
                    self.headers(),
                    None,
                    true,
                )
                .await?;
            Ok(())
        })
    }

    fn get_subscriber<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
    ) -> DriverFuture<'a, Option<Subscriber>> {
        Box::pin(async move {
            let Some((_, object)) = self.find_uuid(list, email).await? else {
                return Ok(None);
            };
            Ok(Some(self.parse_subscriber(list, email, &object)?))
        })
    }

    fn add_tags<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
        tags: &'a [String],
    ) -> DriverFuture<'a, ()> {
        Box::pin(async move { self.set_tags(list, email, tags, "POST").await })
    }

    fn remove_tags<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
        tags: &'a [String],
    ) -> DriverFuture<'a, ()> {
        Box::pin(async move { self.set_tags(list, email, tags, "DELETE").await })
    }

    fn delete_subscriber<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
    ) -> DriverFuture<'a, ()> {
        Box::pin(async move {
            let Some((uuid, _)) = self.find_uuid(list, email).await? else {
                return Ok(());
            };
            self.core
                .execute(
                    "DELETE",
                    format!("{}/subscribers/{uuid}", self.base_url),
                    self.headers(),
                    None,
                    true,
                )
                .await?;
            Ok(())
        })
    }

    fn lists(&self) -> DriverFuture<'_, Vec<MailingList>> {
        Box::pin(async move {
            let answer = self
                .core
                .execute(
                    "GET",
                    format!("{}/email-lists", self.base_url),
                    self.headers(),
                    None,
                    false,
                )
                .await?;
            let object = self.core.json_object(&answer)?;
            let lists = object
                .get("data")
                .and_then(|value| value.as_array())
                .ok_or_else(|| self.core.malformed())?;
            let mut out = Vec::new();
            for entry in lists.iter().take(100) {
                let Some(entry) = entry.as_object() else {
                    return Err(self.core.malformed());
                };
                let Some(id) = id_field(entry, "uuid") else {
                    continue;
                };
                let Ok(id) = ListId::new(&id) else {
                    continue;
                };
                out.push(MailingList {
                    id,
                    name: text_field(entry, "name").unwrap_or_default(),
                    member_count: entry
                        .get("subscribers_count")
                        .and_then(|count| count.as_u64()),
                });
            }
            Ok(out)
        })
    }
}

impl Mailcoach {
    async fn set_tags(
        &self,
        list: &ListId,
        email: &EmailAddress,
        tags: &[String],
        method: &'static str,
    ) -> Result<(), NewsletterError> {
        let tags = validate_tags(tags)?;
        if tags.is_empty() {
            return Ok(());
        }
        let Some((uuid, _)) = self.find_uuid(list, email).await? else {
            return Err(NewsletterError::Provider {
                provider: "mailcoach",
                status: 404,
                code: None,
            });
        };
        self.core
            .execute(
                method,
                format!("{}/subscribers/{uuid}/tags", self.base_url),
                self.headers(),
                Some(serde_json::json!({ "tags": tags })),
                false,
            )
            .await?;
        Ok(())
    }
}
