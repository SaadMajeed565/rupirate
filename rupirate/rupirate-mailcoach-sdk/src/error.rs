//! Typed errors for the Mailcoach client.
//!
//! Every fallible client method returns [`Error`]. API failures keep their
//! status, classification, message, field validation errors, original body
//! and `Retry-After` value instead of collapsing into one string, so callers
//! can tell a missing campaign (404) from a bad token (401) from a rate
//! limit (429).
//!
//! `Error` converts into [`laravel::Error`] with `?`, so handlers keep
//! working unchanged. The `Display` form never includes the response body
//! (it can hold personal data); `Debug` does.

use std::collections::HashMap;
use std::fmt;
use std::time::{Duration, SystemTime};

/// Everything that can go wrong in a Mailcoach API call.
#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    /// The client was built with a bad token, endpoint, or timeout.
    #[error(transparent)]
    Config(#[from] ConfigError),

    /// No response arrived, or the request could not be sent (DNS, TLS,
    /// connection refused, timeout). Wraps the framework HTTP client's
    /// error unchanged.
    #[error(transparent)]
    Transport(#[from] laravel::http::client::Error),

    /// The API answered with a non-2xx status. Boxed: the error enum is
    /// returned by value from every client method, and `ApiError` holds a
    /// body string plus a validation-error map.
    #[error(transparent)]
    Api(Box<ApiError>),

    /// The API answered 2xx but the body was not JSON of the expected type.
    #[error(transparent)]
    Decode(#[from] DecodeError),

    /// A UUID or other identifier contained characters that would escape its
    /// URL segment (`/`, `?`, `#`, whitespace, control characters) or was
    /// empty. No request was sent.
    // The identifier itself is not echoed: a caller who passes the
    // wrong string (a token, an email) should not find it in logs.
    #[error("invalid Mailcoach identifier: identifiers must be non-empty, at most 255 bytes, and contain no '/', '\\', '?', '#', '%', whitespace, or control characters, and must not be '.' or '..'")]
    InvalidIdentifier(String),

    /// A pagination link or custom-endpoint URI points outside the configured
    /// API origin or API path. No request was sent, so no credentials leak.
    // The URL itself is not echoed: a hostile link can carry
    // credentials or a query token.
    #[error(
        "unsafe Mailcoach API URL: links must stay inside the configured API origin and path, with no embedded credentials"
    )]
    InvalidApiUrl(String),

    /// `request` was called with an unknown HTTP method.
    #[error("unsupported HTTP method {0:?}: use GET, POST, PUT, PATCH, or DELETE")]
    UnsupportedMethod(String),
}

// `Error` converts into `laravel::Error` through the framework's blanket
// `impl<E: Into<anyhow::Error>> From<E> for laravel::Error`; no manual
// `From` impl is needed (and it would conflict with that blanket impl).

impl From<ApiError> for Error {
    fn from(error: ApiError) -> Self {
        Self::Api(Box::new(error))
    }
}

/// A bad token, endpoint, or timeout, found at construction or on first use.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ConfigError {
    /// No API token was supplied.
    #[error("Mailcoach API token is not configured (MAILCOACH_API_TOKEN)")]
    MissingToken,

    /// The token contains whitespace or control characters, so it cannot be
    /// sent as a Bearer token.
    #[error(
        "Mailcoach API token is invalid: tokens must not contain whitespace or control characters"
    )]
    InvalidToken,

    /// No API base URL was supplied in any of its forms.
    #[error("Mailcoach API URL is not configured (MAILCOACH_URL, MAILCOACH_API_BASE_URL, or MAILCOACH_DOMAIN)")]
    MissingEndpoint,

    /// The URL is not a usable API base: not an absolute http(s) URL, no
    /// host, embedded credentials, or a query string or fragment.
    // The rejected value is not kept: the usual reason for rejection
    // is embedded credentials, which must not land in logs.
    #[error("Mailcoach API URL is invalid: expected an absolute http(s) URL with a host and no credentials, query, or fragment (MAILCOACH_URL or MAILCOACH_API_BASE_URL), or a bare domain host (MAILCOACH_DOMAIN)")]
    InvalidEndpoint,

    /// The timeout was zero. Use `Mailcoach::new` (30-second default) or a
    /// positive timeout instead.
    #[error("Mailcoach timeout must be greater than zero (MAILCOACH_TIMEOUT_SECONDS)")]
    InvalidTimeout,
}

