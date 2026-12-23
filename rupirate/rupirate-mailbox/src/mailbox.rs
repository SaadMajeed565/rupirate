//! The mailbox: routing inbound email to handlers.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use crate::dedup::{DedupStore, InMemoryDedup};
use crate::drivers::MailboxDriver;
use crate::email::InboundEmail;
use crate::error::MailboxError;
use crate::request::{Limits, WebhookRequest};

/// What a handler returns. An error answers the provider with a
/// 500 so it retries, and the delivery is not marked seen.
pub type HandlerResult = Result<(), MailboxError>;

/// One mail handler: the code that runs when a route matches.
///
/// Implement this on a struct, or pass a closure to the routing
/// methods; closures that return a future work directly.
pub trait MailHandler: Send + Sync {
    fn handle<'a>(
        &'a self,
        email: &'a InboundEmail,
    ) -> Pin<Box<dyn Future<Output = HandlerResult> + Send + 'a>>;
}

impl<F, Fut> MailHandler for F
where
    F: Fn(&InboundEmail) -> Fut + Send + Sync,
    Fut: Future<Output = HandlerResult> + Send + 'static,
{
    fn handle<'a>(
        &'a self,
        email: &'a InboundEmail,
    ) -> Pin<Box<dyn Future<Output = HandlerResult> + Send + 'a>> {
        // The closure's future must not borrow the email past
        // this call; handlers that need the email owned clone
        // what they keep. The bound is stated in the routing
        // methods' documentation.
        let email = email.clone();
        Box::pin(async move { self(&email).await })
    }
}

enum RouteKind {
    /// Recipient pattern: an exact address, `*@domain`, or a
    /// bare domain.
    To(String),
    /// Sender pattern, same shapes. Convenience routing only:
    /// the sender address is forgeable.
    From(String),
    /// Case-insensitive subject substring.
    SubjectContains(String),
    Fallback,
}

struct Route {
    kind: RouteKind,
    handler: Arc<dyn MailHandler>,
}

/// What happened to one delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// The provider's delivery identifier, when it sent one.
    pub id: Option<String>,
    pub provider: &'static str,
    /// The delivery was already seen; no handler ran.
    pub duplicate: bool,
    /// A handler ran and succeeded. `false` with `duplicate`
    /// false means no route matched and there was no fallback:
    /// the email was accepted and dropped, which the log notes.
    pub handled: bool,
}

/// The mailbox: routes plus deduplication, receiving verified
/// email from a provider driver.
///
/// Register routes once, usually where your application boots
/// its providers, then point the provider's inbound webhook at
/// the built-in endpoint (or call [`Mailbox::receive`] from your
/// own handler). Routes match in registration order; the first
/// match wins, and a fallback route catches the rest.
///
/// ```ignore
/// mailbox
///     .to("support@example.com", |email: &InboundEmail| async move {
///         // Open a ticket from email.subject and email.text_body.
///         Ok(())
///     })
///     .fallback(|email: &InboundEmail| async move { Ok(()) });
/// ```
pub struct Mailbox {
    routes: RwLock<Vec<Route>>,
    dedup: Arc<dyn DedupStore>,
    limits: Limits,
}

impl Default for Mailbox {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Mailbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mailbox")
            .field(
                "routes",
                &self.routes.read().map(|routes| routes.len()).unwrap_or(0),
            )
            .field("limits", &self.limits)
            .finish()
    }
}

impl Mailbox {
    #[must_use]
    pub fn new() -> Self {
        Self {
            routes: RwLock::new(Vec::new()),
            dedup: Arc::new(InMemoryDedup::default()),
            limits: Limits::default(),
        }
    }

    /// Use your own deduplication store (database-backed, for
    /// more than one process).
    #[must_use]
    pub fn with_dedup(mut self, dedup: Arc<dyn DedupStore>) -> Self {
        self.dedup = dedup;
        self
    }

