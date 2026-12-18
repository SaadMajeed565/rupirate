//! The configured newsletter service and its concept classes.

use std::sync::Arc;

use crate::address::{validate_tags, EmailAddress, ListId};
use crate::config::NewsletterConfig;
use crate::drivers::NewsletterDriver;
use crate::error::NewsletterError;
use crate::types::{MailingList, SubscribeOptions, Subscriber};

/// The newsletter service: one provider driver, an optional
/// default list, and the concept classes [`Lists`] and
/// [`Subscribers`] for the two things you do with it.
///
/// Build it from configuration with [`Newsletter::from_config`]
/// (the service provider does this at boot), or directly from a
/// driver:
///
/// ```ignore
/// let newsletter = Newsletter::new(Arc::new(Mailchimp::new(&api_key)?))
///     .with_default_list("a1b2c3d4e5")?;
/// newsletter.subscribers().subscribe_pending("reader@example.com").await?;
/// ```
#[derive(Clone)]
pub struct Newsletter {
    driver: Arc<dyn NewsletterDriver>,
    default_list: Option<ListId>,
}

impl std::fmt::Debug for Newsletter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Newsletter")
            .field("provider", &self.driver.name())
            .field("default_list", &self.default_list)
            .finish()
    }
}

impl Newsletter {
    #[must_use]
    pub fn new(driver: Arc<dyn NewsletterDriver>) -> Self {
        Self {
            driver,
            default_list: None,
        }
    }

    /// Set the list the short forms (`subscribe(email)`,
    /// `unsubscribe(email)`, ...) act on.
    ///
    /// # Errors
    ///
    /// [`NewsletterError::InvalidListId`] for a malformed list id.
    pub fn with_default_list(mut self, list: &str) -> Result<Self, NewsletterError> {
        self.default_list = Some(ListId::new(list)?);
        Ok(self)
    }

    /// Build from the configuration section. `Ok(None)` when no
    /// provider is configured: the application boots, and code
    /// that needs the newsletter fails closed because no service
    /// was registered.
    ///
    /// # Errors
    ///
    /// [`NewsletterError::Configuration`] for a half-configured
    /// newsletter (a provider with no API key, an unknown
    /// provider, a malformed endpoint or default list).
    pub fn from_config(config: &NewsletterConfig) -> Result<Option<Self>, NewsletterError> {
        let Some(driver) = config.driver()? else {
            return Ok(None);
        };
        let mut newsletter = Self::new(driver);
        if let Some(list) = config.default_list() {
            newsletter = newsletter.with_default_list(list)?;
        }
        Ok(Some(newsletter))
    }

    /// The configured provider name.
    #[must_use]
    pub fn provider(&self) -> &'static str {
        self.driver.name()
    }

    /// The default list, when one is configured.
    #[must_use]
    pub fn default_list(&self) -> Option<&ListId> {
        self.default_list.as_ref()
    }

    /// List operations: see [`Lists`].
    #[must_use]
    pub fn lists(&self) -> Lists {
        Lists {
            driver: self.driver.clone(),
        }
    }

    /// Subscriber operations: see [`Subscribers`].
    #[must_use]
    pub fn subscribers(&self) -> Subscribers {
        Subscribers {
            driver: self.driver.clone(),
            default_list: self.default_list.clone(),
        }
    }

    fn require_default_list(&self) -> Result<&ListId, NewsletterError> {
        self.default_list
            .as_ref()
            .ok_or(NewsletterError::Configuration(
                "no default newsletter list is configured: set NEWSLETTER_LIST or pass a list id",
            ))
    }

    /// Subscribe an address to the default list with default
    /// options. The short form of
    /// [`Subscribers::subscribe`]; reach for the concept class
    /// when you need options or a specific list.
    ///
    /// # Errors
    ///
    /// [`NewsletterError::InvalidEmail`] for a malformed address,
    /// [`NewsletterError::Configuration`] with no default list,
    /// or the driver's error.
    pub async fn subscribe(&self, email: &str) -> Result<Subscriber, NewsletterError> {
        let list = self.require_default_list()?.clone();
        self.subscribers()
            .subscribe_to(&list, email, &SubscribeOptions::new())
            .await
    }

    /// Start a double opt-in subscribe on the default list: the
    /// provider sends its confirmation email and the subscriber
    /// stays pending until they click.
    pub async fn subscribe_pending(&self, email: &str) -> Result<Subscriber, NewsletterError> {
        let list = self.require_default_list()?.clone();
        self.subscribers()
            .subscribe_to(&list, email, &SubscribeOptions::new().double_opt_in(true))
            .await
    }

    /// Unsubscribe an address from the default list. Idempotent.
    pub async fn unsubscribe(&self, email: &str) -> Result<(), NewsletterError> {
        let list = self.require_default_list()?.clone();
        self.subscribers().unsubscribe_from(&list, email).await
    }
}

/// Mailing-list operations.
pub struct Lists {
    driver: Arc<dyn NewsletterDriver>,
}

