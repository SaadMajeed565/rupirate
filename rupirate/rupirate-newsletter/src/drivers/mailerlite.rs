//! The MailerLite driver (the current `connect.mailerlite.com`
//! API). The endpoint is a fixed constant; the API key travels in
//! the `Authorization` header only.

use std::sync::Arc;
use std::time::Duration;

use crate::address::{percent_encode, EmailAddress, ListId};
use crate::drivers::{
    data_object, id_field, text_field, DriverCore, DriverFuture, NewsletterDriver,
};
use crate::error::NewsletterError;
use crate::secret::ApiKey;
use crate::transport::NewsletterTransport;
use crate::types::{MailingList, SubscribeOptions, Subscriber, SubscriberStatus};

const BASE_URL: &str = "https://connect.mailerlite.com/api";

/// MailerLite mailing lists (groups).
///
/// A list id is a group id. MailerLite has groups instead of
/// tags, so tag operations return
/// [`NewsletterError::Unsupported`] rather than quietly mapping
/// tags onto groups, which would subscribe people to lists they
/// never joined. Double opt-in uses the `unconfirmed` status;
/// whether MailerLite sends its confirmation email also depends
/// on the account's double opt-in setting.
pub struct MailerLite {
    core: DriverCore,
}

impl std::fmt::Debug for MailerLite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MailerLite")
            .field("key", &self.core.key)
            .finish()
    }
}

/// How strictly a subscriber response must prove membership of
/// the list being asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Membership {
    /// A read: missing or excluding membership means not on it.
    Require,
    /// A subscribe response, which may omit groups right after
    /// creation but must not exclude the list.
    AllowMissing,
    /// Existence only, whatever groups they are in: the double
    /// opt-in guard, where an existing subscriber in any group
    /// must be left untouched.
    Ignore,
}

impl MailerLite {
    /// # Errors
    ///
    /// [`NewsletterError::Configuration`] for an empty or
    /// malformed API key.
    pub fn new(api_key: &str) -> Result<Self, NewsletterError> {
        Ok(Self {
            core: DriverCore::new("mailerlite", ApiKey::new(api_key)?),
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

    fn subscriber_url(&self, email: &EmailAddress) -> String {
        format!("{BASE_URL}/subscribers/{}", percent_encode(email.as_str()))
    }

    fn parse_subscriber(
        &self,
        list: &ListId,
        email: &EmailAddress,
        object: &serde_json::Map<String, serde_json::Value>,
        membership: Membership,
    ) -> Result<Option<Subscriber>, NewsletterError> {
        match text_field(object, "email") {
            Some(returned) if returned.eq_ignore_ascii_case(email.as_str()) => {}
            _ => return Err(self.core.malformed()),
        }
        // A subscriber who is not in this group is not on this
        // list. On a read, missing membership evidence proves
        // nothing and fails closed; only the subscribe response
        // may omit it right after creation.
        let groups = object.get("groups").and_then(|value| value.as_array());
        if groups.is_none() && membership == Membership::Require {
            return Ok(None);
        }
        if let Some(groups) = groups.filter(|_| membership != Membership::Ignore) {
            let in_group = groups.iter().any(|group| {
                group
                    .as_object()
                    .and_then(|group| id_field(group, "id"))
                    .is_some_and(|id| id == list.as_str())
            });
            if !in_group {
                return Ok(None);
            }
        }
        let status = match text_field(object, "status").as_deref() {
            Some("active") => SubscriberStatus::Subscribed,
            Some("unconfirmed") => SubscriberStatus::Pending,
            Some("unsubscribed") => SubscriberStatus::Unsubscribed,
            Some("bounced" | "junk") => SubscriberStatus::Cleaned,
            Some(other) => SubscriberStatus::Unknown(other.to_string()),
            None => return Err(self.core.malformed()),
        };
        let fields = object.get("fields").and_then(|value| value.as_object());
        Ok(Some(Subscriber {
            email: email.clone(),
            list_id: list.clone(),
            status,
            provider_id: id_field(object, "id"),
            first_name: fields.and_then(|fields| text_field(fields, "name")),
            last_name: fields.and_then(|fields| text_field(fields, "last_name")),
            // MailerLite has no tags; see the type documentation.
            tags: Vec::new(),
        }))
    }

    fn unsupported_tags(&self) -> NewsletterError {
        NewsletterError::Unsupported {
            provider: "mailerlite",
            feature: "tags (MailerLite uses groups)",
        }
    }
}

impl NewsletterDriver for MailerLite {
    fn name(&self) -> &'static str {
        "mailerlite"
    }

    fn subscribe<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
        options: &'a SubscribeOptions,
    ) -> DriverFuture<'a, Subscriber> {
        Box::pin(async move {
            let validated = options.validated()?;
            if !validated.tags.is_empty() {
                return Err(self.unsupported_tags());
            }
            if !options.updates_existing() {
                return Err(NewsletterError::Unsupported {
                    provider: "mailerlite",
                    feature: "subscribe without updating an existing subscriber",
                });
            }
            if options.is_double_opt_in() {
                // MailerLite's upsert has no status_if_new: an
                // explicit `unconfirmed` would demote an existing
                // active subscriber when anyone submits their
                // address to a double opt-in form, and omitting
                // the status would create new subscribers active
                // without confirmation. So look first: an
                // existing subscriber (in any group) is returned
                // untouched, and only a genuinely new address is
                // created unconfirmed below.
                let answer = self
                    .core
                    .execute(
                        "GET",
                        self.subscriber_url(email),
                        self.headers(),
                        None,
                        true,
                    )
                    .await?;
                if answer.status != 404 {
                    let object = data_object(&self.core, &answer)?;
                    return self
                        .parse_subscriber(list, email, &object, Membership::Ignore)?
                        .ok_or_else(|| self.core.malformed());
                }
            }
            let mut fields = serde_json::Map::new();
            if let Some(first) = &validated.first_name {
                fields.insert("name".into(), first.clone().into());
            }
            if let Some(last) = &validated.last_name {
                fields.insert("last_name".into(), last.clone().into());
            }
            for (key, value) in &validated.merge_fields {
                fields.insert(key.clone(), value.clone().into());
            }
            let mut body = serde_json::Map::new();
            body.insert("email".into(), email.as_str().into());
            body.insert(
                "status".into(),
                if options.is_double_opt_in() {
                    "unconfirmed"
                } else {
                    "active"
                }
                .into(),
            );
            body.insert("groups".into(), serde_json::json!([list.as_str()]));
            // No profile fields on double opt-in either: an
            // unconfirmed submission must not set a profile the
            // confirmer never chose. Set them after confirmation.
            if !fields.is_empty() && !options.is_double_opt_in() {
                body.insert("fields".into(), fields.into());
            }
            let answer = self
                .core
                .execute(
                    "POST",
                    format!("{BASE_URL}/subscribers"),
                    self.headers(),
                    Some(body.into()),
                    false,
                )
                .await?;
            let object = data_object(&self.core, &answer)?;
            // The response may not echo group membership right
            // after creation; a missing groups field is accepted
            // here (parse_subscriber only rejects a present list
            // that excludes this group), but a present list that
            // excludes it means the subscribe did not land where
            // it was asked to.
            self.parse_subscriber(list, email, &object, Membership::AllowMissing)?
                .ok_or_else(|| self.core.malformed())
        })
    }

