//! The event the middleware dispatches when it catches spam.

use crate::honeypot::HoneypotError;

/// Dispatched by the honeypot middleware before the spam responder
/// runs, so the application can log or count rejected submissions.
///
/// The event carries the request method, path, and the typed reason —
/// never the body, the time token, or the secret. Listen for it with
/// `with_events`:
///
/// ```ignore
/// use laravel::event::Event;
/// use rupirate_captcha::honeypot::SpamDetectedEvent;
///
/// async fn log_spam(event: Event<SpamDetectedEvent>) {
///     log::warn!("spam rejected: {} {} ({})", event.method, event.path, event.reason);
/// }
///
/// Application::configure().with_events(|events, _| {
///     events.listen(log_spam);
/// })
/// ```
///
/// Direct [`Honeypot::validate`](crate::honeypot::Honeypot::validate)
/// calls and the validation rule do not dispatch this event.
#[derive(Debug, Clone)]
pub struct SpamDetectedEvent {
    /// The request method, e.g. `POST`.
    pub method: String,
    /// The request path, e.g. `/contact`.
    pub path: String,
    /// Why the submission looked like spam.
    pub reason: HoneypotError,
}