/// What kind of API failure a status is. Mirrors the upstream PHP SDK's
/// exception classes (`Unauthorized`, `ResourceNotFound`, `InvalidData`,
/// `RateLimited`, `ActionFailed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiErrorKind {
    /// 400: the API refused the request.
    ActionFailed,
    /// 401: the token is missing, wrong, or revoked.
    Unauthorized,
    /// 403: the token may not do this.
    Forbidden,
    /// 404: the resource does not exist (or the token may not see it).
    NotFound,
    /// 422: the given data failed validation; see [`ApiError::errors`].
    InvalidData,
    /// 429: rate limited; see [`ApiError::retry_after`].
    RateLimited,
    /// 5xx: the Mailcoach server failed.
    Server,
    /// Any other non-2xx status.
    Unknown,
}

impl ApiErrorKind {
    /// Classify a status code.
    pub fn from_status(status: u16) -> Self {
        match status {
            400 => Self::ActionFailed,
            401 => Self::Unauthorized,
            403 => Self::Forbidden,
            404 => Self::NotFound,
            422 => Self::InvalidData,
            429 => Self::RateLimited,
            500..=599 => Self::Server,
            _ => Self::Unknown,
        }
    }
}

impl fmt::Display for ApiErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::ActionFailed => "action failed",
            Self::Unauthorized => "unauthorized",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not found",
            Self::InvalidData => "invalid data",
            Self::RateLimited => "rate limited",
            Self::Server => "server error",
            Self::Unknown => "unknown error",
        };
        f.write_str(text)
    }
}

/// A `Retry-After` header value, in seconds or as an HTTP date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetryAfter {
    /// Wait this many seconds.
    Seconds(u64),
    /// Retry at this HTTP date (kept verbatim).
    Date(String),
}

impl RetryAfter {
    /// Parse a `Retry-After` header value. Numbers become seconds; anything
    /// else is kept as a date string.
    pub fn parse(raw: &str) -> Self {
        let raw = raw.trim();
        match raw.parse::<u64>() {
            Ok(seconds) => Self::Seconds(seconds),
            // An HTTP date is short. Anything longer is not a date;
            // keep only a bounded prefix so a hostile header cannot
            // bloat the error.
            Err(_) => Self::Date(raw.chars().take(64).collect()),
        }
    }

    /// Seconds to wait, when known. A date form resolves against the current
    /// time (a past date waits zero seconds).
    pub fn seconds(&self) -> Option<u64> {
        match self {
            Self::Seconds(seconds) => Some(*seconds),
            Self::Date(date) => httpdate::parse_http_date(date).ok().map(|at| {
                at.duration_since(SystemTime::now())
                    .unwrap_or(Duration::ZERO)
                    .as_secs()
            }),
        }
    }
}

/// An API error response: status, classification, message, field validation
/// errors, original body, and `Retry-After` when the server sent one.
///
/// `Display` shows only the status, kind, and short message. `Debug` also
/// shows the body, which can hold personal data, so do not log it verbatim.
#[derive(Debug, Clone)]
pub struct ApiError {
    /// HTTP status code.
    pub status: u16,
    /// Classification of the status.
    pub kind: ApiErrorKind,
    /// Short message: the body's `message` field when present, else the
    /// status's canonical reason.
    pub message: String,
    /// Field validation errors from a 422 response (`field` -> messages).
    /// Empty for other statuses.
    pub errors: HashMap<String, Vec<String>>,
    /// `Retry-After` header, when the server sent one (usually on 429).
    pub retry_after: Option<RetryAfter>,
    /// The raw response body, as text.
    pub body: String,
}

