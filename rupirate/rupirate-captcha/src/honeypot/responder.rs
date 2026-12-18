//! What happens when a submission is caught as spam.
//!
//! Upstream `spatie/laravel-honeypot` answers spam with a blank page by
//! default and lets the application replace the response. This package
//! keeps its `422` rejection as the default middleware behavior (see
//! [`validate_honeypot`](crate::middleware::validate_honeypot)) and
//! offers the same responders for the configurable middleware
//! [`protect_against_spam`](crate::middleware::protect_against_spam):
//! pass one to it, or implement [`SpamResponder`] for your own.

use std::future::Future;
use std::pin::Pin;

use laravel::http::{Next, Redirect, Request, Response};

use crate::honeypot::HoneypotError;

/// Answers a submission the honeypot caught as spam.
///
/// Receives the request, the next middleware, and the exact reason, so
/// a responder can answer differently per reason, or deliberately
/// continue the pipeline with `next.run(request).await`.
pub trait SpamResponder: Send + Sync {
    fn respond(
        &self,
        request: Request,
        next: Next,
        reason: HoneypotError,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Response>> + Send + '_>>;
}

/// The upstream default: an empty `200` response. The spam submission
/// is silently discarded without telling the bot why.
pub struct BlankPageResponder;

impl SpamResponder for BlankPageResponder {
    fn respond(
        &self,
        _request: Request,
        _next: Next,
        _reason: HoneypotError,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Response>> + Send + '_>> {
        Box::pin(async move { Ok(Response::new("")) })
    }
}

/// Reject with `422` and a generic message that reveals nothing about
/// which check caught the submission. This is what the plain
/// [`validate_honeypot`](crate::middleware::validate_honeypot)
/// middleware does.
pub struct RejectSpamResponder;

impl SpamResponder for RejectSpamResponder {
    fn respond(
        &self,
        _request: Request,
        _next: Next,
        _reason: HoneypotError,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Response>> + Send + '_>> {
        Box::pin(async move {
            Ok(
                Response::new("This form could not be accepted. Reload the page and try again.")
                    .with_status(422),
            )
        })
    }
}

/// Redirect back with `303` to the page the submission came from (the
/// `Referer`, the session's previous URL, or the application URL), so a
/// browser shows the form again with fresh honeypot fields. Use this
/// for Inertia forms: it returns a page response or redirect, never a
/// bare `422` or an empty `200`.
///
/// Panics outside an application context, like the framework's own
/// `Redirect::back()`: only use it inside a request, which the
/// middleware always is.
pub struct RedirectBackResponder;

impl SpamResponder for RedirectBackResponder {
    fn respond(
        &self,
        _request: Request,
        _next: Next,
        _reason: HoneypotError,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Response>> + Send + '_>> {
        Box::pin(async move { Ok(Response::new(Redirect::back().status(303))) })
    }
}
