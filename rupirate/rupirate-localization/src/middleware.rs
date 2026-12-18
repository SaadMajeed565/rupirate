//! The middleware that detects the current locale for a request.

use std::sync::Arc;

use laravel::container::Inject;
use laravel::http::{middleware, Next, Request, Response};

use crate::locale::Locale;
use crate::localization::Localization;
use crate::negotiator::LocaleSource;

/// The current locale for a request, stored as a request
/// extension by [`detect_locale`]. Handlers read it with
/// `request.extension::<CurrentLocale>()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentLocale(pub Locale);

impl CurrentLocale {
    /// The negotiated locale.
    pub fn locale(&self) -> &Locale {
        &self.0
    }
}

/// Detect the current locale and hand it to the handler.
///
/// Attach it to the routes that serve pages, usually the whole
/// `web` group:
///
/// ```ignore
/// route.get("/posts", index).middleware(detect_locale);
/// ```
///
/// Negotiation runs path segment first, then the locale cookie,
/// then `Accept-Language`, then the default, always against the
/// supported allowlist from configuration. The result is stored
/// as a [`CurrentLocale`] request extension, replacing anything
/// already there, so a value the client sent can never pose as
/// the detected locale. The response carries `Content-Language`
/// and `Vary: Accept-Language, Cookie`, and when the URL named
/// the locale the cookie is set to remember it. The cookie value
/// is the allowlisted tag itself, never raw client input.
#[middleware]
pub async fn detect_locale(
    localization: Inject<Localization>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    respond_with(&localization, request, next).await
}

/// Detect the locale with a [`Localization`] built in code rather
/// than from configuration:
///
/// ```ignore
/// use std::sync::Arc;
/// use rupirate_localization::{detect_locale_with, Locale, Localization};
///
/// let localization = Localization::new(
///     vec![Locale::parse("en")?, Locale::parse("fr")?],
///     Locale::parse("en")?,
/// )?;
/// route.get("/posts", index)
///     .middleware(detect_locale_with(Arc::new(localization)));
/// ```
///
/// Everything [`detect_locale`] does applies.
#[middleware]
pub async fn detect_locale_with(
    request: Request,
    next: Next,
    localization: Arc<Localization>,
) -> laravel::Result<Response> {
    respond_with(&localization, request, next).await
}

async fn respond_with(
    localization: &Localization,
    mut request: Request,
    next: Next,
) -> laravel::Result<Response> {
    let cookie_value = localization
        .cookie_name()
        .and_then(|name| request.cookie(name));
    let secure = request.is_secure();
    let negotiated = localization.negotiator().negotiate(
        Some(request.path()),
        cookie_value.as_deref(),
        request.header("accept-language"),
    );
    let locale = negotiated.locale.clone();
    request
        .extensions_mut()
        .insert(CurrentLocale(locale.clone()));

    let mut response = next.run(request).await;
    // Merge into a Vary the handler already set instead of
    // replacing it: dropping the handler's entries would let a
    // cache serve one variant for another.
    let vary = match response
        .headers()
        .get("vary")
        .and_then(|value| value.to_str().ok())
    {
        Some(existing) if !existing.is_empty() => {
            let mut parts: Vec<&str> = existing.split(',').map(str::trim).collect();
            for needed in ["Accept-Language", "Cookie"] {
                if !parts.iter().any(|part| part.eq_ignore_ascii_case(needed)) {
                    parts.push(needed);
                }
            }
            parts.join(", ")
        }
        _ => "Accept-Language, Cookie".to_owned(),
    };
    response = response
        .with_header("content-language", locale.as_str())
        .with_header("vary", vary);
    // Remember an explicitly visited locale. Only the allowlisted
    // tag is written, with a year of life, `SameSite=Lax`, and no
    // `HttpOnly` claim this package cannot keep across setups:
    // the value is a language tag, not a credential.
    if negotiated.source == LocaleSource::Path {
        if let Some(name) = localization.cookie_name() {
            response = response.with_header(
                "set-cookie",
                format!(
                    "{name}={}; Path=/; Max-Age=31536000; SameSite=Lax{}",
                    locale.as_str(),
                    if secure { "; Secure" } else { "" }
                ),
            );
        }
    }
    Ok(response)
}
