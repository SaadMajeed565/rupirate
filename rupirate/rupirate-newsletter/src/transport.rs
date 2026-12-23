//! How a provider call reaches the network.
//!
//! Provider endpoints are fixed constants per driver (Mailcoach's
//! self-hosted base URL is the one configurable endpoint, and it
//! is validated in the driver). The transport only carries the
//! request the driver built, so there is no setting a typo or an
//! attacker can point at an internal address.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

use laravel::http::client::{self, Client};

use crate::error::NewsletterError;

/// The largest provider response this package reads. Documented
/// answers are a few kilobytes; anything past this cap is
/// malformed by definition here.
pub const MAX_RESPONSE_BYTES: usize = 256 * 1024;

/// One prepared provider call. `Debug` redacts credential headers
/// (`Authorization`, `api-key`) and never prints the body, which
/// carries the subscriber's email address and merge fields.
#[derive(Clone)]
pub struct ProviderCall {
    pub(crate) method: &'static str,
    pub(crate) url: String,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Option<serde_json::Value>,
    pub(crate) timeout: Duration,
}

impl fmt::Debug for ProviderCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(name, value)| {
                if name.eq_ignore_ascii_case("authorization")
                    || name.eq_ignore_ascii_case("api-key")
                {
                    (name.as_str(), "[redacted]")
                } else {
                    (name.as_str(), value.as_str())
                }
            })
            .collect();
        // The URL path can carry a subscriber email; Debug
        // shows scheme and host only.
        let origin = self
            .url
            .split("://")
            .collect::<Vec<_>>()
            .get(1)
            .map(|rest| rest.split('/').next().unwrap_or_default())
            .unwrap_or_default();
        f.debug_struct("ProviderCall")
            .field("method", &self.method)
            .field("host", &origin)
            .field("headers", &headers)
            .field("body", &self.body.as_ref().map(|_| "[redacted]"))
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl ProviderCall {
    /// The HTTP method: `GET`, `POST`, `PUT`, `PATCH`, or `DELETE`.
    #[must_use]
    pub fn method(&self) -> &'static str {
        self.method
    }

    /// The full provider URL. It never carries the API key: keys
    /// travel in headers only.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// A header's value by name, for test assertions. Credential
    /// headers are readable here because the caller built the
    /// call; do not log them.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The JSON body, for test assertions. It carries subscriber
    /// data; do not log it.
    #[must_use]
    pub fn body(&self) -> Option<&serde_json::Value> {
        self.body.as_ref()
    }
}

/// What the provider answered: an HTTP status, the raw body
/// (already size-capped by the transport), and a numeric
/// `Retry-After` when the provider sent one.
#[derive(Debug, Clone)]
pub struct ProviderAnswer {
    pub status: u16,
    pub body: Vec<u8>,
    pub retry_after_seconds: Option<u64>,
}

impl ProviderAnswer {
    /// A JSON answer with status 200, for fakes and tests.
    #[must_use]
    pub fn json(body: impl Into<String>) -> Self {
        Self {
            status: 200,
            body: body.into().into_bytes(),
            retry_after_seconds: None,
        }
    }

    /// An answer with the given status and body, for fakes and
    /// tests.
    #[must_use]
    pub fn with_status(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            body: body.into().into_bytes(),
            retry_after_seconds: None,
        }
    }
}

/// How a prepared call reaches the network. The default is
/// [`FrameworkTransport`]; tests use [`NewsletterFake`], and an
/// app with its own egress rules can implement this trait. An
/// implementation must fail closed: return
/// [`NewsletterError::Unavailable`] rather than inventing an
/// answer, and must not follow redirects to a different host with
/// the credential headers attached.
pub trait NewsletterTransport: Send + Sync {
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer, NewsletterError>> + Send + '_>>;
}

/// Sends through the framework HTTP client, so `client::fake()`
/// intercepts provider calls in tests. Redirects are never
/// followed: the endpoints are fixed, and a 3xx is an unavailable
/// provider, not a new destination for the API key. The request
/// URL is redacted in client logs, and the response body is
/// size-capped before parsing.
#[derive(Clone)]
pub struct FrameworkTransport {
    client: Client,
}

