//! Concept accessors: the client's methods grouped by resource.
//!
//! These small borrowed types are the one resource vocabulary of the
//! client: a call site reads `mailcoach.campaigns_api().send(uuid)` and
//! each resource's whole surface fits on one screen. (Before 0.4.0 the
//! same operations also existed as flat methods on [`Mailcoach`]; those
//! are removed, so there is exactly one name for every operation.)

use serde::Serialize;

use crate::client::{to_value, Mailcoach};
use crate::error::Error;
use crate::options::ListOptions;
use crate::resources::{
    AutomationMail, Campaign, CampaignBounce, CampaignClick, CampaignOpen, CampaignUnsubscribe,
    EmailList, Paginated, Subscriber, Tag, Template, TransactionalMail, TransactionalMailTemplate,
};

macro_rules! concept {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Debug, Clone, Copy)]
        pub struct $name<'a> {
            client: &'a Mailcoach,
        }

        impl<'a> $name<'a> {
            pub(crate) fn new(client: &'a Mailcoach) -> Self {
                Self { client }
            }
        }
    };
}

concept!(
    Lists,
    "Email lists and their tags. See [`Mailcoach::lists_api`]."
);
concept!(
    Subscribers,
    "Subscribers. See [`Mailcoach::subscribers_api`]."
);
concept!(
    Campaigns,
    "Campaigns and statistics. See [`Mailcoach::campaigns_api`]."
);
concept!(Templates, "Templates. See [`Mailcoach::templates_api`].");
concept!(
    AutomationMails,
    "Automation mails. See [`Mailcoach::automation_mails_api`]."
);
concept!(
    Automations,
    "Automations. See [`Mailcoach::automations_api`]."
);
concept!(
    Transactional,
    "Transactional mails. See [`Mailcoach::transactional_api`]."
);

impl Lists<'_> {
    /// All email lists.
    pub async fn all(&self, options: &ListOptions) -> Result<Paginated<EmailList>, Error> {
        self.client.fetch_page("email-lists", options).await
    }

    /// One email list by UUID.
    pub async fn get(&self, uuid: &str) -> Result<EmailList, Error> {
        self.client
            .fetch_one(&self.client.path(&["email-lists", uuid])?)
            .await
    }

    /// Create an email list. `fields` needs at least `{"name": "..."}`.
    /// Accepts a JSON value or any serializable value.
    pub async fn create(&self, fields: impl Serialize) -> Result<EmailList, Error> {
        self.client
            .mutate_one("POST", "email-lists", Some(to_value(fields)?))
            .await
    }

    /// Update an email list by UUID.
    pub async fn update(&self, uuid: &str, fields: impl Serialize) -> Result<EmailList, Error> {
        self.client
            .mutate_one(
                "PUT",
                &self.client.path(&["email-lists", uuid])?,
                Some(to_value(fields)?),
            )
            .await
    }

    /// Delete an email list by UUID.
    pub async fn delete(&self, uuid: &str) -> Result<(), Error> {
        self.client
            .act("DELETE", &self.client.path(&["email-lists", uuid])?, None)
            .await
    }

    /// Unsubscribe an address from a list by email, without knowing the
    /// subscriber UUID.
    pub async fn unsubscribe_email(&self, list_uuid: &str, email: &str) -> Result<(), Error> {
        Mailcoach::check_emails(&[email])?;
        self.client
            .act(
                "POST",
                &self
                    .client
                    .path(&["email-lists", list_uuid, "unsubscribe"])?,
                Some(serde_json::json!({ "email": email })),
            )
            .await
    }

    /// All tags of an email list.
    pub async fn tags(
        &self,
        list_uuid: &str,
        options: &ListOptions,
    ) -> Result<Paginated<Tag>, Error> {
        self.client
            .fetch_page(
                &self.client.path(&["email-lists", list_uuid, "tags"])?,
                options,
            )
            .await
    }

    /// One tag of an email list by UUID.
    pub async fn tag(&self, list_uuid: &str, tag_uuid: &str) -> Result<Tag, Error> {
        self.client
            .fetch_one(
                &self
                    .client
                    .path(&["email-lists", list_uuid, "tags", tag_uuid])?,
            )
            .await
    }

    /// Create a tag on an email list. `fields` needs at least
    /// `{"name": "..."}`.
    pub async fn add_tag(&self, list_uuid: &str, fields: impl Serialize) -> Result<Tag, Error> {
        self.client
            .mutate_one(
                "POST",
                &self.client.path(&["email-lists", list_uuid, "tags"])?,
                Some(to_value(fields)?),
            )
            .await
    }

    /// Update a tag on an email list by UUID.
    pub async fn update_tag(
        &self,
        list_uuid: &str,
        tag_uuid: &str,
        fields: impl Serialize,
    ) -> Result<Tag, Error> {
        self.client
            .mutate_one(
                "PUT",
                &self
                    .client
                    .path(&["email-lists", list_uuid, "tags", tag_uuid])?,
                Some(to_value(fields)?),
            )
            .await
    }

    /// Delete a tag from an email list by UUID.
    pub async fn delete_tag(&self, list_uuid: &str, tag_uuid: &str) -> Result<(), Error> {
        self.client
            .act(
                "DELETE",
                &self
                    .client
                    .path(&["email-lists", list_uuid, "tags", tag_uuid])?,
                None,
            )
            .await
    }
}

