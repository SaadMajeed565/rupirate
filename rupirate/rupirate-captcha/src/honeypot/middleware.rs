//! The honeypot middleware: reject spam submissions before the handler.

use std::collections::HashMap;
use std::sync::Arc;

use laravel::container::Inject;
use laravel::http::{middleware, Next, Request, Response};

use crate::honeypot::event::SpamDetectedEvent;
use crate::honeypot::responder::{RejectSpamResponder, SpamResponder};
use crate::honeypot::Honeypot;

/// Reject form/JSON submissions that trip the honeypot: a filled
/// honeypot field, a missing or tampered time token, a submission
/// faster than a human could type, or a stale form. Answers with `422`
/// and a generic message that reveals nothing about which check
/// caught the submission. Attach to the routes that accept form
/// submissions:
///
/// ```ignore
/// route.post("/contact", contact::store).middleware(validate_honeypot);
/// ```
///
/// For another response, use [`protect_against_spam`] with a
/// [`SpamResponder`]. Safe methods (`GET`, `HEAD`, `OPTIONS`) are
/// never checked.
#[middleware]
pub async fn validate_honeypot(
    honeypot: Inject<Honeypot>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    respond_with(honeypot, request, next, &RejectSpamResponder).await
}

/// Reject spam submissions like [`validate_honeypot`], but answer with
/// the given responder instead of `422`:
///
/// ```ignore
/// use std::sync::Arc;
/// use rupirate_captcha::honeypot::{protect_against_spam, BlankPageResponder};
///
/// route
///     .post("/contact", contact::store)
///     .middleware(protect_against_spam(Arc::new(BlankPageResponder)));
/// ```
///
/// Any type implementing [`SpamResponder`] works, so the application
/// can answer differently per reason, or deliberately continue the
/// pipeline. Safe methods (`GET`, `HEAD`, `OPTIONS`) are never
/// checked.
#[middleware]
pub async fn protect_against_spam(
    honeypot: Inject<Honeypot>,
    request: Request,
    next: Next,
    responder: Arc<dyn SpamResponder>,
) -> laravel::Result<Response> {
    respond_with(honeypot, request, next, responder.as_ref()).await
}

/// Shared by both middleware: check the submission, dispatch
/// [`SpamDetectedEvent`] when it is spam, and let the responder
/// answer. A listener error stops the request with that error.
async fn respond_with(
    honeypot: Inject<Honeypot>,
    mut request: Request,
    next: Next,
    responder: &dyn SpamResponder,
) -> laravel::Result<Response> {
    let method = request.method().as_str().to_string();
    if honeypot.enabled() && method != "GET" && method != "HEAD" && method != "OPTIONS" {
        request.load_input().await?;
        // Read the whole body as values, not as a flat string map: a
        // submission with a nested field (an array, an object, a
        // number) must not fail the parse and look like a missing
        // token. Files are excluded by `parse`, so an uploaded file
        // can never stand in for the trap field or the token, and
        // query parameters cannot replace body fields.
        let raw: HashMap<String, serde_json::Value> = request.parse().unwrap_or_default();
        if let Err(reason) = honeypot.validate_values(&raw) {
            laravel::event::dispatch(SpamDetectedEvent {
                method,
                path: request.path().to_string(),
                reason: reason.clone(),
            })
            .await?;
            return responder.respond(request, next, reason).await;
        }
    }
    Ok(next.run(request).await)
}
