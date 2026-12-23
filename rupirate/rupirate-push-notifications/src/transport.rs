//! How a prepared provider call reaches the network.
//!
//! FCM and Web Push endpoints are fixed or validated before a call
//! is built, and the transport never follows redirects, so a
//! credential or a signed payload cannot be bounced to a second
//! destination. APNs needs HTTP/2, which the framework HTTP client
//! does not negotiate, so the APNs driver uses
//! [`Http2Transport`] instead of [`FrameworkTransport`]; both sit
//! behind the same trait, and tests use [`PushFake`].

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

use laravel::http::client::{self, Client};

use crate::error::{ProviderKind, PushError, Result};

/// The largest provider response this package reads. Documented
/// answers are a few hundred bytes; anything past this cap is
/// malformed by definition here.
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// One prepared provider call. `Debug` redacts credential headers
/// and shows the body only as a byte count, because payloads can
/// carry personal data and device tokens.
#[derive(Clone)]
pub struct ProviderCall {
    pub(crate) provider: ProviderKind,
    pub(crate) url: String,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
    pub(crate) content_type: &'static str,
    pub(crate) timeout: Duration,
}

impl fmt::Debug for ProviderCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(name, value)| {
                let lower = name.to_ascii_lowercase();
                if lower == "authorization" || lower.contains("token") || lower.contains("key") {
                    (name.as_str(), "[redacted]")
                } else {
                    (name.as_str(), value.as_str())
                }
            })
            .collect();
        f.debug_struct("ProviderCall")
            .field("provider", &self.provider)
            .field("url", &redacted_url(&self.url))
            .field("headers", &headers)
            .field("body_bytes", &self.body.len())
            .finish()
    }
}

/// Origin plus a marker: the path of a push endpoint or a token in
/// a URL is a capability and stays out of logs.
fn redacted_url(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let authority = rest.split(['/', '?']).next().unwrap_or("");
            format!("{scheme}://{authority}/[redacted]")
        }
        None => "[redacted]".to_string(),
    }
}

impl ProviderCall {
    /// Which provider this call goes to.
    #[must_use]
    pub fn provider(&self) -> ProviderKind {
        self.provider
    }

    /// The URL, origin only. The full URL may carry a subscription
    /// capability or a device token.
    #[must_use]
    pub fn url_origin(&self) -> String {
        redacted_url(&self.url)
    }

    /// The full URL, for test assertions against a fake. Do not log
    /// it: push endpoints and APNs paths carry device tokens.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// A header value by name, case-insensitive, for test
    /// assertions. Credential headers are readable here because the
    /// caller built the call; do not log them.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The request body, for test assertions. Payloads can carry
    /// personal data; do not log them.
    #[must_use]
    pub fn body(&self) -> &[u8] {
        &self.body
    }
}

/// What the provider answered: an HTTP status, the headers this
/// package reads, and the raw body, already size-capped.
#[derive(Debug, Clone)]
pub struct ProviderAnswer {
    /// The HTTP status code.
    pub status: u16,
    /// Response headers, lowercased names.
    pub headers: Vec<(String, String)>,
    /// The response body.
    pub body: Vec<u8>,
}

impl ProviderAnswer {
    /// A response header by name, case-insensitive.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The `Retry-After` hint in seconds, when the provider sent a
    /// numeric one. Capped at one hour; an HTTP-date form is
    /// ignored rather than parsed.
    #[must_use]
    pub fn retry_after_seconds(&self) -> Option<u64> {
        self.header("retry-after")
            .and_then(|value| value.trim().parse::<u64>().ok())
            .map(|seconds| seconds.min(3600))
    }
}

/// How a prepared call reaches the network. The default is
/// [`FrameworkTransport`] (and [`Http2Transport`] for APNs); tests
/// use [`PushFake`], and an app with its own egress rules can
/// implement this trait. An implementation must fail closed:
/// return [`PushError::Transport`] rather than inventing an
/// answer, and never follow redirects with credentials attached.
pub trait PushTransport: Send + Sync {
    /// Send one prepared call.
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer>> + Send + '_>>;
}

/// Sends through the framework HTTP client, so `client::fake()`
/// intercepts sends in tests. Redirects and automatic retries are
/// off: retry policy belongs to the queue and the caller, who know
/// whether a duplicate push matters. The request URL is redacted
/// in client logs.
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
    /// A transport with redirects and client retries disabled.
    #[must_use]
    pub fn new() -> Self {
        Self {
            client: Client::new()
                .user_agent(concat!(
                    "rupirate-push-notifications/",
                    env!("CARGO_PKG_VERSION")
                ))
                .configure_transport(|transport| {
                    transport
                        .redirect(client::reqwest::redirect::Policy::none())
                        .retry(client::reqwest::retry::never())
                }),
        }
    }
}

