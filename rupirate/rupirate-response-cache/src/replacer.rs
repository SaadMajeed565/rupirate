//! Replacers rewrite dynamic parts of a cached response: upstream's
//! `Replacer` interface.
//!
//! A replacer runs twice. `prepare` runs on the response just before it
//! is stored, swapping a per-request value for a placeholder.
//! `replace` runs on a copy of the stored response when it is served,
//! swapping the placeholder for the current request's value. The stored
//! entry itself is never mutated on a hit. Replacers read per-request
//! values from the current context (for example
//! `laravel::session::csrf_token()`), because the middleware has already
//! passed the request on by the time the response comes back.
//!
//! Register replacers on the `ResponseCache` service with
//! [`ResponseCache::with_replacer`](crate::ResponseCache::with_replacer)
//! and bind the customised service in the application:
//!
//! ```ignore
//! Application::configure().with_services(|app| {
//!     let cache = ResponseCache::new(app.config().section::<ResponseCacheConfig>())
//!         .with_replacer(CsrfTokenReplacer);
//!     app.instance(cache);
//! })
//! ```

use crate::response_cache::CachedResponse;

/// Placeholder a replacer swaps a per-request value for. It is long and
/// namespaced so it does not occur in a normal page.
pub const CSRF_TOKEN_PLACEHOLDER: &str = "__RUPIRATE_RESPONSE_CACHE_CSRF_TOKEN__";

/// Rewrite dynamic parts of a cached response around storage.
pub trait Replacer: std::fmt::Debug + Send + Sync {
    /// Rewrite `response` before it is stored, replacing a per-request
    /// value with a placeholder.
    fn prepare(&self, response: &mut CachedResponse);
    /// Rewrite a stored `response` copy before it is served, replacing
    /// the placeholder with the current request's value.
    fn replace(&self, response: &mut CachedResponse);
}

/// Upstream's CSRF token replacer: a cached page that carries the
/// session's CSRF token has it swapped for a placeholder at store time
/// and swapped back for the current request's token at serve time, so
/// one visitor's token is never served to another.
///
/// This only fires when a page carries a token without setting a cookie:
/// responses that set a cookie are never cached, and requests carrying
/// a cookie never read the cache. When the request has no session the
/// replacer is a no-op.
#[derive(Clone, Debug, Default)]
pub struct CsrfTokenReplacer;

impl Replacer for CsrfTokenReplacer {
    fn prepare(&self, response: &mut CachedResponse) {
        let Ok(token) = laravel::session::csrf_token() else {
            return;
        };
        replace_bytes(
            &mut response.body,
            token.as_bytes(),
            CSRF_TOKEN_PLACEHOLDER.as_bytes(),
        );
    }

    fn replace(&self, response: &mut CachedResponse) {
        let Ok(token) = laravel::session::csrf_token() else {
            return;
        };
        replace_bytes(
            &mut response.body,
            CSRF_TOKEN_PLACEHOLDER.as_bytes(),
            token.as_bytes(),
        );
    }
}

/// Replace every non-overlapping occurrence of `from` in `body` with
/// `to`. A no-op when `from` is empty or absent.
fn replace_bytes(body: &mut Vec<u8>, from: &[u8], to: &[u8]) {
    if from.is_empty() || !contains_bytes(body, from) {
        return;
    }
    let mut replaced = Vec::with_capacity(body.len());
    let mut rest = body.as_slice();
    while let Some(at) = find_subslice(rest, from) {
        replaced.extend_from_slice(&rest[..at]);
        replaced.extend_from_slice(to);
        rest = &rest[at + from.len()..];
    }
    replaced.extend_from_slice(rest);
    *body = replaced;
}

pub(crate) fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    find_subslice(haystack, needle).is_some()
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    // First-byte candidates only: a naive windows scan over a
    // 16 MiB body of near-matches is quadratic-feeling.
    (0..=haystack.len() - needle.len())
        .filter(|&at| haystack[at] == needle[0])
        .find(|&at| &haystack[at..at + needle.len()] == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_response(body: &[u8]) -> CachedResponse {
        CachedResponse {
            status: 200,
            headers: vec![],
            body: body.to_vec(),
            cached_at: 0,
            vary: vec![],
            vary_values: vec![],
            expires_at: 0,
        }
    }

    #[test]
    fn replace_bytes_swaps_every_occurrence() {
        let mut body = b"aaTOKENbbTOKENcc".to_vec();
        replace_bytes(&mut body, b"TOKEN", b"X");
        assert_eq!(body, b"aaXbbXcc");
    }

    #[test]
    fn replace_bytes_is_a_noop_without_a_match() {
        let mut body = b"nothing here".to_vec();
        replace_bytes(&mut body, b"TOKEN", b"X");
        assert_eq!(body, b"nothing here");
    }

    #[test]
    fn placeholder_round_trips_a_token() {
        // The replacer needs a session for the real token, so this test
        // covers the byte replacement it is built on: prepare swaps the
        // token out, replace swaps the placeholder back.
        let token = b"test-csrf-token-123";
        let mut stored = make_response(b"<input value=\"test-csrf-token-123\">");
        replace_bytes(&mut stored.body, token, CSRF_TOKEN_PLACEHOLDER.as_bytes());
        assert_eq!(
            stored.body,
            format!("<input value=\"{CSRF_TOKEN_PLACEHOLDER}\">").as_bytes()
        );
        replace_bytes(&mut stored.body, CSRF_TOKEN_PLACEHOLDER.as_bytes(), token);
        assert_eq!(stored.body, b"<input value=\"test-csrf-token-123\">");
    }
}
