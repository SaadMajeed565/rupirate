//! The Mailchimp driver.
//!
//! The datacenter is read from the API key's suffix (`...-us1`)
//! and validated before it becomes part of the host, so a crafted
//! key cannot point the driver at another host. The key travels
//! in the `Authorization` header only, never in the URL.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use md5::{Digest, Md5};

use crate::address::{validate_tags, EmailAddress, ListId};
use crate::drivers::{id_field, text_field, DriverCore, DriverFuture, NewsletterDriver};
use crate::error::NewsletterError;
use crate::secret::ApiKey;
use crate::transport::NewsletterTransport;
use crate::types::{MailingList, SubscribeOptions, Subscriber, SubscriberStatus};

/// Mailchimp mailing lists (audiences).
///
/// A list id is the audience id from the Mailchimp dashboard.
/// Tags, merge fields, and double opt-in (`pending` status, which
/// makes Mailchimp send its confirmation email) are all native.
pub struct Mailchimp {
    core: DriverCore,
    base_url: String,
    authorization: String,
}

impl std::fmt::Debug for Mailchimp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mailchimp")
            .field("base_url", &self.base_url)
            .field("key", &self.core.key)
            .finish()
    }
}

impl Mailchimp {
    /// Build the driver from a Mailchimp API key
    /// (`<hex>-<datacenter>`, for example `abc123-us1`).
    ///
    /// # Errors
    ///
    /// [`NewsletterError::Configuration`] when the key is empty or
    /// malformed, or the datacenter suffix is not a plausible
    /// Mailchimp datacenter (`us1`, `eu2`, ...). The suffix
    /// becomes part of the request host, so it is held to
    /// letters-then-digits and nothing else.
    pub fn new(api_key: &str) -> Result<Self, NewsletterError> {
        let key = ApiKey::new(api_key)?;
        let datacenter = key
            .expose()
            .rsplit_once('-')
            .map(|(_, suffix)| suffix)
            .filter(|suffix| {
                let split = suffix.find(|c: char| c.is_ascii_digit());
                match split {
                    Some(index) => {
                        let (letters, digits) = suffix.split_at(index);
                        (2..=3).contains(&letters.len())
                            && letters.bytes().all(|b| b.is_ascii_lowercase())
                            && (1..=2).contains(&digits.len())
                            && digits.bytes().all(|b| b.is_ascii_digit())
                    }
                    None => false,
                }
            })
            .ok_or(NewsletterError::Configuration(
                "mailchimp api key must end in a datacenter suffix such as -us1",
            ))?;
        let authorization = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("rupirate:{}", key.expose()))
        );
        Ok(Self {
            base_url: format!("https://{datacenter}.api.mailchimp.com/3.0"),
            authorization,
            core: DriverCore::new("mailchimp", key),
        })
    }

    /// Use a custom transport (tests, egress rules).
    #[must_use]
    pub fn with_transport(mut self, transport: Arc<dyn NewsletterTransport>) -> Self {
        self.core = self.core.with_transport(transport);
        self
    }

    /// Set the provider timeout (clamped to 1 to 60 seconds).
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.core = self.core.with_timeout(timeout);
        self
    }

    fn headers(&self) -> Vec<(String, String)> {
        vec![("Authorization".to_string(), self.authorization.clone())]
    }

    fn member_url(&self, list: &ListId, email: &EmailAddress) -> String {
        format!(
            "{}/lists/{}/members/{}",
            self.base_url,
            list.as_str(),
            member_hash(email)
        )
    }

    fn parse_subscriber(
        &self,
        list: &ListId,
        email: &EmailAddress,
        object: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<Subscriber, NewsletterError> {
        // The provider must be talking about the address we asked
        // about. A mismatch is malformed, never a subscriber we
        // hand back as if it were them.
        match text_field(object, "email_address") {
            Some(returned) if returned.eq_ignore_ascii_case(email.as_str()) => {}
            _ => return Err(self.core.malformed()),
        }
        let status = match text_field(object, "status").as_deref() {
            Some("subscribed") => SubscriberStatus::Subscribed,
            Some("pending") => SubscriberStatus::Pending,
            Some("unsubscribed") => SubscriberStatus::Unsubscribed,
            Some("cleaned") => SubscriberStatus::Cleaned,
            Some("archived") => SubscriberStatus::Archived,
            Some(other) => SubscriberStatus::Unknown(other.to_string()),
            None => return Err(self.core.malformed()),
        };
        let merge = object
            .get("merge_fields")
            .and_then(|value| value.as_object());
        let tags = object
            .get("tags")
            .and_then(|value| value.as_array())
            .map(|tags| {
                tags.iter()
                    .filter_map(|tag| tag.as_object())
                    .filter_map(|tag| text_field(tag, "name"))
                    .take(crate::address::MAX_TAGS)
                    .collect()
            })
            .unwrap_or_default();
        Ok(Subscriber {
            email: email.clone(),
            list_id: list.clone(),
            status,
            provider_id: id_field(object, "id"),
            first_name: merge.and_then(|fields| text_field(fields, "FNAME")),
            last_name: merge.and_then(|fields| text_field(fields, "LNAME")),
            tags,
        })
    }
}