impl Default for FrameworkTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameworkTransport {
    #[must_use]
    pub fn new() -> Self {
        Self {
            client: Client::new()
                .user_agent(concat!("rupirate-newsletter/", env!("CARGO_PKG_VERSION")))
                .configure_transport(|transport| {
                    transport
                        .redirect(client::reqwest::redirect::Policy::none())
                        .retry(client::reqwest::retry::never())
                }),
        }
    }
}

impl NewsletterTransport for FrameworkTransport {
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer, NewsletterError>> + Send + '_>> {
        Box::pin(async move {
            let mut request = match call.method {
                "GET" => self.client.get(call.url),
                "POST" => self.client.post(call.url),
                "PUT" => self.client.put(call.url),
                "PATCH" => self.client.patch(call.url),
                "DELETE" => self.client.delete(call.url),
                _ => {
                    return Err(NewsletterError::Configuration(
                        "unsupported provider request method",
                    ));
                }
            };
            for (name, value) in &call.headers {
                request = request.header(name, value);
            }
            if let Some(body) = call.body {
                request = request.json(body);
            }
            let response = request
                .timeout(call.timeout)
                .redact_url()
                .stream()
                .await
                .map_err(|_| NewsletterError::Unavailable {
                    provider: "newsletter",
                })?;
            let status = response.status().as_u16();
            let retry_after_seconds = response
                .header("retry-after")
                .and_then(|value| value.trim().parse::<u64>().ok())
                .map(|seconds| seconds.min(86_400));
            // Stream with the cap enforced as bytes arrive.
            use laravel::stream::StreamExt as _;
            let mut body = Vec::new();
            let mut chunks = response.chunks();
            while let Some(chunk) = chunks.next().await {
                let chunk = chunk.map_err(|_| NewsletterError::Unavailable {
                    provider: "newsletter",
                })?;
                if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
                    return Err(NewsletterError::MalformedResponse {
                        provider: "newsletter",
                    });
                }
                body.extend_from_slice(&chunk);
            }
            Ok(ProviderAnswer {
                status,
                body,
                retry_after_seconds,
            })
        })
    }
}

/// A recording transport for tests: queue the answers calls
/// should get, then assert on what was sent. With nothing queued,
/// every call answers `200 {}`. Queued errors simulate outages
/// and timeouts.
#[derive(Default)]
pub struct NewsletterFake {
    queued: Mutex<std::collections::VecDeque<Result<ProviderAnswer, NewsletterError>>>,
    sent: Mutex<Vec<ProviderCall>>,
}

impl NewsletterFake {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue one answer per call, in order.
    pub fn queue(
        &self,
        answers: impl IntoIterator<Item = Result<ProviderAnswer, NewsletterError>>,
    ) -> &Self {
        if let Ok(mut queued) = self.queued.lock() {
            queued.extend(answers);
        }
        self
    }

    /// Queue a JSON provider answer with status 200.
    pub fn queue_json(&self, body: impl Into<String>) -> &Self {
        self.queue([Ok(ProviderAnswer::json(body))])
    }

    /// Every call made, in order. `Debug` on a call redacts the
    /// credential headers and the body.
    #[must_use]
    pub fn sent(&self) -> Vec<ProviderCall> {
        self.sent
            .lock()
            .map(|sent| sent.clone())
            .unwrap_or_default()
    }

    #[must_use]
    pub fn sent_count(&self) -> usize {
        self.sent.lock().map(|sent| sent.len()).unwrap_or(0)
    }
}

impl NewsletterTransport for NewsletterFake {
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer, NewsletterError>> + Send + '_>> {
        Box::pin(async move {
            if let Ok(mut sent) = self.sent.lock() {
                sent.push(call);
            }
            let queued = self
                .queued
                .lock()
                .ok()
                .and_then(|mut queue| queue.pop_front());
            queued.unwrap_or_else(|| Ok(ProviderAnswer::json("{}")))
        })
    }
}
