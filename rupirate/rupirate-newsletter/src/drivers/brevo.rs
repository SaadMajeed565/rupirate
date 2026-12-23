//! The Brevo driver. The endpoint is a fixed constant; the API
//! key travels in the `api-key` header only.

use std::sync::Arc;
use std::time::Duration;

use crate::address::{percent_encode, EmailAddress, ListId};
use crate::drivers::{id_field, text_field, DriverCore, DriverFuture, NewsletterDriver};
use crate::error::NewsletterError;
use crate::secret::ApiKey;
use crate::transport::NewsletterTransport;
use crate::types::{MailingList, SubscribeOptions, Subscriber, SubscriberStatus};

const BASE_URL: &str = "https://api.brevo.com/v3";

/// Brevo mailing lists.
///
/// A list id is Brevo's numeric list id. Brevo contacts have
/// attributes instead of tags, so tag operations return
/// [`NewsletterError::Unsupported`].
///
/// Double opt-in on Brevo is a different endpoint that needs a
/// confirmation template id and a redirect URL from your Brevo
/// account. Configure them with
/// [`Brevo::with_double_opt_in`]; without them a double opt-in
/// subscribe fails closed instead of silently becoming single
/// opt-in.
pub struct Brevo {
    core: DriverCore,
    double_opt_in: Option<DoubleOptIn>,
}

#[derive(Clone)]
struct DoubleOptIn {
    template_id: u64,
    redirect_url: String,
}

impl std::fmt::Debug for Brevo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Brevo")
            .field("key", &self.core.key)
            .field(
                "double_opt_in_template",
                &self.double_opt_in.as_ref().map(|config| config.template_id),
            )
            .finish()
    }
}

impl Brevo {
    /// # Errors
    ///
    /// [`NewsletterError::Configuration`] for an empty or
    /// malformed API key.
    pub fn new(api_key: &str) -> Result<Self, NewsletterError> {
        Ok(Self {
            core: DriverCore::new("brevo", ApiKey::new(api_key)?),
            double_opt_in: None,
        })
    }

    /// Configure Brevo double opt-in: the confirmation template id
    /// and the URL Brevo redirects to after confirmation. The
    /// redirect must be an absolute `https` URL without
    /// credentials, query, or fragment (it ends up in an email
    /// link; keep it a plain landing page).
    ///
    /// # Errors
    ///
    /// [`NewsletterError::Configuration`] for a zero template id
    /// or a redirect URL outside that shape.
    pub fn with_double_opt_in(
        mut self,
        template_id: u64,
        redirect_url: &str,
    ) -> Result<Self, NewsletterError> {
        let redirect_url = redirect_url.trim();
        let valid = template_id > 0
            && redirect_url.len() <= 2048
            && redirect_url.starts_with("https://")
            && !redirect_url.contains(['?', '#', '@'])
            && !redirect_url
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
            && redirect_url
                .strip_prefix("https://")
                .is_some_and(|rest| rest.contains('.'));
        if !valid {
            return Err(NewsletterError::Configuration(
                "brevo double opt-in needs a template id and an https redirect url",
            ));
        }
        self.double_opt_in = Some(DoubleOptIn {
            template_id,
            redirect_url: redirect_url.to_string(),
        });
        Ok(self)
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
            ("api-key".to_string(), self.core.key.expose().to_string()),
            ("Accept".to_string(), "application/json".to_string()),
        ]
    }

    fn numeric_list(list: &ListId) -> Result<u64, NewsletterError> {
        list.as_str()
            .parse::<u64>()
            .ok()
            .filter(|id| *id > 0)
            .ok_or(NewsletterError::InvalidListId)
    }

    fn contact_url(&self, email: &EmailAddress) -> String {
        format!("{BASE_URL}/contacts/{}", percent_encode(email.as_str()))
    }

    fn unsupported_tags(&self) -> NewsletterError {
        NewsletterError::Unsupported {
            provider: "brevo",
            feature: "tags (Brevo contacts have attributes)",
        }
    }
}

