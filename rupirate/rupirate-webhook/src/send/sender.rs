use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

#[cfg(feature = "laravel")]
use laravel::http::client::{self, Client};

/// One prepared HTTP attempt: everything the sender needs, with
/// the signature already computed for this attempt's timestamp.
/// `Debug` shows shape only: the URL, headers (which carry the
/// signature), and payload are never printed.
#[derive(Clone)]
pub struct PreparedAttempt {
    pub url: String,
    pub host: String,
    pub headers: Vec<(String, String)>,
    pub payload: Vec<u8>,
    pub timeout: Duration,
}

impl std::fmt::Debug for PreparedAttempt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedAttempt")
            .field("host", &self.host)
            .field("headers", &self.headers.len())
            .field("payload_bytes", &self.payload.len())
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

/// What one attempt got back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttemptOutcome {
    /// The HTTP status, or `None` when no response arrived
    /// (connection failure, timeout, TLS failure).
    pub status: Option<u16>,
    /// The receiver's `Retry-After` ask, when it sent a usable one.
    pub retry_after: Option<Duration>,
}

impl AttemptOutcome {
    pub fn status(status: u16) -> Self {
        Self {
            status: Some(status),
            retry_after: None,
        }
    }

    pub fn no_response() -> Self {
        Self {
            status: None,
            retry_after: None,
        }
    }
}

/// How an attempt reaches the network. With the `laravel`
/// feature the default is `FrameworkSender`; tests use
/// [`WebhookFake`], and an app with its own egress rules can
/// implement this trait. Without the feature there is no default
/// sender: set one with `Webhooks::sender`, or sending fails
/// closed instead of silently pretending to deliver.
pub trait Sender: Send + Sync {
    fn send(
        &self,
        attempt: PreparedAttempt,
    ) -> Pin<Box<dyn Future<Output = AttemptOutcome> + Send + '_>>;
}

/// Sends through the framework HTTP client, so `client::fake()`
/// intercepts deliveries in tests. Redirects are never followed:
/// a 3xx is reported as the attempt's status, so a public URL
/// cannot bounce a signed payload to an internal address. The
/// response is streamed and its body dropped unread, so a
/// hostile receiver cannot make the sender buffer a huge body;
/// only the status and `Retry-After` are read. Requires the
/// `laravel` feature.
#[cfg(feature = "laravel")]
#[derive(Clone)]
pub struct FrameworkSender {
    client: Client,
}

#[cfg(feature = "laravel")]
impl Default for FrameworkSender {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "laravel")]
impl FrameworkSender {
    pub fn new() -> Self {
        Self {
            client: Client::new()
                .user_agent(concat!("rupirate-webhook/", env!("CARGO_PKG_VERSION")))
                .configure_transport(|transport| {
                    transport
                        .redirect(client::reqwest::redirect::Policy::none())
                        .retry(client::reqwest::retry::never())
                }),
        }
    }
}

#[cfg(feature = "laravel")]
impl Sender for FrameworkSender {
    fn send(
        &self,
        attempt: PreparedAttempt,
    ) -> Pin<Box<dyn Future<Output = AttemptOutcome> + Send + '_>> {
        Box::pin(async move {
            let mut request = self
                .client
                .post(attempt.url)
                .body(attempt.payload, "application/json")
                .timeout(attempt.timeout)
                .redact_url();
            for (name, value) in &attempt.headers {
                request = request.header(name, value);
            }
            match request.stream().await {
                Ok(response) => AttemptOutcome {
                    status: Some(response.status().as_u16()),
                    retry_after: response.header("retry-after").and_then(parse_retry_after),
                },
                Err(_) => AttemptOutcome::no_response(),
            }
        })
    }
}

/// Parse a `Retry-After` value in delta-seconds form. The HTTP-date
/// form is ignored; the policy's own backoff still applies. The
/// value is capped here so a hostile receiver cannot ask for an
/// unbounded wait (the policy caps again).
#[cfg(feature = "laravel")]
fn parse_retry_after(value: &str) -> Option<Duration> {
    let seconds: u64 = value.trim().parse().ok()?;
    Some(Duration::from_secs(seconds.min(86_400)))
}

/// The most attempts [`WebhookFake`] records. Older records drop
/// past this, so a long test run cannot grow it without bound.
pub const MAX_RECORDED_ATTEMPTS: usize = 10_000;

/// A recording sender for tests: queue the outcomes attempts
/// should get, then assert on what was sent. With nothing queued,
/// every attempt delivers with 200.
#[derive(Default)]
pub struct WebhookFake {
    queued: Mutex<std::collections::VecDeque<AttemptOutcome>>,
    sent: Mutex<std::collections::VecDeque<PreparedAttempt>>,
}

impl WebhookFake {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue one outcome per attempt, in order.
    pub fn queue(&self, outcomes: impl IntoIterator<Item = AttemptOutcome>) -> &Self {
        if let Ok(mut queued) = self.queued.lock() {
            queued.extend(outcomes);
        }
        self
    }

    /// Every attempt made, in order.
    pub fn sent(&self) -> Vec<PreparedAttempt> {
        self.sent
            .lock()
            .map(|sent| sent.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn sent_count(&self) -> usize {
        self.sent.lock().map(|sent| sent.len()).unwrap_or(0)
    }
}

impl Sender for WebhookFake {
    fn send(
        &self,
        attempt: PreparedAttempt,
    ) -> Pin<Box<dyn Future<Output = AttemptOutcome> + Send + '_>> {
        let outcome = self
            .queued
            .lock()
            .ok()
            .and_then(|mut queued| queued.pop_front())
            .unwrap_or_else(|| AttemptOutcome::status(200));
        if let Ok(mut sent) = self.sent.lock() {
            sent.push_back(attempt);
            while sent.len() > MAX_RECORDED_ATTEMPTS {
                sent.pop_front();
            }
        }
        Box::pin(async move { outcome })
    }
}