impl ApiError {
    /// Build from a non-2xx framework response, parsing its body leniently.
    pub(crate) fn from_response(response: &laravel::http::client::Response) -> Self {
        let status = response.status().as_u16();
        // Cap the stored body: an error page can be arbitrarily large,
        // and it rides along in every log line that prints the error.
        let body: String = response.text().chars().take(64 * 1024).collect();
        let retry_after = response.header("retry-after").map(RetryAfter::parse);
        let parsed: Option<serde_json::Value> = serde_json::from_str(&body).ok();
        let message = parsed
            .as_ref()
            .and_then(|json| json.get("message"))
            .and_then(|message| message.as_str())
            .map(clean_message)
            .filter(|message| !message.is_empty())
            .unwrap_or_else(|| {
                response
                    .status()
                    .canonical_reason()
                    .unwrap_or("error")
                    .to_string()
            });
        let mut errors = HashMap::new();
        if let Some(fields) = parsed
            .as_ref()
            .and_then(|json| json.get("errors"))
            .and_then(|errors| errors.as_object())
        {
            for (field, value) in fields {
                let messages = match value {
                    serde_json::Value::Array(items) => items
                        .iter()
                        .take(20)
                        .filter_map(|item| item.as_str().map(clean_message))
                        .collect(),
                    serde_json::Value::String(text) => vec![clean_message(text)],
                    _ => Vec::new(),
                };
                if !messages.is_empty() {
                    errors.insert(field.clone(), messages);
                }
            }
        }
        let errors: HashMap<String, Vec<String>> = errors.into_iter().take(50).collect();
        Self {
            status,
            kind: ApiErrorKind::from_status(status),
            message,
            errors,
            retry_after,
            body,
        }
    }
}

impl ApiError {
    /// The readable one-line summary: the server message with its field
    /// validation errors appended (`message; field: error, error`),
    /// fields sorted for determinism and the whole line capped at 500
    /// characters so server text cannot flood logs. This is the text
    /// the `mailer` feature's transport attaches as error context.
    #[cfg(feature = "mailer")]
    pub(crate) fn summary(&self) -> String {
        let mut text = self.message.clone();
        if !self.errors.is_empty() {
            let mut fields: Vec<String> = self
                .errors
                .iter()
                .map(|(field, messages)| format!("{field}: {}", messages.join(", ")))
                .collect();
            fields.sort();
            text.push_str("; ");
            text.push_str(&fields.join("; "));
        }
        text.chars()
            .take(500)
            .collect::<String>()
            .trim()
            .to_string()
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Mailcoach API error (status {}): {}",
            self.status, self.message
        )
    }
}

impl std::error::Error for ApiError {}

/// A 2xx response whose body was not JSON of the expected type. Also used
/// when a request body cannot be serialized to JSON (then `url` is empty
/// and `status` is 0).
#[derive(Debug, Clone)]
pub struct DecodeError {
    /// The request URL, without its query string.
    pub url: String,
    /// HTTP status code of the response.
    pub status: u16,
    /// The type the body was decoded into.
    pub expected: &'static str,
    /// The first line of the decode error.
    pub detail: String,
}

impl DecodeError {
    pub(crate) fn new(url: &str, status: u16, expected: &'static str, detail: String) -> Self {
        Self {
            url: url.to_string(),
            status,
            expected,
            detail,
        }
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.url.is_empty() {
            write!(
                f,
                "could not serialize {} as JSON: {}",
                self.expected, self.detail
            )
        } else {
            write!(
                f,
                "Mailcoach API returned invalid JSON for {} (status {}): {}",
                self.expected, self.status, self.detail
            )
        }
    }
}

impl std::error::Error for DecodeError {}

/// How long a request or mail send may take in total by default:
/// 30 seconds.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Bound and clean server-supplied text before it reaches `Display`
/// and logs: at most 500 characters, control characters (newlines
/// included) become spaces so a hostile endpoint cannot forge log
/// lines.
fn clean_message(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(500)
        .collect::<String>()
        .trim()
        .to_string()
}
