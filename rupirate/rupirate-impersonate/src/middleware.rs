//! Keeping impersonated sessions out of sensitive routes, and
//! ending impersonations that have run too long.

use laravel::container::Inject;
use laravel::http::{middleware, Middleware, Next, Request, Response};

use crate::impersonation::Impersonation;

/// Refuse the request with `403` while an impersonation is
/// running. Attach it to routes an impersonator must never use as
/// somebody else: password and email changes, billing, API tokens,
/// account deletion.
///
/// ```ignore
/// use rupirate::impersonate::protect_from_impersonation;
///
/// route.post("/password", update_password)
///     .middleware(protect_from_impersonation);
/// ```
///
/// A request with no session is refused too: a route that needs
/// this protection needs a session to prove nobody is
/// impersonating, and failing closed beats guessing. Corrupt
/// impersonation state counts as impersonating, for the same
/// reason.
#[middleware]
pub async fn protect_from_impersonation(
    impersonation: Inject<Impersonation>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    let session = request.session().map_err(|_| laravel::abort(403))?;
    if impersonation.is_impersonating(session) {
        return Err(laravel::abort(403));
    }
    Ok(next.run(request).await)
}

/// End an impersonation that has run past its TTL, then refuse
/// the request with `403`.
///
/// Attach it to every route an impersonated session can reach,
/// such as the whole `web` group. Without it,
/// `IMPERSONATE_TTL_MINUTES` only reports through
/// [`Impersonation::is_expired`](crate::Impersonation::is_expired)
/// and nothing ends a stale impersonation. The expired session
/// is invalidated, as
/// [`Impersonation::expire`](crate::Impersonation::expire) does,
/// and the request is refused rather than run as a guest: it was
/// made as the impersonated user, and running it as nobody, or
/// as the impersonator, would both be wrong. The next request is
/// an ordinary guest request.
///
/// ```ignore
/// use rupirate::impersonate::ExpireImpersonation;
///
/// route.middleware(ExpireImpersonation).group(|route| {
///     // every web route
/// });
/// ```
///
/// A request with no session passes: there is no impersonation
/// to expire, and routes that need a session refuse guests
/// themselves. This is the one place that differs from
/// [`protect_from_impersonation`], which guards a specific
/// sensitive route and fails closed without a session.
#[derive(Clone, Copy, Debug, Default)]
pub struct ExpireImpersonation;

impl Middleware for ExpireImpersonation {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let Ok(session) = request.session() else {
            return Ok(next.run(request).await);
        };
        let impersonation = laravel::resolve::<Impersonation>().await?;
        if impersonation.expire(session).await? {
            return Err(laravel::abort(403));
        }
        Ok(next.run(request).await)
    }
}
