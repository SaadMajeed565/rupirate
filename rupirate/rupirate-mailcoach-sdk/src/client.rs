//! The Mailcoach API client.
//!
//! A client for the Mailcoach API, in the shape of Spatie's
//! `mailcoach-sdk-php` and Spatie's official Rust SDK
//! (`spatie-laravel-mailcoach-sdk`).
//!
//! Create one with the API token and the API base URL:
//!
//! ```ignore
//! use rupirate_mailcoach_sdk::{ListOptions, Mailcoach};
//!
//! let mailcoach = Mailcoach::new("token", "https://my-app.mailcoach.app/api");
//! let lists = mailcoach.email_lists(&ListOptions::default()).await?;
//! ```
//!
//! The base URL may omit the `/api` suffix; it is appended when missing.
//! Every call returns [`crate::Error`], which keeps the API status,
//! classification, message, validation errors, and `Retry-After` value.
//! Requests have a 30-second total timeout, follow no redirects, and never
//! retry: a timed-out write has an unknown server-side outcome, so blind
//! retries could double-send.

use std::fmt;
use std::time::Duration;

use laravel::http::client::{self, PendingRequest, Response};
use laravel::time::ToSpan;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use url::Url;

use crate::error::{ApiError, ConfigError, DecodeError, Error, DEFAULT_TIMEOUT};
use crate::options::ListOptions;
use crate::resources::{
    AutomationMail, Campaign, CampaignBounce, CampaignClick, CampaignOpen, CampaignUnsubscribe,
    EmailList, Paginated, Subscriber, Tag, Template, TransactionalMail, TransactionalMailTemplate,
};

/// A client for the Mailcoach API.
///
/// The token never appears in `Debug` output, error messages, or logs:
/// it is redacted wherever the client is printed.
#[derive(Clone)]
pub struct Mailcoach {
    token: String,
    /// Normalized base URL: no trailing slash, ends with `/api`.
    base_url: String,
    timeout: Duration,
}

impl fmt::Debug for Mailcoach {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mailcoach")
            .field("endpoint", &self.endpoint())
            .field("timeout", &self.timeout)
            .field("token", &"[redacted]")
            .finish()
    }
}

impl Mailcoach {
    /// Build a client. The base URL may omit the `/api` suffix; it is
    /// appended when missing (`https://my-app.mailcoach.app` becomes
    /// `https://my-app.mailcoach.app/api`).
    ///
    /// Configuration is validated lazily: an empty token, a bad token, or
    /// an unusable URL fails the first request with a typed [`Error`].
    /// Use [`Mailcoach::try_new`] to fail at construction instead.
    pub fn new(token: impl Into<String>, base_url: impl Into<String>) -> Self {
        let base_url = base_url.into();
        let base_url = Self::normalize_endpoint(&base_url)
            .unwrap_or_else(|_| base_url.trim_end_matches('/').to_string());
        Self {
            token: token.into(),
            base_url,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Build a client, validating the token, endpoint, and timeout eagerly.
    pub fn try_new(
        token: impl Into<String>,
        base_url: impl Into<String>,
        timeout: Duration,
    ) -> Result<Self, Error> {
        let token = token.into();
        Self::check_token(&token)?;
        if timeout.is_zero() {
            return Err(ConfigError::InvalidTimeout.into());
        }
        let base_url = Self::normalize_endpoint(&base_url.into())?;
        Ok(Self {
            token,
            base_url,
            timeout,
        })
    }

    /// Build a client with a custom total timeout. Zero is rejected.
    pub fn with_timeout(
        token: impl Into<String>,
        base_url: impl Into<String>,
        timeout: Duration,
    ) -> Result<Self, Error> {
        Self::try_new(token, base_url, timeout)
    }

    /// The normalized API base URL, with a trailing slash
    /// (`https://my-app.mailcoach.app/api/`).
    pub fn endpoint(&self) -> String {
        format!("{}/", self.base_url)
    }

    /// The total timeout applied to every request.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    // -- Configuration ----------------------------------------------------

    /// Normalize an API base URL: trim whitespace and trailing slashes,
    /// require an absolute http(s) URL with a host and no credentials,
    /// query, or fragment, and append `/api` when the path lacks it.
    fn normalize_endpoint(raw: &str) -> Result<String, ConfigError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(ConfigError::MissingEndpoint);
        }
        let stripped = trimmed.trim_end_matches('/');
        let mut url =
            Url::parse(stripped).map_err(|_| ConfigError::InvalidEndpoint(raw.to_string()))?;
        if url.scheme() != "http" && url.scheme() != "https" {
            return Err(ConfigError::InvalidEndpoint(raw.to_string()));
        }
        if url.host_str().is_none() {
            return Err(ConfigError::InvalidEndpoint(raw.to_string()));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(ConfigError::InvalidEndpoint(raw.to_string()));
        }
        if url.query().is_some() || url.fragment().is_some() {
            return Err(ConfigError::InvalidEndpoint(raw.to_string()));
        }
        let path = url.path().trim_end_matches('/').to_string();
        if path.is_empty() {
            url.set_path("/api");
        } else if !path.ends_with("/api") {
            url.set_path(&format!("{path}/api"));
        }
        Ok(url.to_string().trim_end_matches('/').to_string())
    }

