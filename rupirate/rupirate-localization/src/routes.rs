//! Localized URLs: prefixing a path with its locale, switching
//! locale, and the `hreflang` alternates for a page.

use crate::error::{LocalizationError, LocalizationResult};
use crate::locale::{validate_supported, Locale};
use crate::negotiator::LocaleNegotiator;

/// One `hreflang` alternate for a page: render it as
/// `<link rel="alternate" hreflang="fr" href="...">`, or hand it
/// to the framework head builder's `alternate` method.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Alternate {
    /// The `hreflang` value: a locale tag, or `x-default`.
    pub hreflang: String,
    /// The absolute URL of the page in that locale.
    pub href: String,
}

/// Localized URL generation against a supported allowlist:
/// `/fr/posts` is the
/// French posts page, and switching locale swaps the segment.
///
/// Paths are validated before a segment is added. An absolute
/// URL, a protocol-relative `//host` path, backslashes, control
/// characters, and `..` segments (plain or percent-encoded) are
/// refused, so a localized redirect target can never leave the
/// site or climb out of its root. Locales are validated against
/// the allowlist, so a URL is never minted for a locale the
/// application does not serve.
#[derive(Debug, Clone)]
pub struct LocalizedRoutes {
    negotiator: LocaleNegotiator,
    hide_default_locale: bool,
}

impl LocalizedRoutes {
    /// Routes for `supported` locales with `default` as the
    /// default. The default locale is prefixed like any other
    /// unless [`LocalizedRoutes::hide_default_locale`] is set.
    pub fn new(supported: Vec<Locale>, default: Locale) -> LocalizationResult<Self> {
        let supported = validate_supported(supported, &default)?;
        Ok(Self {
            negotiator: LocaleNegotiator::new(supported, default)?,
            hide_default_locale: false,
        })
    }

    /// Build from a negotiator, so routing and negotiation share
    /// one allowlist.
    pub fn from_negotiator(negotiator: LocaleNegotiator) -> Self {
        Self {
            negotiator,
            hide_default_locale: false,
        }
    }

    /// Serve the default locale without a prefix: `/posts` is the
    /// default language and `/fr/posts` is French. Switching to
    /// the default removes the segment.
    pub fn hide_default_locale(mut self, hide: bool) -> Self {
        self.hide_default_locale = hide;
        self
    }

    /// The supported locales, in configured order.
    pub fn supported(&self) -> &[Locale] {
        self.negotiator.supported()
    }

    /// The default locale.
    pub fn default_locale(&self) -> &Locale {
        self.negotiator.default_locale()
    }

    /// The locale a path names and the path without its segment.
    /// `None` when the first segment is not a supported locale.
    pub fn strip_locale(&self, path: &str) -> Option<(Locale, String)> {
        self.negotiator.from_path(path)
    }

    /// Prefix a path with a locale: `localize_path("/posts", fr)`
    /// is `/fr/posts`. A path that already carries a supported
    /// locale segment has it replaced, so localizing twice never
    /// stacks segments. Query and fragment ride along unchanged.
    ///
    /// The locale must be supported. With
    /// [`LocalizedRoutes::hide_default_locale`], the default
    /// locale adds no segment.
    pub fn localize_path(&self, path: &str, locale: &Locale) -> LocalizationResult<String> {
        if !self.negotiator.is_supported(locale) {
            return Err(LocalizationError::UnsupportedLocale {
                value: locale.as_str().to_owned(),
            });
        }
        let (path, suffix) = split_suffix(path);
        validate_path(path)?;
        // The suffix rides verbatim into links and redirect
        // targets, so it gets the same control-character refusal
        // as the path: a newline here is a header injection.
        if suffix
            .chars()
            .any(|c| c.is_control() || c == ' ' || c == '\\')
        {
            return Err(LocalizationError::InvalidPath);
        }
        let bare = match self.negotiator.from_path(path) {
            Some((_, rest)) => rest,
            None => path.to_owned(),
        };
        let localized = if self.hide_default_locale && locale == self.default_locale() {
            bare
        } else if bare == "/" {
            format!("/{locale}")
        } else {
            format!("/{locale}{bare}")
        };
        Ok(format!("{localized}{suffix}"))
    }

    /// The same page in another locale: `switch_locale("/en/posts",
    /// fr)` is `/fr/posts`, and `switch_locale("/posts", fr)` is
    /// `/fr/posts`. This is the language-switcher link, and the
    /// only redirect target a locale switch should ever produce:
    /// an internal path, rebuilt from validated parts.
    pub fn switch_locale(&self, path: &str, locale: &Locale) -> LocalizationResult<String> {
        self.localize_path(path, locale)
    }