impl PushTransport for FrameworkTransport {
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer>> + Send + '_>> {
        Box::pin(async move {
            let provider = call.provider;
            let mut request = self
                .client
                .post(call.url.clone())
                .timeout(call.timeout)
                .redact_url();
            for (name, value) in &call.headers {
                request = request.header(name, value);
            }
            let response = request
                .body(call.body.clone(), call.content_type)
                .send()
                .await
                .map_err(|_| PushError::Transport { provider })?;
            let status = response.status().as_u16();
            let headers = response
                .headers()
                .iter()
                .filter_map(|(name, value)| {
                    value
                        .to_str()
                        .ok()
                        .map(|value| (name.as_str().to_ascii_lowercase(), value.to_string()))
                })
                .collect();
            let body = response.bytes();
            if body.len() > MAX_RESPONSE_BYTES {
                return Err(PushError::Transport { provider });
            }
            Ok(ProviderAnswer {
                status,
                headers,
                body: body.to_vec(),
            })
        })
    }
}

/// Sends over HTTP/2 with its own client. APNs requires HTTP/2 and
/// the framework client does not negotiate it, so the APNs driver
/// defaults to this transport. Redirects are off and TLS is
/// verified against the Mozilla root store.
#[cfg(feature = "apns")]
#[derive(Clone)]
pub struct Http2Transport {
    client: reqwest::Client,
}

#[cfg(feature = "apns")]
impl Default for Http2Transport {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "apns")]
impl Http2Transport {
    /// A transport with redirects disabled.
    ///
    /// # Panics
    ///
    /// Panics when the TLS backend cannot initialize, which is a
    /// broken server install rather than a runtime condition.
    #[must_use]
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!(
                "rupirate-push-notifications/",
                env!("CARGO_PKG_VERSION")
            ))
            .build()
            .expect("the HTTP/2 push transport TLS backend must initialize");
        Self { client }
    }
}

#[cfg(feature = "apns")]
impl PushTransport for Http2Transport {
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer>> + Send + '_>> {
        Box::pin(async move {
            let provider = call.provider;
            let mut request = self
                .client
                .post(&call.url)
                .timeout(call.timeout)
                .header(reqwest::header::CONTENT_TYPE, call.content_type)
                .body(call.body.clone());
            for (name, value) in &call.headers {
                request = request.header(name, value);
            }
            let response = request
                .send()
                .await
                .map_err(|_| PushError::Transport { provider })?;
            let status = response.status().as_u16();
            let headers = response
                .headers()
                .iter()
                .filter_map(|(name, value)| {
                    value
                        .to_str()
                        .ok()
                        .map(|value| (name.as_str().to_ascii_lowercase(), value.to_string()))
                })
                .collect();
            let body = response
                .bytes()
                .await
                .map_err(|_| PushError::Transport { provider })?;
            if body.len() > MAX_RESPONSE_BYTES {
                return Err(PushError::Transport { provider });
            }
            Ok(ProviderAnswer {
                status,
                headers,
                body: body.to_vec(),
            })
        })
    }
}

/// A recording transport for tests: queue the answers calls should
/// get, then assert on what was sent. With nothing queued, every
/// call answers a bare 200, so the happy path needs no setup.
/// Queued errors simulate outages.
#[derive(Default)]
pub struct PushFake {
    queued: Mutex<VecDeque<Result<ProviderAnswer>>>,
    sent: Mutex<Vec<ProviderCall>>,
}

impl PushFake {
    /// An empty fake.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue one answer for the next call.
    pub fn queue(&self, answer: Result<ProviderAnswer>) {
        self.queued
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(answer);
    }

    /// Queue a JSON answer with a status.
    pub fn queue_json(&self, status: u16, json: &str) {
        self.queue(Ok(ProviderAnswer {
            status,
            headers: vec![("content-type".to_string(), "application/json".to_string())],
            body: json.as_bytes().to_vec(),
        }));
    }

    /// Queue an answer with headers, such as `Retry-After`.
    pub fn queue_with_headers(&self, status: u16, headers: Vec<(String, String)>, body: &str) {
        self.queue(Ok(ProviderAnswer {
            status,
            headers,
            body: body.as_bytes().to_vec(),
        }));
    }

    /// Every call sent through this fake, in order.
    #[must_use]
    pub fn sent(&self) -> Vec<ProviderCall> {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// How many calls were sent.
    #[must_use]
    pub fn sent_count(&self) -> usize {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

impl PushTransport for PushFake {
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer>> + Send + '_>> {
        let answer = {
            self.sent
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(call);
            self.queued
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pop_front()
                .unwrap_or_else(|| {
                    Ok(ProviderAnswer {
                        status: 200,
                        headers: Vec::new(),
                        body: b"{}".to_vec(),
                    })
                })
        };
        Box::pin(async move { answer })
    }
}
