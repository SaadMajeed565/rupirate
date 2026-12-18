//! How a verification request reaches the provider.
//!
//! The endpoint is fixed per provider in the driver, never
//! configurable, so there is no setting an attacker or a typo can
//! point at an internal address. The transport only carries the
//! form fields the driver built.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

use laravel::http::client::{self, Client};

use crate::error::CaptchaError;

/// The largest provider response this package reads. Documented
/// answers are a few hundred bytes; anything past this cap is
/// malformed by definition here.
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// One prepared provider call: the fixed endpoint and the form
/// fields, secret included. `Debug` redacts the secret field.
#[derive(Clone)]
pub struct ProviderCall {
    pub(crate) url: &'static str,
    pub(crate) fields: Vec<(String, String)>,
    pub(crate) timeout: Duration,
}

impl fmt::Debug for ProviderCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fields: Vec<(&str, &str)> = self
            .fields
            .iter()
            .map(|(name, value)| {
                if name == "secret" || name == "response" {
                    (name.as_str(), "[redacted]")
                } else {
                    (name.as_str(), value.as_str())
                }
            })
            .collect();
        f.debug_struct("ProviderCall")
            .field("url", &self.url)
            .field("fields", &fields)
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl ProviderCall {
    /// The fixed provider endpoint this call goes to.
    #[must_use]
    pub fn url(&self) -> &'static str {
        self.url
    }

    /// A form field's value by name, for test assertions. The
    /// secret and token fields are readable here because the
    /// caller built the call; do not log them.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }
}

/// What the provider answered: an HTTP status and the raw body,
/// already size-capped by the transport.
#[derive(Debug, Clone)]
pub struct ProviderAnswer {
    pub status: u16,
    pub body: Vec<u8>,
}

/// How a prepared call reaches the network. The default is
/// [`FrameworkTransport`]; tests use [`CaptchaFake`], and an app
/// with its own egress rules can implement this trait. An
/// implementation must fail closed: return
/// [`CaptchaError::Unavailable`] rather than inventing an answer.
pub trait CaptchaTransport: Send + Sync {
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer, CaptchaError>> + Send + '_>>;
}

/// Sends through the framework HTTP client, so `client::fake()`
/// intercepts verifications in tests. Redirects are never
/// followed: the endpoint is fixed, and a 3xx is an unavailable
/// provider, not a new destination for the secret. The request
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
                .user_agent(concat!("rupirate-captcha/", env!("CARGO_PKG_VERSION")))
                .configure_transport(|transport| {
                    transport
                        .redirect(client::reqwest::redirect::Policy::none())
                        .retry(client::reqwest::retry::never())
                }),
        }
    }
}

impl CaptchaTransport for FrameworkTransport {
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer, CaptchaError>> + Send + '_>> {
        Box::pin(async move {
            let response = self
                .client
                .post(call.url)
                .form(call.fields)
                .timeout(call.timeout)
                .redact_url()
                .send()
                .await
                .map_err(|_| CaptchaError::Unavailable)?;
            let status = response.status().as_u16();
            let body = response.bytes();
            if body.len() > MAX_RESPONSE_BYTES {
                return Err(CaptchaError::MalformedResponse);
            }
            Ok(ProviderAnswer {
                status,
                body: body.to_vec(),
            })
        })
    }
}

/// A recording transport for tests: queue the answers calls
/// should get, then assert on what was sent. With nothing queued,
/// every call answers a provider success, so the happy path needs
/// no setup. Queued errors simulate outages and timeouts.
#[derive(Default)]
pub struct CaptchaFake {
    queued: Mutex<std::collections::VecDeque<Result<ProviderAnswer, CaptchaError>>>,
    sent: Mutex<Vec<ProviderCall>>,
}

impl CaptchaFake {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue one answer per call, in order.
    pub fn queue(
        &self,
        answers: impl IntoIterator<Item = Result<ProviderAnswer, CaptchaError>>,
    ) -> &Self {
        if let Ok(mut queued) = self.queued.lock() {
            queued.extend(answers);
        }
        self
    }

    /// Queue a JSON provider answer with status 200.
    pub fn queue_json(&self, body: impl Into<String>) -> &Self {
        self.queue([Ok(ProviderAnswer {
            status: 200,
            body: body.into().into_bytes(),
        })])
    }

    /// Every call made, in order. `Debug` on a call redacts the
    /// secret and token.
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

impl CaptchaTransport for CaptchaFake {
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer, CaptchaError>> + Send + '_>> {
        Box::pin(async move {
            if let Ok(mut sent) = self.sent.lock() {
                sent.push(call);
            }
            let queued = self
                .queued
                .lock()
                .ok()
                .and_then(|mut queue| queue.pop_front());
            queued.unwrap_or_else(|| {
                Ok(ProviderAnswer {
                    status: 200,
                    body: br#"{"success":true}"#.to_vec(),
                })
            })
        })
    }
}
