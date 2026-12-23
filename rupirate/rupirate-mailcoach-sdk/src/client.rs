//! The Mailcoach API client.
//!
//! A client for the Mailcoach API. Resource operations live behind
//! concept accessors; construction, custom-endpoint verbs, and
//! pagination stay on [`Mailcoach`].
//!
//! Create one with the API token and the API base URL:
//!
//! ```ignore
//! use rupirate_mailcoach_sdk::{ListOptions, Mailcoach};
//!
//! let mailcoach = Mailcoach::new("token", "https://my-app.mailcoach.app/api");
//! let lists = mailcoach.lists_api().all(&ListOptions::default()).await?;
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
/// The longest request timeout honored; larger values clamp to this.
pub const MAX_TIMEOUT: Duration = Duration::from_secs(600);
/// Largest API response body parsed as JSON. List pages and campaign
/// HTML fit comfortably; anything larger is not an API answer.
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
/// Most items accepted in one tag/subscriber/email list argument.
const MAX_LIST_ITEMS: usize = 1000;

use crate::resources::Paginated;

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
        // Clamp absurd timeouts so a misconfiguration cannot hang a
        // worker for hours on one request.
        let timeout = timeout.min(MAX_TIMEOUT);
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
        let mut url = Url::parse(stripped).map_err(|_| ConfigError::InvalidEndpoint)?;
        if url.scheme() != "http" && url.scheme() != "https" {
            return Err(ConfigError::InvalidEndpoint);
        }
        if url.host_str().is_none() {
            return Err(ConfigError::InvalidEndpoint);
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(ConfigError::InvalidEndpoint);
        }
        if url.query().is_some() || url.fragment().is_some() {
            return Err(ConfigError::InvalidEndpoint);
        }
        let path = url.path().trim_end_matches('/').to_string();
        if path.is_empty() {
            url.set_path("/api");
        } else if !path.ends_with("/api") {
            url.set_path(&format!("{path}/api"));
        }
        Ok(url.to_string().trim_end_matches('/').to_string())
    }

    /// Normalize a configured bare domain to a host (with port when one
    /// was named). A scheme prefix and any path, query, or fragment are
    /// stripped; the host is validated by parsing it as an HTTPS URL and
    /// returned punycoded when needed. This is the legacy
    /// `MAILCOACH_DOMAIN` form, kept working through 0.4.x.
    pub(crate) fn normalize_domain(raw: &str) -> Result<String, ConfigError> {
        let trimmed = raw.trim().to_ascii_lowercase();
        let without_scheme = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))
            .unwrap_or(&trimmed);
        let host = without_scheme
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("")
            .trim_end_matches('/');
        if host.is_empty()
            || host.chars().any(|c| c.is_whitespace() || c.is_control())
            || host.contains('@')
        {
            return Err(ConfigError::InvalidEndpoint);
        }
        let url =
            Url::parse(&format!("https://{host}")).map_err(|_| ConfigError::InvalidEndpoint)?;
        let Some(parsed_host) = url.host_str() else {
            return Err(ConfigError::InvalidEndpoint);
        };
        Ok(match url.port() {
            Some(port) => format!("{parsed_host}:{port}"),
            None => parsed_host.to_string(),
        })
    }

    /// Resolve the one API base URL from the three configuration forms,
    /// in precedence order: `api_base_url` (legacy
    /// `MAILCOACH_API_BASE_URL`, path prefix kept, `/api` appended only
    /// when missing) over `url` (`MAILCOACH_URL`) over `domain` (legacy
    /// bare `MAILCOACH_DOMAIN` host, served over HTTPS). Empty and
    /// whitespace-only values count as unset.
    pub(crate) fn resolve_endpoint(
        url: &str,
        domain: &str,
        api_base_url: &str,
    ) -> Result<String, ConfigError> {
        if !api_base_url.trim().is_empty() {
            Self::normalize_endpoint(api_base_url)
        } else if !url.trim().is_empty() {
            Self::normalize_endpoint(url)
        } else if !domain.trim().is_empty() {
            let host = Self::normalize_domain(domain)?;
            Self::normalize_endpoint(&format!("https://{host}"))
        } else {
            Err(ConfigError::MissingEndpoint)
        }
    }

    /// Build a client from the unified configuration parts, validating
    /// token, timeout, and endpoint eagerly (in that order). The single
    /// construction path behind the provider and the mail transport.
    pub(crate) fn try_new_from_parts(
        token: &str,
        url: &str,
        domain: &str,
        api_base_url: &str,
        timeout: Duration,
    ) -> Result<Self, Error> {
        Self::check_token(token)?;
        if timeout.is_zero() {
            return Err(ConfigError::InvalidTimeout.into());
        }
        let timeout = timeout.min(MAX_TIMEOUT);
        let base_url = Self::resolve_endpoint(url, domain, api_base_url)?;
        Ok(Self {
            token: token.to_string(),
            base_url,
            timeout,
        })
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
    pub(crate) fn check_id(id: &str) -> Result<(), Error> {
        // `%` is rejected too: `%2e%2e` and `%2f` are dot-segments and
        // slashes once a server or proxy decodes them, and a bare
        // `..` segment is normalized away by URL parsing, escaping
        // the API path.
        if id.is_empty()
            || id.len() > 255
            || id == "."
            || id == ".."
            || id.chars().any(|c| {
                matches!(c, '/' | '\\' | '?' | '#' | '%') || c.is_whitespace() || c.is_control()
            })
        {
            return Err(Error::InvalidIdentifier(id.to_string()));
        }
        Ok(())
    }

    /// Validate a list argument (tags, subscriber UUIDs): non-empty,
    /// bounded, every entry a plausible name or identifier.
    pub(crate) fn check_items(items: &[&str], what: &str) -> Result<(), Error> {
        if items.is_empty() || items.len() > MAX_LIST_ITEMS {
            return Err(Error::InvalidIdentifier(format!(
                "{what} must hold between 1 and {MAX_LIST_ITEMS} entries"
            )));
        }
        for item in items {
            if item.is_empty() || item.len() > 255 || item.chars().any(|c| c.is_control()) {
                return Err(Error::InvalidIdentifier(item.to_string()));
            }
        }
        Ok(())
    }

    /// Validate email arguments that are joined or sent as one value:
    /// a comma or whitespace inside one address would smuggle extra
    /// recipients into the joined field.
    pub(crate) fn check_emails(emails: &[&str]) -> Result<(), Error> {
        Self::check_items(emails, "emails")?;
        for email in emails {
            if !email.contains('@')
                || email
                    .chars()
                    .any(|c| c == ',' || c.is_whitespace() || c.is_control())
            {
                return Err(Error::InvalidIdentifier(email.to_string()));
            }
        }
        Ok(())
    }

    /// Join validated path segments with `/`.
    pub(crate) fn path(&self, segments: &[&str]) -> Result<String, Error> {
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
                transport
                    .redirect(client::reqwest::redirect::Policy::none())
                    // No protocol-level retry: a transactional send
                    // carries no idempotency key, so a NACK retry
                    // could double-send mail.
                    .retry(client::reqwest::retry::never())
            });
        request.send().await.map_err(Error::Transport)
    }

    /// Fail on a non-2xx response with a typed [`ApiError`].
    pub(crate) fn check(response: Response) -> Result<Response, Error> {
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
        if response.bytes().len() > MAX_RESPONSE_BYTES {
            return Err(Error::Decode(DecodeError::new(
                "",
                response.status().as_u16(),
                "JSON value",
                "response body is larger than 16 MiB".to_string(),
            )));
        }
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

    pub(crate) async fn fetch_one<T: DeserializeOwned>(&self, path: &str) -> Result<T, Error> {
        let url = self.url(path)?;
        let response = self.send_request(client::get(url)).await?;
        let (value, url, status) = Self::response_json(response)?;
        Self::extract_single(value, &url, status)
    }

    pub(crate) async fn fetch_page<T: DeserializeOwned>(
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

    pub(crate) async fn mutate_one<T: DeserializeOwned>(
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
    pub(crate) async fn act(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<(), Error> {
        let url = self.url(path)?;
        let mut request = Self::builder(method, url)?;
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = self.send_request(request).await?;
        Self::check(response)?;
        Ok(())
    }

    /// Post one transactional-mail payload and return the raw response,
    /// success or not. The one send primitive behind
    /// `transactional_api().send(..)` (which maps non-2xx to a typed
    /// [`ApiError`]) and the `mailer` feature's transport (which needs
    /// the message UUID, the 204/empty-body distinction, and the
    /// framework HTTP error as its source for queue classification).
    pub(crate) async fn post_transactional(&self, payload: Value) -> Result<Response, Error> {
        let url = self.url("transactional-mails/send")?;
        self.send_request(client::post(url).json(payload)).await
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
        if !joined.username().is_empty() || joined.password().is_some() {
            return Err(Error::InvalidApiUrl(link.to_string()));
        }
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

    // -- Concept accessors ------------------------------------------------
    //
    // The one resource vocabulary: these accessors group every resource
    // operation by concept, so call sites read
    // `mailcoach.subscribers_api().find_by_email(..)` and each resource's
    // surface is one small type. Construction, custom-endpoint verbs, and
    // pagination stay on `Mailcoach` itself.

    /// Email lists and their tags.
    pub fn lists_api(&self) -> crate::concepts::Lists<'_> {
        crate::concepts::Lists::new(self)
    }

    /// Subscribers of email lists.
    pub fn subscribers_api(&self) -> crate::concepts::Subscribers<'_> {
        crate::concepts::Subscribers::new(self)
    }

    /// Campaigns and their statistics.
    pub fn campaigns_api(&self) -> crate::concepts::Campaigns<'_> {
        crate::concepts::Campaigns::new(self)
    }

    /// Saved templates.
    pub fn templates_api(&self) -> crate::concepts::Templates<'_> {
        crate::concepts::Templates::new(self)
    }

    /// Automation mails.
    pub fn automation_mails_api(&self) -> crate::concepts::AutomationMails<'_> {
        crate::concepts::AutomationMails::new(self)
    }

    /// Automations (webhook-triggered flows).
    pub fn automations_api(&self) -> crate::concepts::Automations<'_> {
        crate::concepts::Automations::new(self)
    }

    /// Transactional mails and their templates.
    pub fn transactional_api(&self) -> crate::concepts::Transactional<'_> {
        crate::concepts::Transactional::new(self)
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
        if response.bytes().len() > MAX_RESPONSE_BYTES {
            return Err(Error::Decode(DecodeError::new(
                "",
                response.status().as_u16(),
                "JSON value",
                "response body is larger than 16 MiB".to_string(),
            )));
        }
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
}