impl Subscribers<'_> {
    /// All subscribers of an email list.
    pub async fn all(
        &self,
        list_uuid: &str,
        options: &ListOptions,
    ) -> Result<Paginated<Subscriber>, Error> {
        self.client
            .fetch_page(
                &self
                    .client
                    .path(&["email-lists", list_uuid, "subscribers"])?,
                options,
            )
            .await
    }

    /// One subscriber by UUID.
    pub async fn get(&self, uuid: &str) -> Result<Subscriber, Error> {
        self.client
            .fetch_one(&self.client.path(&["subscribers", uuid])?)
            .await
    }

    /// Find a subscriber on a list by email address. Returns `None` only
    /// when the list has no subscriber with that address; authentication,
    /// validation, and connection failures are still errors. The email is
    /// URL-encoded once, so `+` in the address stays `%2B`.
    pub async fn find_by_email(
        &self,
        list_uuid: &str,
        email: &str,
    ) -> Result<Option<Subscriber>, Error> {
        let options = ListOptions::default().filter("email", email);
        let page = self.all(list_uuid, &options).await?;
        Ok(page.data.into_iter().next())
    }

    /// Subscribe (or update) an address on a list. `fields` needs at least
    /// `{"email": "..."}`; [`CreateSubscriber`](crate::CreateSubscriber)
    /// is the typed shape.
    pub async fn create(
        &self,
        list_uuid: &str,
        fields: impl Serialize,
    ) -> Result<Subscriber, Error> {
        self.client
            .mutate_one(
                "POST",
                &self
                    .client
                    .path(&["email-lists", list_uuid, "subscribers"])?,
                Some(to_value(fields)?),
            )
            .await
    }

    /// Update a subscriber by UUID.
    pub async fn update(&self, uuid: &str, fields: impl Serialize) -> Result<Subscriber, Error> {
        self.client
            .mutate_one(
                "PATCH",
                &self.client.path(&["subscribers", uuid])?,
                Some(to_value(fields)?),
            )
            .await
    }

    /// Confirm a subscriber by UUID. The API may answer with an empty
    /// body; the result is `()` either way.
    pub async fn confirm(&self, uuid: &str) -> Result<(), Error> {
        self.client
            .act(
                "POST",
                &self.client.path(&["subscribers", uuid, "confirm"])?,
                None,
            )
            .await
    }

    /// Unsubscribe a subscriber by UUID.
    pub async fn unsubscribe(&self, uuid: &str) -> Result<(), Error> {
        self.client
            .act(
                "POST",
                &self.client.path(&["subscribers", uuid, "unsubscribe"])?,
                None,
            )
            .await
    }

    /// Resubscribe a subscriber by UUID.
    pub async fn resubscribe(&self, uuid: &str) -> Result<(), Error> {
        self.client
            .act(
                "POST",
                &self.client.path(&["subscribers", uuid, "resubscribe"])?,
                None,
            )
            .await
    }

    /// Resend the confirmation mail to a subscriber by UUID.
    pub async fn resend_confirmation(&self, uuid: &str) -> Result<(), Error> {
        self.client
            .act(
                "POST",
                &self
                    .client
                    .path(&["subscribers", uuid, "resend-confirmation"])?,
                None,
            )
            .await
    }

    /// Delete a subscriber by UUID.
    pub async fn delete(&self, uuid: &str) -> Result<(), Error> {
        self.client
            .act("DELETE", &self.client.path(&["subscribers", uuid])?, None)
            .await
    }

    /// Add tags to a subscriber, keeping the tags it already has.
    pub async fn add_tags(&self, uuid: &str, tags: &[&str]) -> Result<(), Error> {
        Mailcoach::check_items(tags, "tags")?;
        self.client
            .act(
                "POST",
                &self.client.path(&["subscribers", uuid, "tags"])?,
                Some(serde_json::json!({ "tags": tags })),
            )
            .await
    }

    /// Remove tags from a subscriber, leaving its other tags alone.
    pub async fn remove_tags(&self, uuid: &str, tags: &[&str]) -> Result<(), Error> {
        Mailcoach::check_items(tags, "tags")?;
        self.client
            .act(
                "DELETE",
                &self.client.path(&["subscribers", uuid, "tags"])?,
                Some(serde_json::json!({ "tags": tags })),
            )
            .await
    }
}

