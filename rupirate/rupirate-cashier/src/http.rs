//! The built-in webhook endpoints: `POST /stripe/webhook` and
//! `POST /paddle/webhook` (each registered when its provider
//! feature is compiled in).
//!
//! The provider posts here. The handler hands the framework request to the `Cashier`
//! service, which reads the exact raw body (needed for
//! signature verification; a parsed body won't do), verifies
//! the signature header, and hands the webhook to the `Cashier`
//! service, which parses it, deduplicates it, and dispatches a
//! framework event for the app's listeners.
//!
//! A bad signature is a `400`; a missing webhook secret is a
//! `500`, because the endpoint can't verify anything without one;
//! a verified payload with no event id is a `400`; a delivery for
//! the provider the app does not bill through is a `400`. The
//! routes are registered without a middleware group, so no CSRF
//! token or session is involved, and they are throttled (120
//! requests a minute per client IP, their own buckets) so a flood
//! costs one cache counter per request.

use laravel::container::Inject;
use laravel::http::{Request, Response};

use crate::cashier::Cashier;

/// Load the request body so the exact raw bytes are available for
/// signature verification, and refuse a body the framework does
/// not keep as raw bytes.
///
/// A handler's `Request` argument is already loaded by the
/// framework, so this is a no-op there; in middleware, where the
/// body is not read yet, it reads it (under the route's body
/// limit). A multipart body is refused before anything is read:
/// the framework stores multipart files on disk instead of
/// keeping the raw bytes, so no signature over the raw body can
/// be verified from it.
pub(crate) async fn load_webhook_body(request: &mut Request) -> laravel::Result<()> {
    let content_type = request.header("content-type").unwrap_or_default();
    let media_type = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if media_type == "multipart/form-data" {
        return Err(laravel::abort_with(
            400,
            "the webhook has no raw body: multipart bodies are not kept as raw bytes",
        ));
    }
    request.load_input().await?;
    if request.content().is_none() {
        return Err(laravel::abort_with(400, "the webhook has no body"));
    }
    Ok(())
}

/// Receive a Stripe webhook at `POST /stripe/webhook`.
#[cfg(feature = "stripe")]
pub async fn stripe_webhook(
    cashier: Inject<Cashier>,
    mut request: Request,
) -> laravel::Result<Response> {
    cashier.webhooks().handle_request(&mut request).await?;
    Ok(Response::new("Received"))
}

/// Receive a Paddle webhook at `POST /paddle/webhook`.
#[cfg(feature = "paddle")]
pub async fn paddle_webhook(
    cashier: Inject<Cashier>,
    mut request: Request,
) -> laravel::Result<Response> {
    cashier
        .webhooks()
        .handle_paddle_request(&mut request)
        .await?;
    Ok(Response::new("Received"))
}