    fn check_token(token: &str) -> Result<(), ConfigError> {
        if token.is_empty() {
            return Err(ConfigError::MissingToken);
        }
        if token.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(ConfigError::InvalidToken);
        }
        Ok(())
    }

    fn validate_config(&self) -> Result<(), Error> {
        Self::check_token(&self.token)?;
        Self::normalize_endpoint(&self.base_url)?;
        Ok(())
    }

    /// Reject identifiers that would escape their URL segment. A UUID
    /// containing `/`, `\`, `?`, `#`, whitespace, or control characters
    /// could reach a different endpoint than the caller intended.
    fn check_id(id: &str) -> Result<(), Error> {
        if id.is_empty()
            || id
                .chars()
                .any(|c| matches!(c, '/' | '\\' | '?' | '#') || c.is_whitespace() || c.is_control())
        {
            return Err(Error::InvalidIdentifier(id.to_string()));
        }
        Ok(())
    }

    /// Join validated path segments with `/`.
    fn path(&self, segments: &[&str]) -> Result<String, Error> {
        for segment in segments {
            Self::check_id(segment)?;
        }
        Ok(segments.join("/"))
    }

    fn url(&self, path: &str) -> Result<String, Error> {
        self.validate_config()?;
        Ok(format!(
            "{}/{}",
            self.base_url,
            path.trim_start_matches('/')
        ))
    }

    fn timeout_span(&self) -> laravel::time::Span {
        // Clamp to at least 1ms: a sub-millisecond timeout would otherwise
        // become zero, and zero means "no limit" for total_timeout.
        let millis = self.timeout.as_millis().min(i64::MAX as u128).max(1) as i64;
        millis.milliseconds()
    }

    // -- Transport --------------------------------------------------------

    fn builder(method: &str, url: String) -> Result<PendingRequest, Error> {
        Ok(match method {
            "GET" => client::get(url),
            "POST" => client::post(url),
            "PUT" => client::put(url),
            "PATCH" => client::patch(url),
            "DELETE" => client::delete(url),
            _ => return Err(Error::UnsupportedMethod(method.to_string())),
        })
    }

    /// Send a prepared request with the token, timeout, and no-redirect
    /// transport applied.
    async fn send_request(&self, request: PendingRequest) -> Result<Response, Error> {
        self.validate_config()?;
        let request = request
            .token(&self.token)
            .accept_json()
            .total_timeout(self.timeout_span())
            .configure_transport(|transport| {
                transport.redirect(client::reqwest::redirect::Policy::none())
            });
        request.send().await.map_err(Error::Transport)
    }

    /// Fail on a non-2xx response with a typed [`ApiError`].
    fn check(response: Response) -> Result<Response, Error> {
        if response.successful() {
            Ok(response)
        } else {
            Err(ApiError::from_response(&response).into())
        }
    }

    /// Decode a 2xx response body as JSON, keeping the URL and status for
    /// the [`DecodeError`] when the body is not JSON.
    fn response_json(response: Response) -> Result<(Value, String, u16), Error> {
        let response = Self::check(response)?;
        let status = response.status().as_u16();
        let url = response.url().split('?').next().unwrap_or("").to_string();
        let text = response.text();
        let value: Value = serde_json::from_str(&text).map_err(|error| {
            Error::Decode(DecodeError::new(
                &url,
                status,
                "JSON value",
                first_line(&error.to_string()),
            ))
        })?;
        Ok((value, url, status))
    }

    /// Extract a single resource: `{ "data": {...} }`, or a bare object.
    fn extract_single<T: DeserializeOwned>(
        value: Value,
        url: &str,
        status: u16,
    ) -> Result<T, Error> {
        let data = match &value {
            Value::Object(map) if map.contains_key("data") => {
                value.get("data").cloned().unwrap_or(Value::Null)
            }
            _ => value,
        };
        serde_json::from_value::<T>(data).map_err(|error| {
            Error::Decode(DecodeError::new(
                url,
                status,
                std::any::type_name::<T>(),
                first_line(&error.to_string()),
            ))
        })
    }

    /// Extract a page: `{ "data": [...], "links": ..., "meta": ... }`, or a
    /// bare array.
    fn extract_page<T: DeserializeOwned>(
        value: Value,
        url: &str,
        status: u16,
    ) -> Result<Paginated<T>, Error> {
        let page = match value {
            Value::Array(items) => serde_json::json!({ "data": items }),
            other => other,
        };
        serde_json::from_value::<Paginated<T>>(page).map_err(|error| {
            Error::Decode(DecodeError::new(
                url,
                status,
                std::any::type_name::<Paginated<T>>(),
                first_line(&error.to_string()),
            ))
        })
    }

    async fn fetch_one<T: DeserializeOwned>(&self, path: &str) -> Result<T, Error> {
        let url = self.url(path)?;
        let response = self.send_request(client::get(url)).await?;
        let (value, url, status) = Self::response_json(response)?;
        Self::extract_single(value, &url, status)
    }

    async fn fetch_page<T: DeserializeOwned>(
        &self,
        path: &str,
        options: &ListOptions,
    ) -> Result<Paginated<T>, Error> {
        let query = options.to_query();
        let path = if query.is_empty() {
            path.to_string()
        } else {
            format!("{path}?{query}")
        };
        let url = self.url(&path)?;
        let response = self.send_request(client::get(url)).await?;
        let (value, url, status) = Self::response_json(response)?;
        Self::extract_page(value, &url, status)
    }

    async fn mutate_one<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<T, Error> {
        let url = self.url(path)?;
        let mut request = Self::builder(method, url)?;
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = self.send_request(request).await?;
        let (value, url, status) = Self::response_json(response)?;
        Self::extract_single(value, &url, status)
    }

    /// Send a request whose success body is ignored. The API may answer
    /// these actions with an empty body, so nothing is decoded.
    async fn act(&self, method: &str, path: &str, body: Option<Value>) -> Result<(), Error> {
        let url = self.url(path)?;
        let mut request = Self::builder(method, url)?;
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = self.send_request(request).await?;
        Self::check(response)?;
        Ok(())
    }

    /// Resolve a pagination link or custom-endpoint URI. Relative and
    /// root-relative links resolve against the API base; absolute links
    /// must stay on the same origin and under the API path, so a server
    /// can never redirect the Bearer token elsewhere.
    fn resolve_url(&self, link: &str) -> Result<String, Error> {
        let base = Url::parse(&format!("{}/", self.base_url))
            .map_err(|_| Error::InvalidApiUrl(link.to_string()))?;
        let joined = base
            .join(link)
            .map_err(|_| Error::InvalidApiUrl(link.to_string()))?;
        if joined.scheme() != base.scheme()
            || joined.host_str() != base.host_str()
            || joined.port_or_known_default() != base.port_or_known_default()
        {
            return Err(Error::InvalidApiUrl(link.to_string()));
        }
        let base_path = base.path().trim_end_matches('/');
        let path = joined.path();
        if path != base_path && !path.starts_with(&format!("{base_path}/")) {
            return Err(Error::InvalidApiUrl(link.to_string()));
        }
        Ok(joined.to_string())
    }

    // -- Custom endpoints -------------------------------------------------

    /// Call an endpoint the typed methods do not cover. `uri` is relative
    /// to the API base (`templates?filter[name]=receipt`) or an absolute
    /// URL inside the API origin and path. Returns the JSON body, or the
    /// body as a string when it is not JSON (empty bodies become `""`).
    pub async fn request(
        &self,
        method: &str,
        uri: &str,
        payload: Option<Value>,
    ) -> Result<Value, Error> {
        let url = self.resolve_url(uri)?;
        let mut request = Self::builder(&method.to_ascii_uppercase(), url)?;
        if let Some(body) = payload {
            request = request.json(body);
        }
        let response = self.send_request(request).await?;
        let response = Self::check(response)?;
        let text = response.text();
        if text.is_empty() {
            return Ok(Value::String(String::new()));
        }
        match serde_json::from_str::<Value>(&text) {
            Ok(value) => Ok(value),
            Err(_) => Ok(Value::String(text.into_owned())),
        }
    }

    /// `GET` a custom endpoint. See [`Mailcoach::request`].
    pub async fn get(&self, uri: &str) -> Result<Value, Error> {
        self.request("GET", uri, None).await
    }

    /// `POST` to a custom endpoint. See [`Mailcoach::request`].
    pub async fn post(&self, uri: &str, payload: Option<Value>) -> Result<Value, Error> {
        self.request("POST", uri, payload).await
    }

    /// `PUT` to a custom endpoint. See [`Mailcoach::request`].
    pub async fn put(&self, uri: &str, payload: Option<Value>) -> Result<Value, Error> {
        self.request("PUT", uri, payload).await
    }

    /// `PATCH` a custom endpoint. See [`Mailcoach::request`].
    pub async fn patch(&self, uri: &str, payload: Option<Value>) -> Result<Value, Error> {
        self.request("PATCH", uri, payload).await
    }

    /// `DELETE` a custom endpoint. See [`Mailcoach::request`].
    pub async fn delete(&self, uri: &str, payload: Option<Value>) -> Result<Value, Error> {
        self.request("DELETE", uri, payload).await
    }

    // -- Pagination -------------------------------------------------------

    /// Follow a `Paginated` response's `links.next` URL. Returns `None`
    /// when there is no next page. A next link outside the configured API
    /// origin or path fails with [`Error::InvalidApiUrl`] before any
    /// credentials are sent.
    pub async fn next_page<T: DeserializeOwned>(
        &self,
        page: &Paginated<T>,
    ) -> Result<Option<Paginated<T>>, Error> {
        let Some(next) = page.next_url() else {
            return Ok(None);
        };
        let url = self.resolve_url(next)?;
        let response = self.send_request(client::get(url)).await?;
        let (value, url, status) = Self::response_json(response)?;
        Ok(Some(Self::extract_page(value, &url, status)?))
    }

    /// Follow a `Paginated` response's `links.prev` URL. Returns `None`
    /// when there is no previous page. Same safety rules as
    /// [`Mailcoach::next_page`].
    pub async fn previous_page<T: DeserializeOwned>(
        &self,
        page: &Paginated<T>,
    ) -> Result<Option<Paginated<T>>, Error> {
        let Some(prev) = page.prev_url() else {
            return Ok(None);
        };
        let url = self.resolve_url(prev)?;
        let response = self.send_request(client::get(url)).await?;
        let (value, url, status) = Self::response_json(response)?;
        Ok(Some(Self::extract_page(value, &url, status)?))
    }

    // -- Email lists ------------------------------------------------------

    /// All email lists.
    pub async fn email_lists(&self, options: &ListOptions) -> Result<Paginated<EmailList>, Error> {
        self.fetch_page("email-lists", options).await
    }

    /// One email list by UUID.
    pub async fn email_list(&self, uuid: &str) -> Result<EmailList, Error> {
        self.fetch_one(&self.path(&["email-lists", uuid])?).await
    }

    /// Create an email list. `fields` needs at least `{"name": "..."}`.
    /// Accepts a JSON value or any serializable value.
    pub async fn create_email_list(&self, fields: impl Serialize) -> Result<EmailList, Error> {
        self.mutate_one("POST", "email-lists", Some(to_value(fields)?))
            .await
    }

    /// Update an email list by UUID.
    pub async fn update_email_list(
        &self,
        uuid: &str,
        fields: impl Serialize,
    ) -> Result<EmailList, Error> {
        self.mutate_one(
            "PUT",
            &self.path(&["email-lists", uuid])?,
            Some(to_value(fields)?),
        )
        .await
    }

    /// Delete an email list by UUID.
    pub async fn delete_email_list(&self, uuid: &str) -> Result<(), Error> {
        self.act("DELETE", &self.path(&["email-lists", uuid])?, None)
            .await
    }

    /// Unsubscribe an address from a list by email, without knowing the
    /// subscriber UUID.
    pub async fn unsubscribe_email(&self, list_uuid: &str, email: &str) -> Result<(), Error> {
        self.act(
            "POST",
            &self.path(&["email-lists", list_uuid, "unsubscribe"])?,
            Some(serde_json::json!({ "email": email })),
        )
        .await
    }

    // -- List tags --------------------------------------------------------

    /// All tags of an email list.
    pub async fn email_list_tags(
        &self,
        list_uuid: &str,
        options: &ListOptions,
    ) -> Result<Paginated<Tag>, Error> {
        self.fetch_page(&self.path(&["email-lists", list_uuid, "tags"])?, options)
            .await
    }

    /// One tag of an email list by UUID.
    pub async fn email_list_tag(&self, list_uuid: &str, tag_uuid: &str) -> Result<Tag, Error> {
        self.fetch_one(&self.path(&["email-lists", list_uuid, "tags", tag_uuid])?)
            .await
    }

    /// Create a tag on an email list. `fields` needs at least
    /// `{"name": "..."}`.
    pub async fn add_tag_to_email_list(
        &self,
        list_uuid: &str,
        fields: impl Serialize,
    ) -> Result<Tag, Error> {
        self.mutate_one(
            "POST",
            &self.path(&["email-lists", list_uuid, "tags"])?,
            Some(to_value(fields)?),
        )
        .await
    }

    /// Update a tag on an email list by UUID.
    pub async fn update_tag_on_email_list(
        &self,
        list_uuid: &str,
        tag_uuid: &str,
        fields: impl Serialize,
    ) -> Result<Tag, Error> {
        self.mutate_one(
            "PUT",
            &self.path(&["email-lists", list_uuid, "tags", tag_uuid])?,
            Some(to_value(fields)?),
        )
        .await
    }

    /// Delete a tag from an email list by UUID.
    pub async fn delete_tag_from_email_list(
        &self,
        list_uuid: &str,
        tag_uuid: &str,
    ) -> Result<(), Error> {
        self.act(
            "DELETE",
            &self.path(&["email-lists", list_uuid, "tags", tag_uuid])?,
            None,
        )
        .await
    }

    // -- Subscribers ------------------------------------------------------

    /// All subscribers of an email list.
    pub async fn subscribers(
        &self,
        list_uuid: &str,
        options: &ListOptions,
    ) -> Result<Paginated<Subscriber>, Error> {
        self.fetch_page(
            &self.path(&["email-lists", list_uuid, "subscribers"])?,
            options,
        )
        .await
    }

    /// One subscriber by UUID.
    pub async fn subscriber(&self, uuid: &str) -> Result<Subscriber, Error> {
        self.fetch_one(&self.path(&["subscribers", uuid])?).await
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
        let page = self.subscribers(list_uuid, &options).await?;
        Ok(page.data.into_iter().next())
    }

    /// Subscribe (or update) an address on a list. `fields` needs at least
    /// `{"email": "..."}`; [`CreateSubscriber`](crate::CreateSubscriber)
    /// is the typed shape.
    pub async fn create_subscriber(
        &self,
        list_uuid: &str,
        fields: impl Serialize,
    ) -> Result<Subscriber, Error> {
        self.mutate_one(
            "POST",
            &self.path(&["email-lists", list_uuid, "subscribers"])?,
            Some(to_value(fields)?),
        )
        .await
    }

    /// Update a subscriber by UUID.
    pub async fn update_subscriber(
        &self,
        uuid: &str,
        fields: impl Serialize,
    ) -> Result<Subscriber, Error> {
        self.mutate_one(
            "PATCH",
            &self.path(&["subscribers", uuid])?,
            Some(to_value(fields)?),
        )
        .await
    }

    /// Confirm a subscriber by UUID. The API may answer with an empty
    /// body; the result is `()` either way.
    pub async fn confirm_subscriber(&self, uuid: &str) -> Result<(), Error> {
        self.act("POST", &self.path(&["subscribers", uuid, "confirm"])?, None)
            .await
    }

    /// Unsubscribe a subscriber by UUID.
    pub async fn unsubscribe_subscriber(&self, uuid: &str) -> Result<(), Error> {
        self.act(
            "POST",
            &self.path(&["subscribers", uuid, "unsubscribe"])?,
            None,
        )
        .await
    }

    /// Resubscribe a subscriber by UUID.
    pub async fn resubscribe_subscriber(&self, uuid: &str) -> Result<(), Error> {
        self.act(
            "POST",
            &self.path(&["subscribers", uuid, "resubscribe"])?,
            None,
        )
        .await
    }

    /// Resend the confirmation mail to a subscriber by UUID.
    pub async fn resend_confirmation(&self, uuid: &str) -> Result<(), Error> {
        self.act(
            "POST",
            &self.path(&["subscribers", uuid, "resend-confirmation"])?,
            None,
        )
        .await
    }

    /// Delete a subscriber by UUID.
    pub async fn delete_subscriber(&self, uuid: &str) -> Result<(), Error> {
        self.act("DELETE", &self.path(&["subscribers", uuid])?, None)
            .await
    }

    /// Add tags to a subscriber, keeping the tags it already has.
    pub async fn add_tags(&self, uuid: &str, tags: &[&str]) -> Result<(), Error> {
        self.act(
            "POST",
            &self.path(&["subscribers", uuid, "tags"])?,
            Some(serde_json::json!({ "tags": tags })),
        )
        .await
    }

    /// Remove tags from a subscriber, leaving its other tags alone.
    pub async fn remove_tags(&self, uuid: &str, tags: &[&str]) -> Result<(), Error> {
        self.act(
            "DELETE",
            &self.path(&["subscribers", uuid, "tags"])?,
            Some(serde_json::json!({ "tags": tags })),
        )
        .await
    }

    // -- Campaigns --------------------------------------------------------

    /// All campaigns.
    pub async fn campaigns(&self, options: &ListOptions) -> Result<Paginated<Campaign>, Error> {
        self.fetch_page("campaigns", options).await
    }

    /// One campaign by UUID.
    pub async fn campaign(&self, uuid: &str) -> Result<Campaign, Error> {
        self.fetch_one(&self.path(&["campaigns", uuid])?).await
    }

    /// Create a campaign draft. `fields` needs at least
    /// `{"email_list_uuid": "...", "name": "..."}`;
    /// [`CreateCampaign`](crate::CreateCampaign) is the typed shape.
    pub async fn create_campaign(&self, fields: impl Serialize) -> Result<Campaign, Error> {
        self.mutate_one("POST", "campaigns", Some(to_value(fields)?))
            .await
    }

    /// Update a campaign draft by UUID.
    pub async fn update_campaign(
        &self,
        uuid: &str,
        fields: impl Serialize,
    ) -> Result<Campaign, Error> {
        self.mutate_one(
            "PUT",
            &self.path(&["campaigns", uuid])?,
            Some(to_value(fields)?),
        )
        .await
    }

    /// Delete a campaign by UUID.
    pub async fn delete_campaign(&self, uuid: &str) -> Result<(), Error> {
        self.act("DELETE", &self.path(&["campaigns", uuid])?, None)
            .await
    }

    /// Send a test of a campaign to one or more email addresses. Several
    /// addresses are sent as one comma-separated `email` value, as the API
    /// expects.
    pub async fn send_test_campaign(&self, uuid: &str, emails: &[&str]) -> Result<(), Error> {
        self.act(
            "POST",
            &self.path(&["campaigns", uuid, "send-test"])?,
            Some(serde_json::json!({ "email": emails.join(",") })),
        )
        .await
    }

    /// Send a campaign to its real audience.
    pub async fn send_campaign(&self, uuid: &str) -> Result<(), Error> {
        self.act("POST", &self.path(&["campaigns", uuid, "send"])?, None)
            .await
    }

    /// Opens of a campaign, grouped per subscriber.
    pub async fn campaign_opens(
        &self,
        uuid: &str,
        options: &ListOptions,
    ) -> Result<Paginated<CampaignOpen>, Error> {
        self.fetch_page(&self.path(&["campaigns", uuid, "opens"])?, options)
            .await
    }

    /// Clicks of a campaign, grouped per URL.
    pub async fn campaign_clicks(
        &self,
        uuid: &str,
        options: &ListOptions,
    ) -> Result<Paginated<CampaignClick>, Error> {
        self.fetch_page(&self.path(&["campaigns", uuid, "clicks"])?, options)
            .await
    }

    /// Unsubscribes caused by a campaign.
    pub async fn campaign_unsubscribes(
        &self,
        uuid: &str,
        options: &ListOptions,
    ) -> Result<Paginated<CampaignUnsubscribe>, Error> {
        self.fetch_page(&self.path(&["campaigns", uuid, "unsubscribes"])?, options)
            .await
    }

    /// Bounces caused by a campaign.
    pub async fn campaign_bounces(
        &self,
        uuid: &str,
        options: &ListOptions,
    ) -> Result<Paginated<CampaignBounce>, Error> {
        self.fetch_page(&self.path(&["campaigns", uuid, "bounces"])?, options)
            .await
    }

    // -- Templates --------------------------------------------------------

    /// All templates.
    pub async fn templates(&self, options: &ListOptions) -> Result<Paginated<Template>, Error> {
        self.fetch_page("templates", options).await
    }

    /// One template by UUID.
    pub async fn template(&self, uuid: &str) -> Result<Template, Error> {
        self.fetch_one(&self.path(&["templates", uuid])?).await
    }

    /// Create a template. `fields` needs at least `{"name": "..."}`.
    pub async fn create_template(&self, fields: impl Serialize) -> Result<Template, Error> {
        self.mutate_one("POST", "templates", Some(to_value(fields)?))
            .await
    }

    /// Update a template by UUID.
    pub async fn update_template(
        &self,
        uuid: &str,
        fields: impl Serialize,
    ) -> Result<Template, Error> {
        self.mutate_one(
            "PUT",
            &self.path(&["templates", uuid])?,
            Some(to_value(fields)?),
        )
        .await
    }

    /// Delete a template by UUID.
    pub async fn delete_template(&self, uuid: &str) -> Result<(), Error> {
        self.act("DELETE", &self.path(&["templates", uuid])?, None)
            .await
    }

    // -- Automation mails -------------------------------------------------

    /// All automation mails.
    pub async fn automation_mails(
        &self,
        options: &ListOptions,
    ) -> Result<Paginated<AutomationMail>, Error> {
        self.fetch_page("automation-mails", options).await
    }

    /// One automation mail by UUID.
    pub async fn automation_mail(&self, uuid: &str) -> Result<AutomationMail, Error> {
        self.fetch_one(&self.path(&["automation-mails", uuid])?)
            .await
    }

    /// Create an automation mail. `fields` needs at least
    /// `{"name": "..."}`.
    pub async fn create_automation_mail(
        &self,
        fields: impl Serialize,
    ) -> Result<AutomationMail, Error> {
        self.mutate_one("POST", "automation-mails", Some(to_value(fields)?))
            .await
    }

    /// Update an automation mail by UUID.
    pub async fn update_automation_mail(
        &self,
        uuid: &str,
        fields: impl Serialize,
    ) -> Result<AutomationMail, Error> {
        self.mutate_one(
            "PUT",
            &self.path(&["automation-mails", uuid])?,
            Some(to_value(fields)?),
        )
        .await
    }

    /// Delete an automation mail by UUID.
    pub async fn delete_automation_mail(&self, uuid: &str) -> Result<(), Error> {
        self.act("DELETE", &self.path(&["automation-mails", uuid])?, None)
            .await
    }

    // -- Automations ------------------------------------------------------

    /// Trigger an automation for the given subscriber UUIDs. The
    /// automation must have a webhook trigger configured in Mailcoach.
    pub async fn trigger_automation(
        &self,
        uuid: &str,
        subscriber_uuids: &[&str],
    ) -> Result<(), Error> {
        self.act(
            "POST",
            &self.path(&["automations", uuid, "trigger"])?,
            Some(serde_json::json!({ "subscribers": subscriber_uuids })),
        )
        .await
    }

    // -- Transactional mails ----------------------------------------------

    /// All sent transactional mails (log items).
    pub async fn transactional_mails(
        &self,
        options: &ListOptions,
    ) -> Result<Paginated<TransactionalMail>, Error> {
        self.fetch_page("transactional-mails", options).await
    }

    /// One sent transactional mail by UUID.
    pub async fn transactional_mail(&self, uuid: &str) -> Result<TransactionalMail, Error> {
        self.fetch_one(&self.path(&["transactional-mails", uuid])?)
            .await
    }

    /// All transactional mail templates.
    pub async fn transactional_mail_templates(
        &self,
        options: &ListOptions,
    ) -> Result<Paginated<TransactionalMailTemplate>, Error> {
        self.fetch_page("transactional-mails/templates", options)
            .await
    }

    /// One transactional mail template by UUID.
    pub async fn transactional_mail_template(
        &self,
        uuid: &str,
    ) -> Result<TransactionalMailTemplate, Error> {
        self.fetch_one(&self.path(&["transactional-mails", "templates", uuid])?)
            .await
    }

    /// Send a transactional mail. `fields` needs at least
    /// `{"mail_name": "...", "from": "...", "to": "..."}`; optional fields
    /// are `subject`, `cc`, `bcc`, `reply_to`, `replacements`,
    /// `attachments` (base64 content), `fake`, and `store`. A `false`
    /// option is sent unchanged, not omitted. The response body is ignored.
    pub async fn send_transaction_mail(&self, fields: impl Serialize) -> Result<(), Error> {
        self.act("POST", "transactional-mails/send", Some(to_value(fields)?))
            .await
    }
}

/// Serialize a request body to JSON, failing on values serde_json cannot
/// represent (non-string map keys, non-finite floats).
fn to_value(fields: impl Serialize) -> Result<Value, Error> {
    serde_json::to_value(fields).map_err(|error| {
        Error::Decode(DecodeError::new(
            "",
            0,
            "request body",
            first_line(&error.to_string()),
        ))
    })
}

/// First line of a message, for short error details.
fn first_line(message: &str) -> String {
    message.lines().next().unwrap_or("").to_string()
}