impl Campaigns<'_> {
    /// All campaigns.
    pub async fn all(&self, options: &ListOptions) -> Result<Paginated<Campaign>, Error> {
        self.client.fetch_page("campaigns", options).await
    }

    /// One campaign by UUID.
    pub async fn get(&self, uuid: &str) -> Result<Campaign, Error> {
        self.client
            .fetch_one(&self.client.path(&["campaigns", uuid])?)
            .await
    }

    /// Create a campaign draft. `fields` needs at least
    /// `{"email_list_uuid": "...", "name": "..."}`;
    /// [`CreateCampaign`](crate::CreateCampaign) is the typed shape.
    pub async fn create(&self, fields: impl Serialize) -> Result<Campaign, Error> {
        self.client
            .mutate_one("POST", "campaigns", Some(to_value(fields)?))
            .await
    }

    /// Update a campaign draft by UUID.
    pub async fn update(&self, uuid: &str, fields: impl Serialize) -> Result<Campaign, Error> {
        self.client
            .mutate_one(
                "PUT",
                &self.client.path(&["campaigns", uuid])?,
                Some(to_value(fields)?),
            )
            .await
    }

    /// Delete a campaign by UUID.
    pub async fn delete(&self, uuid: &str) -> Result<(), Error> {
        self.client
            .act("DELETE", &self.client.path(&["campaigns", uuid])?, None)
            .await
    }

    /// Send a test of a campaign to one or more email addresses. Several
    /// addresses are sent as one comma-separated `email` value, as the API
    /// expects.
    pub async fn send_test(&self, uuid: &str, emails: &[&str]) -> Result<(), Error> {
        Mailcoach::check_emails(emails)?;
        self.client
            .act(
                "POST",
                &self.client.path(&["campaigns", uuid, "send-test"])?,
                Some(serde_json::json!({ "email": emails.join(",") })),
            )
            .await
    }

    /// Send a campaign to its real audience.
    pub async fn send(&self, uuid: &str) -> Result<(), Error> {
        self.client
            .act(
                "POST",
                &self.client.path(&["campaigns", uuid, "send"])?,
                None,
            )
            .await
    }

    /// Opens of a campaign, grouped per subscriber.
    pub async fn opens(
        &self,
        uuid: &str,
        options: &ListOptions,
    ) -> Result<Paginated<CampaignOpen>, Error> {
        self.client
            .fetch_page(&self.client.path(&["campaigns", uuid, "opens"])?, options)
            .await
    }

    /// Clicks of a campaign, grouped per URL.
    pub async fn clicks(
        &self,
        uuid: &str,
        options: &ListOptions,
    ) -> Result<Paginated<CampaignClick>, Error> {
        self.client
            .fetch_page(&self.client.path(&["campaigns", uuid, "clicks"])?, options)
            .await
    }

    /// Unsubscribes caused by a campaign.
    pub async fn unsubscribes(
        &self,
        uuid: &str,
        options: &ListOptions,
    ) -> Result<Paginated<CampaignUnsubscribe>, Error> {
        self.client
            .fetch_page(
                &self.client.path(&["campaigns", uuid, "unsubscribes"])?,
                options,
            )
            .await
    }

    /// Bounces caused by a campaign.
    pub async fn bounces(
        &self,
        uuid: &str,
        options: &ListOptions,
    ) -> Result<Paginated<CampaignBounce>, Error> {
        self.client
            .fetch_page(&self.client.path(&["campaigns", uuid, "bounces"])?, options)
            .await
    }
}

