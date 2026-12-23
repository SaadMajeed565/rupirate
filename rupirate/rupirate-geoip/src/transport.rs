//! How an API driver reaches its provider.
//!
//! Endpoints are fixed constants inside each driver, never
//! configurable, so there is no setting an attacker or a typo can
//! point at an internal address. The only variable part of a URL is
//! a parsed IP address and, where a provider requires it, the API
//! key, which `Debug` and the framework client's URL redaction keep
//! out of logs.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

use laravel::http::client::{self, Client};

use crate::error::GeoIpError;

/// The largest provider response a lookup reads. Documented answers
/// are well under a kilobyte; anything past this cap is malformed
/// by definition here. The database updater sets its own larger cap.
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// One prepared provider call. `Debug` redacts credentials in the
/// URL and headers.
#[derive(Clone)]
pub struct ProviderCall {
    pub(crate) url: String,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) timeout: Duration,
    pub(crate) max_response_bytes: usize,
}

impl fmt::Debug for ProviderCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderCall")
            .field("url", &redact_url(&self.url))
            .field(
                "headers",
                &self
                    .headers
                    .iter()
                    .map(|(name, value)| {
                        if name.eq_ignore_ascii_case("authorization") {
                            (name.as_str(), "[redacted]")
                        } else {
                            (name.as_str(), value.as_str())
                        }
                    })
                    .collect::<Vec<_>>(),
            )
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// Replace `key=`, `token=`, and `license_key=` query values with a
/// redaction, for any place a URL might be printed.
pub(crate) fn redact_url(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for (index, part) in url.split('&').enumerate() {
        if index > 0 {
            out.push('&');
        }
        let lower = part.to_ascii_lowercase();
        if ["key=", "token=", "license_key=", "api_key="]
            .iter()
            .any(|marker| lower.contains(marker))
        {
            match part.split_once('=') {
                Some((name, _)) => {
                    out.push_str(name);
                    out.push_str("=[redacted]");
                }
                None => out.push_str(part),
            }
        } else {
            out.push_str(part);
        }
    }
    out
}

impl ProviderCall {
    /// The provider URL with any credential redacted.
    #[must_use]
    pub fn url(&self) -> String {
        redact_url(&self.url)
    }

    /// The full provider URL, credential included, for a custom
    /// transport to send. Never log this value.
    #[must_use]
    pub fn url_unredacted(&self) -> &str {
        &self.url
    }

    /// The request headers, for a custom transport to send. The
    /// authorization value is a credential; never log it.
    #[must_use]
    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    /// How long the call may take.
    #[must_use]
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// The largest response body the transport may return.
    #[must_use]
    pub fn max_response_bytes(&self) -> usize {
        self.max_response_bytes
    }
}

/// What the provider answered: an HTTP status, the `Retry-After`
/// seconds when sent, and the raw body, already size-capped.
#[derive(Debug, Clone)]
pub struct ProviderAnswer {
    pub status: u16,
    pub retry_after_seconds: Option<u64>,
    pub body: Vec<u8>,
}

/// How a prepared call reaches the network. The default is
/// [`FrameworkTransport`]; tests use [`GeoIpFake`], and an app with
/// its own egress rules can implement this trait. An implementation
/// must fail closed: return [`GeoIpError::Unavailable`] rather than
/// inventing an answer.
pub trait GeoIpTransport: Send + Sync {
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer, GeoIpError>> + Send + '_>>;
}

/// Sends through the framework HTTP client, so `client::fake()`
/// intercepts lookups in tests. Redirects are never followed: the
/// endpoint is fixed, and a 3xx is an unavailable provider, not a
/// new destination for the API key. The request URL is redacted in
/// client logs, and the response body is size-capped before
/// parsing.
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
                .user_agent(concat!("rupirate-geoip/", env!("CARGO_PKG_VERSION")))
                .configure_transport(|transport| {
                    transport
                        .redirect(client::reqwest::redirect::Policy::none())
                        .retry(client::reqwest::retry::never())
                }),
        }
    }
}

impl GeoIpTransport for FrameworkTransport {
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer, GeoIpError>> + Send + '_>> {
        Box::pin(async move {
            let mut request = self
                .client
                .get(&call.url)
                .timeout(call.timeout)
                .redact_url();
            for (name, value) in &call.headers {
                request = request.header(name, value);
            }
            let response = request
                .stream()
                .await
                .map_err(|_| GeoIpError::Unavailable)?;
            let status = response.status().as_u16();
            let retry_after_seconds = response
                .header("retry-after")
                .and_then(|value| value.trim().parse::<u64>().ok())
                .map(|seconds| seconds.min(86_400));
            // Cap enforced as bytes arrive, not after buffering.
            use laravel::stream::StreamExt as _;
            let mut body: Vec<u8> = Vec::new();
            let mut chunks = response.chunks();
            while let Some(chunk) = chunks.next().await {
                let chunk = chunk.map_err(|_| GeoIpError::Unavailable)?;
                if body.len() + chunk.len() > call.max_response_bytes {
                    return Err(GeoIpError::MalformedResponse);
                }
                body.extend_from_slice(&chunk);
            }
            Ok(ProviderAnswer {
                status,
                retry_after_seconds,
                body,
            })
        })
    }
}

/// A recording transport for tests: queue the answers calls should
/// get, then assert on what was sent. With nothing queued, every
/// call fails as unavailable, so a test that forgets to queue an
/// answer cannot pass by accident. Queued errors simulate outages.
#[derive(Default)]
pub struct GeoIpFake {
    queued: Mutex<std::collections::VecDeque<Result<ProviderAnswer, GeoIpError>>>,
    sent: Mutex<Vec<ProviderCall>>,
}

impl GeoIpFake {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue one answer per call, in order.
    pub fn queue(
        &self,
        answers: impl IntoIterator<Item = Result<ProviderAnswer, GeoIpError>>,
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
            retry_after_seconds: None,
            body: body.into().into_bytes(),
        })])
    }

    /// Queue a bare HTTP status with an empty body.
    pub fn queue_status(&self, status: u16) -> &Self {
        self.queue([Ok(ProviderAnswer {
            status,
            retry_after_seconds: None,
            body: Vec::new(),
        })])
    }

    /// Every call made, in order. Credentials are redacted in
    /// `Debug` and in [`ProviderCall::url`].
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

impl GeoIpTransport for GeoIpFake {
    fn send(
        &self,
        call: ProviderCall,
    ) -> Pin<Box<dyn Future<Output = Result<ProviderAnswer, GeoIpError>> + Send + '_>> {
        Box::pin(async move {
            if let Ok(mut sent) = self.sent.lock() {
                sent.push(call);
            }
            let queued = self
                .queued
                .lock()
                .ok()
                .and_then(|mut queue| queue.pop_front());
            queued.unwrap_or(Err(GeoIpError::Unavailable))
        })
    }
}