/// Serialize a request body to JSON, failing on values serde_json cannot
/// represent (non-string map keys, non-finite floats).
pub(crate) fn to_value(fields: impl Serialize) -> Result<Value, Error> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_endpoint_precedence_and_legacy_forms() {
        // api_base_url beats url beats domain.
        assert_eq!(
            Mailcoach::resolve_endpoint(
                "https://url.example/api",
                "domain.example",
                "https://base.example/mailcoach"
            )
            .unwrap(),
            "https://base.example/mailcoach/api"
        );
        assert_eq!(
            Mailcoach::resolve_endpoint("https://url.example", "domain.example", "  ").unwrap(),
            "https://url.example/api"
        );
        // Bare domain: scheme/path stripped, HTTPS assumed, port kept.
        assert_eq!(
            Mailcoach::resolve_endpoint("", "https://My-App.Mailcoach.App/api/", "").unwrap(),
            "https://my-app.mailcoach.app/api"
        );
        assert_eq!(
            Mailcoach::resolve_endpoint("", "internal.example:8080", "").unwrap(),
            "https://internal.example:8080/api"
        );
        // An api_base_url already ending in /api is not doubled.
        assert_eq!(
            Mailcoach::resolve_endpoint("", "", "https://example.com/mailcoach/api/").unwrap(),
            "https://example.com/mailcoach/api"
        );
        assert!(matches!(
            Mailcoach::resolve_endpoint("", "", ""),
            Err(ConfigError::MissingEndpoint)
        ));
        assert!(matches!(
            Mailcoach::resolve_endpoint("", "not a host", ""),
            Err(ConfigError::InvalidEndpoint)
        ));
        assert!(matches!(
            Mailcoach::resolve_endpoint("", "", "https://user:pass@example.com"),
            Err(ConfigError::InvalidEndpoint)
        ));
    }
}