impl Templates<'_> {
    /// All templates.
    pub async fn all(&self, options: &ListOptions) -> Result<Paginated<Template>, Error> {
        self.client.fetch_page("templates", options).await
    }

    /// One template by UUID.
    pub async fn get(&self, uuid: &str) -> Result<Template, Error> {
        self.client
            .fetch_one(&self.client.path(&["templates", uuid])?)
            .await
    }

    /// Create a template. `fields` needs at least `{"name": "..."}`.
    pub async fn create(&self, fields: impl Serialize) -> Result<Template, Error> {
        self.client
            .mutate_one("POST", "templates", Some(to_value(fields)?))
            .await
    }

    /// Update a template by UUID.
    pub async fn update(&self, uuid: &str, fields: impl Serialize) -> Result<Template, Error> {
        self.client
            .mutate_one(
                "PUT",
                &self.client.path(&["templates", uuid])?,
                Some(to_value(fields)?),
            )
            .await
    }

    /// Delete a template by UUID.
    pub async fn delete(&self, uuid: &str) -> Result<(), Error> {
        self.client
            .act("DELETE", &self.client.path(&["templates", uuid])?, None)
            .await
    }
}

impl AutomationMails<'_> {
    /// All automation mails.
    pub async fn all(&self, options: &ListOptions) -> Result<Paginated<AutomationMail>, Error> {
        self.client.fetch_page("automation-mails", options).await
    }

    /// One automation mail by UUID.
    pub async fn get(&self, uuid: &str) -> Result<AutomationMail, Error> {
        self.client
            .fetch_one(&self.client.path(&["automation-mails", uuid])?)
            .await
    }

    /// Create an automation mail. `fields` needs at least
    /// `{"name": "..."}`.
    pub async fn create(&self, fields: impl Serialize) -> Result<AutomationMail, Error> {
        self.client
            .mutate_one("POST", "automation-mails", Some(to_value(fields)?))
            .await
    }

    /// Update an automation mail by UUID.
    pub async fn update(
        &self,
        uuid: &str,
        fields: impl Serialize,
    ) -> Result<AutomationMail, Error> {
        self.client
            .mutate_one(
                "PUT",
                &self.client.path(&["automation-mails", uuid])?,
                Some(to_value(fields)?),
            )
            .await
    }

    /// Delete an automation mail by UUID.
    pub async fn delete(&self, uuid: &str) -> Result<(), Error> {
        self.client
            .act(
                "DELETE",
                &self.client.path(&["automation-mails", uuid])?,
                None,
            )
            .await
    }
}

impl Automations<'_> {
    /// Trigger an automation for the given subscriber UUIDs. The
    /// automation must have a webhook trigger configured in Mailcoach.
    pub async fn trigger(&self, uuid: &str, subscriber_uuids: &[&str]) -> Result<(), Error> {
        Mailcoach::check_items(subscriber_uuids, "subscriber UUIDs")?;
        for subscriber in subscriber_uuids {
            Mailcoach::check_id(subscriber)?;
        }
        self.client
            .act(
                "POST",
                &self.client.path(&["automations", uuid, "trigger"])?,
                Some(serde_json::json!({ "subscribers": subscriber_uuids })),
            )
            .await
    }
}

impl Transactional<'_> {
    /// All sent transactional mails (log items).
    pub async fn all(&self, options: &ListOptions) -> Result<Paginated<TransactionalMail>, Error> {
        self.client.fetch_page("transactional-mails", options).await
    }

    /// One sent transactional mail by UUID.
    pub async fn get(&self, uuid: &str) -> Result<TransactionalMail, Error> {
        self.client
            .fetch_one(&self.client.path(&["transactional-mails", uuid])?)
            .await
    }

    /// All transactional mail templates.
    pub async fn templates(
        &self,
        options: &ListOptions,
    ) -> Result<Paginated<TransactionalMailTemplate>, Error> {
        self.client
            .fetch_page("transactional-mails/templates", options)
            .await
    }

    /// One transactional mail template by UUID.
    pub async fn template(&self, uuid: &str) -> Result<TransactionalMailTemplate, Error> {
        self.client
            .fetch_one(
                &self
                    .client
                    .path(&["transactional-mails", "templates", uuid])?,
            )
            .await
    }

    /// Send a transactional mail. `fields` needs at least
    /// `{"mail_name": "...", "from": "...", "to": "..."}`; optional fields
    /// are `subject`, `cc`, `bcc`, `reply_to`, `replacements`,
    /// `attachments` (base64 content), `fake`, and `store`. A `false`
    /// option is sent unchanged, not omitted. The response body is ignored.
    pub async fn send(&self, fields: impl Serialize) -> Result<(), Error> {
        let response = self.client.post_transactional(to_value(fields)?).await?;
        Mailcoach::check(response)?;
        Ok(())
    }
}