    /// Set the size limits every driver enforces.
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits.clamped();
        self
    }

    #[must_use]
    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Route mail addressed to a recipient pattern: an exact
    /// address (`support@example.com`), a whole domain
    /// (`*@example.com`), or a bare domain (`example.com`).
    /// Matching is case-insensitive and checks every `To`
    /// address.
    pub fn to(&self, pattern: &str, handler: impl MailHandler + 'static) -> &Self {
        self.add_route(RouteKind::To(pattern.trim().to_ascii_lowercase()), handler)
    }

    /// Route mail from a sender pattern, same shapes as
    /// [`Mailbox::to`].
    ///
    /// The sender address is a claim anyone can forge. Route on
    /// it for convenience; authorize on
    /// `email.authentication`, never on the address alone.
    pub fn from(&self, pattern: &str, handler: impl MailHandler + 'static) -> &Self {
        self.add_route(
            RouteKind::From(pattern.trim().to_ascii_lowercase()),
            handler,
        )
    }

    /// Route mail whose subject contains the needle,
    /// case-insensitively. The subject is sender-controlled;
    /// this is sorting, not authorization.
    pub fn subject_contains(&self, needle: &str, handler: impl MailHandler + 'static) -> &Self {
        self.add_route(
            RouteKind::SubjectContains(needle.trim().to_ascii_lowercase()),
            handler,
        )
    }

    /// Route everything no earlier route matched. Register it
    /// last: routes match in registration order.
    pub fn fallback(&self, handler: impl MailHandler + 'static) -> &Self {
        self.add_route(RouteKind::Fallback, handler)
    }

    fn add_route(&self, kind: RouteKind, handler: impl MailHandler + 'static) -> &Self {
        if let Ok(mut routes) = self.routes.write() {
            routes.push(Route {
                kind,
                handler: Arc::new(handler),
            });
        }
        self
    }

    /// Receive one delivery: enforce the payload cap, let the
    /// driver verify and parse it, deduplicate, route, and run
    /// the handler.
    ///
    /// Verification happens before parsing in every driver, and
    /// deduplication after parsing (the key comes from the
    /// verified payload). A handler error releases the dedup
    /// claim and propagates, so the provider's retry is
    /// processed again.
    ///
    /// # Errors
    ///
    /// The driver's [`MailboxError`] for a refused delivery, or
    /// the handler's error.
    pub async fn receive(
        &self,
        driver: &dyn MailboxDriver,
        request: WebhookRequest,
    ) -> Result<Receipt, MailboxError> {
        self.limits.check_payload(request.total_bytes())?;
        let email = driver.parse(&request, &self.limits).await?;
        self.dispatch(email).await
    }

    /// Receive one delivery straight from the framework
    /// request: the request-based path for your own endpoint.
    ///
    /// The exact raw body bytes and the headers are read from
    /// `request` for you (see [`WebhookRequest::from_request`]),
    /// then the delivery goes through [`Mailbox::receive`] with
    /// `driver`: verify, parse, deduplicate, route. A signature
    /// over the raw body verifies over the bytes the provider
    /// sent, never over a re-serialized body. In a handler the
    /// framework has already read the body; in middleware this
    /// reads it first, under the route's body limit.
    ///
    /// Mailgun and SendGrid post `multipart/form-data`, which
    /// has no raw bytes to read back from a framework request;
    /// those deliveries are refused here and go through
    /// [`Mailbox::receive`] with a [`WebhookRequest::form`]
    /// built from the fields and files your handler extracts.
    ///
    /// # Errors
    ///
    /// As [`WebhookRequest::from_request`] and
    /// [`Mailbox::receive`].
    pub async fn receive_request(
        &self,
        driver: &dyn MailboxDriver,
        request: &mut laravel::http::Request,
    ) -> Result<Receipt, MailboxError> {
        let webhook = WebhookRequest::from_request(request).await?;
        self.receive(driver, webhook).await
    }

    /// Route an already-parsed email. [`Mailbox::receive`] is
    /// the normal entry; this is for tests and for applications
    /// that parse through a driver themselves.
    pub async fn dispatch(&self, email: InboundEmail) -> Result<Receipt, MailboxError> {
        let dedup_key = email
            .id
            .as_ref()
            .map(|id| format!("{}:{id}", email.provider));
        if let Some(key) = &dedup_key {
            if !self.dedup.claim(key) {
                return Ok(Receipt {
                    id: email.id.clone(),
                    provider: email.provider,
                    duplicate: true,
                    handled: false,
                });
            }
        }
        let handler = {
            let routes = match self.routes.read() {
                Ok(routes) => routes,
                Err(_) => {
                    // The claim must not outlive a delivery that
                    // never ran: release it so a retry is not
                    // deduplicated away.
                    if let Some(key) = &dedup_key {
                        self.dedup.release(key);
                    }
                    return Err(MailboxError::Handler("mailbox routes unavailable"));
                }
            };
            routes
                .iter()
                .find(|route| route_matches(&route.kind, &email))
                .map(|route| route.handler.clone())
        };
        let Some(handler) = handler else {
            // No route ran it, so nothing was handled: release
            // the claim. Keeping it would deduplicate away the
            // provider's retry even after a route is registered.
            if let Some(key) = &dedup_key {
                self.dedup.release(key);
            }
            log::info!(
                "mailbox: no route matched provider={} id={}",
                email.provider,
                email.id.as_deref().unwrap_or("-")
            );
            return Ok(Receipt {
                id: email.id.clone(),
                provider: email.provider,
                duplicate: false,
                handled: false,
            });
        };
        // A panicking handler is a handler error, not a crashed
        // request: the claim is released so the provider retry
        // re-runs it instead of being deduplicated away.
        let mut handler_future = Box::pin(handler.handle(&email));
        let outcome = std::future::poll_fn(|cx| {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                handler_future.as_mut().poll(cx)
            })) {
                Ok(std::task::Poll::Ready(result)) => std::task::Poll::Ready(Some(result)),
                Ok(std::task::Poll::Pending) => std::task::Poll::Pending,
                Err(_) => std::task::Poll::Ready(None),
            }
        })
        .await;
        match outcome {
            Some(Ok(())) => Ok(Receipt {
                id: email.id.clone(),
                provider: email.provider,
                duplicate: false,
                handled: true,
            }),
            Some(Err(error)) => {
                if let Some(key) = &dedup_key {
                    self.dedup.release(key);
                }
                Err(error)
            }
            None => {
                if let Some(key) = &dedup_key {
                    self.dedup.release(key);
                }
                Err(MailboxError::Handler("mail handler panicked"))
            }
        }
    }
}

fn route_matches(kind: &RouteKind, email: &InboundEmail) -> bool {
    match kind {
        RouteKind::To(pattern) => email
            .to
            .iter()
            .any(|address| address_matches(pattern, &address.address)),
        RouteKind::From(pattern) => address_matches(pattern, &email.from.address),
        RouteKind::SubjectContains(needle) => {
            !needle.is_empty() && email.subject.to_ascii_lowercase().contains(needle)
        }
        RouteKind::Fallback => true,
    }
}

/// An exact address, `*@domain`, or a bare domain, all already
/// lowercased on both sides.
fn address_matches(pattern: &str, address: &str) -> bool {
    if let Some(domain) = pattern.strip_prefix("*@") {
        return address.rsplit('@').next() == Some(domain);
    }
    if pattern.contains('@') {
        return pattern == address;
    }
    address.rsplit('@').next() == Some(pattern)
}
