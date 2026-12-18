//! The middleware that puts the policy on the response.

use std::sync::Arc;

use laravel::container::Inject;
use laravel::http::{middleware, Next, Request, Response};

use crate::nonce::Nonce;
use crate::policy::CspPolicy;

/// Send the configured Content-Security-Policy on the response.
///
/// Attach it to the routes that serve pages, usually the whole
/// `web` group:
///
/// ```ignore
/// route.get("/", home).middleware(add_csp_headers);
/// ```
///
/// The policy comes from the provider: the `basic` preset by
/// default, shaped by the `CSP_*` environment settings. For a
/// policy built in code, use [`add_csp_policy`] instead.
///
/// When the policy uses a nonce, a fresh one is generated for this
/// request before the handler runs and handed to the framework, so
/// `{{ csp_nonce() }}` in templates and the Vite tags carry the
/// same value the header does. A response that already carries a
/// policy header keeps it: a handler that set its own policy on
/// purpose wins, the same rule the framework's security headers
/// follow.
#[middleware]
pub async fn add_csp_headers(
    policy: Inject<CspPolicy>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    respond_with(&policy, request, next).await
}

/// Send `policy` on the response, for a policy built in code
/// rather than from configuration:
///
/// ```ignore
/// use std::sync::Arc;
/// use rupirate_csp::{add_csp_policy, CspPolicy, Directive, Keyword};
///
/// let policy = CspPolicy::basic()
///     .add(Directive::ConnectSrc, [Keyword::SelfOrigin]);
/// route.get("/", home).middleware(add_csp_policy(Arc::new(policy)));
/// ```
///
/// Everything [`add_csp_headers`] does applies: a fresh nonce per
/// request when the policy uses one, report-only when the policy
/// says so, and a policy header the handler set itself wins.
#[middleware]
pub async fn add_csp_policy(
    request: Request,
    next: Next,
    policy: Arc<CspPolicy>,
) -> laravel::Result<Response> {
    respond_with(&policy, request, next).await
}

/// Shared by both middleware: nonce first, handler second, header
/// last, so templates render with the nonce the header will carry.
async fn respond_with(
    policy: &CspPolicy,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    if policy.is_empty() {
        return Ok(next.run(request).await);
    }
    policy.validate()?;

    let nonce = if policy.uses_nonce() {
        let nonce = Nonce::generate();
        laravel::view::use_csp_nonce(nonce.as_str());
        Some(nonce)
    } else {
        None
    };

    let mut response = next.run(request).await;

    // A policy the handler set itself wins. The reporting
    // endpoints are still sent when the handler did not set them:
    // its policy may name a group this policy defines. A policy
    // with endpoints but no directives sends no policy header at
    // all, never an empty one.
    if policy.has_directives() && !response.headers().contains_key(policy.header_name()) {
        // If the handler replaced the nonce, the page carries that
        // one, so the header must too, or every inline script it
        // approved would be blocked. Only a nonce-shaped value is
        // trusted: one carrying header syntax falls back to ours.
        let header_nonce = nonce.as_ref().map(|ours| match laravel::view::csp_nonce() {
            Some(theirs) if Nonce::is_valid(&theirs) => theirs,
            _ => ours.as_str().to_owned(),
        });
        response = response.with_header(
            policy.header_name(),
            policy.header_value(header_nonce.as_deref())?,
        );
    }
    if let Some(endpoints) = policy.reporting_endpoints_value() {
        if !response.headers().contains_key("reporting-endpoints") {
            response = response.with_header("reporting-endpoints", endpoints);
        }
    }
    Ok(response)
}