impl NewsletterDriver for Brevo {
    fn name(&self) -> &'static str {
        "brevo"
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
                    provider: "brevo",
                    feature: "subscribe without updating an existing subscriber",
                });
            }
            let list_id = Self::numeric_list(list)?;
            let mut attributes = serde_json::Map::new();
            if let Some(first) = &validated.first_name {
                attributes.insert("FIRSTNAME".into(), first.clone().into());
            }
            if let Some(last) = &validated.last_name {
                attributes.insert("LASTNAME".into(), last.clone().into());
            }
            for (key, value) in &validated.merge_fields {
                attributes.insert(key.clone(), value.clone().into());
            }
            if options.is_double_opt_in() {
                let Some(config) = &self.double_opt_in else {
                    return Err(NewsletterError::Configuration(
                        "brevo double opt-in is not configured: set a template id and redirect url",
                    ));
                };
                let mut body = serde_json::Map::new();
                body.insert("email".into(), email.as_str().into());
                body.insert("includeListIds".into(), serde_json::json!([list_id]));
                body.insert("templateId".into(), config.template_id.into());
                body.insert("redirectionUrl".into(), config.redirect_url.clone().into());
                // No attributes on double opt-in: an unconfirmed
                // submission must not rewrite an existing
                // contact's profile. Set them after confirmation.
                self.core
                    .execute(
                        "POST",
                        format!("{BASE_URL}/contacts/doubleOptinConfirmation"),
                        self.headers(),
                        Some(body.into()),
                        false,
                    )
                    .await?;
                // Brevo answers without a contact body; the
                // subscriber is pending until they confirm.
                return Ok(Subscriber {
                    email: email.clone(),
                    list_id: list.clone(),
                    status: SubscriberStatus::Pending,
                    provider_id: None,
                    // Nothing was sent, so nothing is claimed.
                    first_name: None,
                    last_name: None,
                    tags: Vec::new(),
                });
            }
            let mut body = serde_json::Map::new();
            body.insert("email".into(), email.as_str().into());
            body.insert("listIds".into(), serde_json::json!([list_id]));
            body.insert("updateEnabled".into(), true.into());
            if !attributes.is_empty() {
                body.insert("attributes".into(), attributes.into());
            }
            let answer = self
                .core
                .execute(
                    "POST",
                    format!("{BASE_URL}/contacts"),
                    self.headers(),
                    Some(body.into()),
                    false,
                )
                .await?;
            let object = self.core.json_object(&answer)?;
            Ok(Subscriber {
                email: email.clone(),
                list_id: list.clone(),
                status: SubscriberStatus::Subscribed,
                provider_id: id_field(&object, "id"),
                first_name: validated.first_name,
                last_name: validated.last_name,
                tags: Vec::new(),
            })
        })
    }

    fn unsubscribe<'a>(
        &'a self,
        list: &'a ListId,
        email: &'a EmailAddress,
    ) -> DriverFuture<'a, ()> {
        Box::pin(async move {
            // Unlink from this list only. Brevo's contact-level
            // blacklist is a different, heavier operation and is
            // not what unsubscribe means here. Idempotent on 404.
            let list_id = Self::numeric_list(list)?;
            self.core
                .execute(
                    "PUT",
                    self.contact_url(email),
                    self.headers(),
                    Some(serde_json::json!({ "unlinkListIds": [list_id] })),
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
            let list_id = Self::numeric_list(list)?;
            let answer = self
                .core
                .execute("GET", self.contact_url(email), self.headers(), None, true)
                .await?;
            if answer.status == 404 {
                return Ok(None);
            }
            let object = self.core.json_object(&answer)?;
            match text_field(&object, "email") {
                Some(returned) if returned.eq_ignore_ascii_case(email.as_str()) => {}
                _ => return Err(self.core.malformed()),
            }
            let list_ids = object
                .get("listIds")
                .and_then(|value| value.as_array())
                .ok_or_else(|| self.core.malformed())?;
            if !list_ids.iter().any(|id| id.as_u64() == Some(list_id)) {
                return Ok(None);
            }
            let blacklisted = object
                .get("emailBlacklisted")
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            let attributes = object.get("attributes").and_then(|value| value.as_object());
            Ok(Some(Subscriber {
                email: email.clone(),
                list_id: list.clone(),
                status: if blacklisted {
                    SubscriberStatus::Cleaned
                } else {
                    SubscriberStatus::Subscribed
                },
                provider_id: id_field(&object, "id"),
                first_name: attributes.and_then(|fields| text_field(fields, "FIRSTNAME")),
                last_name: attributes.and_then(|fields| text_field(fields, "LASTNAME")),
                tags: Vec::new(),
            }))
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
            // Brevo deletes the contact itself, not just the list
            // membership. That is the erasure operation; the
            // documentation states the difference from
            // unsubscribe. Idempotent on 404.
            self.core
                .execute(
                    "DELETE",
                    self.contact_url(email),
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
                    format!("{BASE_URL}/contacts/lists?limit=50"),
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
            for entry in lists.iter().take(50) {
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
                        .get("totalSubscribers")
                        .and_then(|count| count.as_u64()),
                });
            }
            Ok(out)
        })
    }
}