impl Lists {
    /// Every list the provider reports (the first page; providers
    /// cap this at 50 to 100 lists).
    pub async fn all(&self) -> Result<Vec<MailingList>, NewsletterError> {
        self.driver.lists().await
    }
}

/// Subscriber operations, on the default list or a named one.
pub struct Subscribers {
    driver: Arc<dyn NewsletterDriver>,
    default_list: Option<ListId>,
}

impl Subscribers {
    fn require_default_list(&self) -> Result<ListId, NewsletterError> {
        self.default_list
            .clone()
            .ok_or(NewsletterError::Configuration(
                "no default newsletter list is configured: set NEWSLETTER_LIST or pass a list id",
            ))
    }

    /// Subscribe to the default list.
    pub async fn subscribe(
        &self,
        email: &str,
        options: &SubscribeOptions,
    ) -> Result<Subscriber, NewsletterError> {
        let list = self.require_default_list()?;
        self.subscribe_to(&list, email, options).await
    }

    /// Start a double opt-in subscribe on the default list.
    pub async fn subscribe_pending(&self, email: &str) -> Result<Subscriber, NewsletterError> {
        self.subscribe(email, &SubscribeOptions::new().double_opt_in(true))
            .await
    }

    /// Subscribe to a named list. The email address is validated
    /// before anything reaches the provider.
    pub async fn subscribe_to(
        &self,
        list: &ListId,
        email: &str,
        options: &SubscribeOptions,
    ) -> Result<Subscriber, NewsletterError> {
        let email = EmailAddress::new(email)?;
        self.driver.subscribe(list, &email, options).await
    }

    /// Unsubscribe from the default list. Idempotent: an address
    /// that is not on the list succeeds.
    pub async fn unsubscribe(&self, email: &str) -> Result<(), NewsletterError> {
        let list = self.require_default_list()?;
        self.unsubscribe_from(&list, email).await
    }

    /// Unsubscribe from a named list. Idempotent, and never a
    /// delete: the subscriber record stays, marked unsubscribed,
    /// so a later import cannot silently resubscribe them.
    pub async fn unsubscribe_from(
        &self,
        list: &ListId,
        email: &str,
    ) -> Result<(), NewsletterError> {
        let email = EmailAddress::new(email)?;
        self.driver.unsubscribe(list, &email).await
    }

    /// One subscriber on the default list, or `None` when the
    /// address is not on it.
    pub async fn get(&self, email: &str) -> Result<Option<Subscriber>, NewsletterError> {
        let list = self.require_default_list()?;
        self.get_from(&list, email).await
    }

    /// One subscriber on a named list.
    pub async fn get_from(
        &self,
        list: &ListId,
        email: &str,
    ) -> Result<Option<Subscriber>, NewsletterError> {
        let email = EmailAddress::new(email)?;
        self.driver.get_subscriber(list, &email).await
    }

    /// Whether the address is on the default list in any status.
    /// Check `status.is_subscribed()` on [`Subscribers::get`]
    /// before mailing: pending and unsubscribed subscribers are
    /// "on the list" too.
    pub async fn has(&self, email: &str) -> Result<bool, NewsletterError> {
        Ok(self.get(email).await?.is_some())
    }

    /// Add tags to a subscriber on the default list.
    pub async fn add_tags(&self, email: &str, tags: &[&str]) -> Result<(), NewsletterError> {
        let list = self.require_default_list()?;
        self.add_tags_to(&list, email, tags).await
    }

    /// Add tags to a subscriber on a named list.
    pub async fn add_tags_to(
        &self,
        list: &ListId,
        email: &str,
        tags: &[&str],
    ) -> Result<(), NewsletterError> {
        let email = EmailAddress::new(email)?;
        let tags: Vec<String> = tags.iter().map(|tag| tag.to_string()).collect();
        let tags = validate_tags(&tags)?;
        self.driver.add_tags(list, &email, &tags).await
    }

    /// Remove tags from a subscriber on the default list.
    pub async fn remove_tags(&self, email: &str, tags: &[&str]) -> Result<(), NewsletterError> {
        let list = self.require_default_list()?;
        let email = EmailAddress::new(email)?;
        let tags: Vec<String> = tags.iter().map(|tag| tag.to_string()).collect();
        let tags = validate_tags(&tags)?;
        self.driver.remove_tags(&list, &email, &tags).await
    }

    /// Erase a subscriber (the GDPR delete), on the default list.
    /// This is not unsubscribe: the record goes away, and with it
    /// the suppression that stops a later import resubscribing
    /// the address. Idempotent.
    pub async fn delete(&self, email: &str) -> Result<(), NewsletterError> {
        let list = self.require_default_list()?;
        self.delete_from(&list, email).await
    }

    /// Erase a subscriber from a named list. See
    /// [`Subscribers::delete`].
    pub async fn delete_from(&self, list: &ListId, email: &str) -> Result<(), NewsletterError> {
        let email = EmailAddress::new(email)?;
        self.driver.delete_subscriber(list, &email).await
    }
}