    /// Every alternate for a page, one per supported locale plus
    /// `x-default` pointing at the default locale's URL, ready
    /// for `hreflang` link tags.
    ///
    /// `base_url` is the site origin, such as
    /// `https://example.com`. It must be an `http` or `https`
    /// origin with no credentials, query, or fragment; anything
    /// else is refused rather than baked into every alternate.
    pub fn alternates(&self, path: &str, base_url: &str) -> LocalizationResult<Vec<Alternate>> {
        let base = validate_base_url(base_url)?;
        let mut alternates = Vec::with_capacity(self.supported().len() + 1);
        for locale in self.supported() {
            alternates.push(Alternate {
                hreflang: locale.as_str().to_owned(),
                href: format!("{base}{}", self.localize_path(path, locale)?),
            });
        }
        alternates.push(Alternate {
            hreflang: "x-default".to_owned(),
            href: format!("{base}{}", self.localize_path(path, self.default_locale())?),
        });
        Ok(alternates)
    }
}

/// Split a path into its path part and its `?query` / `#fragment`
/// suffix. The suffix is carried verbatim; it is never parsed
/// into the segment logic.
fn split_suffix(path: &str) -> (&str, &str) {
    let cut = path.find(['?', '#']).unwrap_or(path.len());
    path.split_at(cut)
}

/// A localizable path: starts with `/`, is not protocol-relative,
/// and carries no backslash, control character, or `..` segment
/// in plain or percent-encoded form.
fn validate_path(path: &str) -> LocalizationResult<()> {
    let invalid = || LocalizationError::InvalidPath;
    if path.is_empty() || !path.starts_with('/') || path.starts_with("//") {
        return Err(invalid());
    }
    if path
        .chars()
        .any(|c| c.is_control() || c == '\\' || c == ' ')
    {
        return Err(invalid());
    }
    for segment in path.split('/') {
        if segment == ".." || segment == "." {
            return Err(invalid());
        }
        // Percent-encoded dots and slashes: `%2e%2e`, `%2e.`,
        // `.%2e`, and a segment that decodes to contain `/` or
        // `\` must not slip a traversal past the plain check.
        let decoded = percent_decode(segment);
        if decoded == ".." || decoded == "." || decoded.contains('/') || decoded.contains('\\') {
            return Err(invalid());
        }
    }
    Ok(())
}

/// Decode `%XX` escapes for validation only. Invalid escapes stay
/// literal; the original path is what gets localized.
fn percent_decode(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && bytes[index + 1].is_ascii_hexdigit()
            && bytes[index + 2].is_ascii_hexdigit()
        {
            let hex = &segment[index + 1..index + 3];
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                decoded.push(value);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// Host[:port] validation for a base URL: a DNS name or bracketed
/// IPv6 literal, with a numeric port in range. Quotes, angles, and
/// other attribute-breakout characters never reach an href.
fn valid_host_port(host: &str) -> bool {
    let (name, port) = if let Some(rest) = host.strip_prefix('[') {
        match rest.split_once(']') {
            Some((name, "")) => (name, None),
            Some((name, rest)) => match rest.strip_prefix(':') {
                Some(port) => (name, Some(port)),
                None => return false,
            },
            None => return false,
        }
    } else {
        match host.rsplit_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (host, None),
        }
    };
    if let Some(port) = port {
        if port.is_empty()
            || !port.bytes().all(|b| b.is_ascii_digit())
            || port.parse::<u32>().map_or(true, |p| p == 0 || p > 65_535)
        {
            return false;
        }
    }
    if host.starts_with('[') {
        return name.parse::<std::net::Ipv6Addr>().is_ok();
    }
    !name.is_empty()
        && name.len() <= 253
        && !name.starts_with(['.', '-'])
        && !name.ends_with(['.', '-'])
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// An origin such as `https://example.com` or
/// `https://example.com:8443`, returned without a trailing slash.
/// A path prefix is allowed (`https://example.com/app`) and kept.
fn validate_base_url(base_url: &str) -> LocalizationResult<String> {
    let invalid = || LocalizationError::InvalidBaseUrl;
    let rest = base_url
        .strip_prefix("https://")
        .or_else(|| base_url.strip_prefix("http://"))
        .ok_or_else(invalid)?;
    if rest.is_empty()
        || rest.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(
                    c,
                    '\\' | '"' | '\'' | '<' | '>' | '`' | '^' | '{' | '}' | '|'
                )
        })
        || rest.contains(['?', '#', '@'])
    {
        return Err(invalid());
    }
    let (host, path) = match rest.split_once('/') {
        Some((host, path)) => (host, format!("/{path}")),
        None => (rest, String::new()),
    };
    if host.is_empty() || !valid_host_port(host) {
        return Err(invalid());
    }
    // A path prefix gets the same traversal check as a page path.
    let path = path.trim_end_matches('/');
    if !path.is_empty() {
        validate_path(path).map_err(|_| invalid())?;
    }
    let scheme = if base_url.starts_with("https://") {
        "https"
    } else {
        "http"
    };
    Ok(format!("{scheme}://{host}{path}"))
}