    fn unsubscribe<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
    ) -> DriverFuture<'a, ()> {
        Box::pin(async move {
            let _ = list;
            // MailerLite unsubscribe is account-wide for the
            // subscriber, not per group. That is the provider's
            // model; the documentation states it plainly so nobody
            // unsubscribes one list and silently loses the rest
            // without knowing. Idempotent on 404.
            self.core
                .execute(
                    "PUT",
                    self.subscriber_url(email),
                    self.headers(),
                    Some(serde_json::json!({ "status": "unsubscribed" })),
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
            let answer = self
                .core
                .execute(
                    "GET",
                    self.subscriber_url(email),
                    self.headers(),
                    None,
                    true,
                )
                .await?;
            if answer.status == 404 {
                return Ok(None);
            }
            let object = data_object(&self.core, &answer)?;
            self.parse_subscriber(list, email, &object, Membership::Require)
        })
    }

    fn add_tags<'a>(
        &'a self,
        _list: &'a ListId,
        _email: &'a EmailAddress,
        _tags: &'a [String],
    ) -> DriverFuture<'a, ()> {
        Box::pin(async move { Err(self.unsupported_tags()) })
    }

    fn remove_tags<'a>(
        &'a self,
        _list: &'a ListId,
        _email: &'a EmailAddress,
        _tags: &'a [String],
    ) -> DriverFuture<'a, ()> {
        Box::pin(async move { Err(self.unsupported_tags()) })
    }

    fn delete_subscriber<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
    ) -> DriverFuture<'a, ()> {
        Box::pin(async move {
            let _ = list;
            self.core
                .execute(
                    "DELETE",
                    self.subscriber_url(email),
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
                    format!("{BASE_URL}/groups?limit=100"),
                    self.headers(),
                    None,
                    false,
                )
                .await?;
            let object = self.core.json_object(&answer)?;
            let groups = object
                .get("data")
                .and_then(|value| value.as_array())
                .ok_or_else(|| self.core.malformed())?;
            let mut out = Vec::new();
            for entry in groups.iter().take(100) {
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
                    member_count: entry.get("active_count").and_then(|count| count.as_u64()),
                });
            }
            Ok(out)
        })
    }
}