/// Mailchimp's member identifier: the MD5 of the lowercased email
/// address. This is Mailchimp's protocol definition, not a
/// security hash.
fn member_hash(email: &EmailAddress) -> String {
    let digest = Md5::digest(email.as_str().as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl NewsletterDriver for Mailchimp {
    fn name(&self) -> &'static str {
        "mailchimp"
    }

    fn subscribe<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
        options: &'a SubscribeOptions,
    ) -> DriverFuture<'a, Subscriber> {
        Box::pin(async move {
            let validated = options.validated()?;
            let status = if options.is_double_opt_in() {
                "pending"
            } else {
                "subscribed"
            };
            let mut merge_fields = serde_json::Map::new();
            if let Some(first) = &validated.first_name {
                merge_fields.insert("FNAME".into(), first.clone().into());
            }
            if let Some(last) = &validated.last_name {
                merge_fields.insert("LNAME".into(), last.clone().into());
            }
            for (key, value) in &validated.merge_fields {
                merge_fields.insert(key.clone(), value.clone().into());
            }
            let mut body = serde_json::Map::new();
            body.insert("email_address".into(), email.as_str().into());
            // Double opt-in sends no profile data: anyone can
            // submit a victim's address to a public form, and
            // merge fields (or tags below) would overwrite the
            // existing member's profile before any confirmation.
            // The caller can set them after the member confirms.
            if !merge_fields.is_empty() && !options.is_double_opt_in() {
                body.insert("merge_fields".into(), merge_fields.into());
            }
            // With update_existing, PUT upserts. Single opt-in
            // sets the status explicitly (the caller asserts the
            // address confirmed). Double opt-in must not: anyone
            // can submit a victim's address to a public form, and
            // an explicit status=pending would demote an already
            // subscribed member. status_if_new alone leaves an
            // existing member untouched and starts confirmation
            // only for a new one. Without update_existing, POST
            // creates only and Mailchimp errors if the member
            // exists.
            let (method, url) = if options.updates_existing() {
                if !options.is_double_opt_in() {
                    body.insert("status".into(), status.into());
                }
                body.insert("status_if_new".into(), status.into());
                ("PUT", self.member_url(list, email))
            } else {
                body.insert("status".into(), status.into());
                (
                    "POST",
                    format!("{}/lists/{}/members", self.base_url, list.as_str()),
                )
            };
            let answer = self
                .core
                .execute(method, url, self.headers(), Some(body.into()), false)
                .await?;
            let object = self.core.json_object(&answer)?;
            let mut subscriber = self.parse_subscriber(list, email, &object)?;
            if !validated.tags.is_empty() && !options.is_double_opt_in() {
                self.add_tags(list, email, &validated.tags).await?;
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
            // PATCH the status; never DELETE (that archives) and
            // never touch any other member. A 404 means the goal
            // state already holds.
            let answer = self
                .core
                .execute(
                    "PATCH",
                    self.member_url(list, email),
                    self.headers(),
                    Some(serde_json::json!({ "status": "unsubscribed" })),
                    true,
                )
                .await?;
            let _ = answer;
            Ok(())
        })
    }

    fn get_subscriber<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
    ) -> DriverFuture<'a, Option<Subscriber>> {
        Box::pin(async move {
            let answer = self
                .core
                .execute(
                    "GET",
                    self.member_url(list, email),
                    self.headers(),
                    None,
                    true,
                )
                .await?;
            if answer.status == 404 {
                return Ok(None);
            }
            let object = self.core.json_object(&answer)?;
            Ok(Some(self.parse_subscriber(list, email, &object)?))
        })
    }

    fn add_tags<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
        tags: &'a [String],
    ) -> DriverFuture<'a, ()> {
        Box::pin(async move { self.set_tags(list, email, tags, "active").await })
    }

    fn remove_tags<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
        tags: &'a [String],
    ) -> DriverFuture<'a, ()> {
        Box::pin(async move { self.set_tags(list, email, tags, "inactive").await })
    }

    fn delete_subscriber<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
    ) -> DriverFuture<'a, ()> {
        Box::pin(async move {
            // Mailchimp's permanent delete (the GDPR erasure),
            // not archive. Idempotent on 404.
            self.core
                .execute(
                    "POST",
                    format!("{}/actions/delete-permanent", self.member_url(list, email)),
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
                    format!("{}/lists?count=100", self.base_url),
                    self.headers(),
                    None,
                    false,
                )
                .await?;
            let object = self.core.json_object(&answer)?;
            let lists = object
                .get("lists")
                .and_then(|value| value.as_array())
                .ok_or_else(|| self.core.malformed())?;
            let mut out = Vec::new();
            for entry in lists.iter().take(100) {
                let Some(entry) = entry.as_object() else {
                    return Err(self.core.malformed());
                };
                let Some(id) = id_field(entry, "id") else {
                    continue;
                };
                let Ok(id) = ListId::new(&id) else {
                    continue;
                };
                out.push(MailingList {
                    id,
                    name: text_field(entry, "name").unwrap_or_default(),
                    member_count: entry
                        .get("stats")
                        .and_then(|stats| stats.get("member_count"))
                        .and_then(|count| count.as_u64()),
                });
            }
            Ok(out)
        })
    }
}

impl Mailchimp {
    async fn set_tags(
        &self,
        list: &ListId,
        email: &EmailAddress,
        tags: &[String],
        status: &'static str,
    ) -> Result<(), NewsletterError> {
        let tags = validate_tags(tags)?;
        if tags.is_empty() {
            return Ok(());
        }
        let body = serde_json::json!({
            "tags": tags
                .iter()
                .map(|tag| serde_json::json!({ "name": tag, "status": status }))
                .collect::<Vec<_>>(),
        });
        self.core
            .execute(
                "POST",
                format!("{}/tags", self.member_url(list, email)),
                self.headers(),
                Some(body),
                false,
            )
            .await?;
        Ok(())
    }
}
