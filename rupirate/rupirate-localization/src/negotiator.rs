//! Choosing the current locale from the request: URL segment,
//! cookie, `Accept-Language`, in that order, always against the
//! supported allowlist.

use crate::error::LocalizationResult;
use crate::locale::{validate_supported, Locale};

/// Longest `Accept-Language` value parsed, in bytes. Anything
/// longer is ignored whole rather than parsed in part: a header
/// that large is not a browser.
pub const MAX_ACCEPT_LANGUAGE_BYTES: usize = 2_048;

/// Most language ranges read from one header.
pub const MAX_LANGUAGE_RANGES: usize = 32;

/// Where a negotiated locale came from, for logging and for
/// deciding whether to set the cookie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocaleSource {
    /// The first URL path segment named a supported locale.
    Path,
    /// The locale cookie named a supported locale.
    Cookie,
    /// The `Accept-Language` header matched a supported locale.
    AcceptLanguage,
    /// Nothing matched; the default locale answered.
    Default,
}

/// The result of negotiation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Negotiated {
    /// The chosen locale. Always a supported locale.
    pub locale: Locale,
    /// Where it came from.
    pub source: LocaleSource,
}

/// Locale negotiation against a supported allowlist.
///
/// Every input is untrusted. A path segment, cookie value, or
/// header entry only ever selects a locale already in the
/// supported list; it can never introduce one. A cookie carrying
/// `../../etc` or an unsupported `xx` is ignored, not honored
/// and not an error, and the next source decides.
#[derive(Debug, Clone)]
pub struct LocaleNegotiator {
    supported: Vec<Locale>,
    default: Locale,
}

impl LocaleNegotiator {
    /// A negotiator for `supported` locales with `default` as the
    /// last resort. The default must be supported.
    pub fn new(supported: Vec<Locale>, default: Locale) -> LocalizationResult<Self> {
        let supported = validate_supported(supported, &default)?;
        Ok(Self { supported, default })
    }

    /// The supported locales, in configured order.
    pub fn supported(&self) -> &[Locale] {
        &self.supported
    }

    /// The default locale.
    pub fn default_locale(&self) -> &Locale {
        &self.default
    }

    /// Whether a locale is supported, exactly as tagged.
    pub fn is_supported(&self, locale: &Locale) -> bool {
        self.supported.contains(locale)
    }

    /// Match a requested tag to a supported locale: exact tag
    /// first, then its parents (`fr-CA` to `fr`), then any
    /// supported locale with the same language (`fr-CA` to
    /// `fr-FR` when that is what is served).
    pub fn match_supported(&self, requested: &Locale) -> Option<Locale> {
        for candidate in requested.ancestors() {
            if let Some(found) = self.supported.iter().find(|s| *s == &candidate) {
                return Some(found.clone());
            }
        }
        self.supported
            .iter()
            .find(|s| {
                s.language() == requested.language()
                    // Traditional Chinese never matches Simplified
                    // (`zh`/`zh-Hans`), and the reverse holds too.
                    && s.is_traditional_chinese() == requested.is_traditional_chinese()
            })
            .cloned()
    }

    /// The locale a path names, when its first segment is exactly
    /// a supported tag, with the rest of the path. `/fr/posts`
    /// gives `fr` and `/posts`; `/fr` gives `fr` and `/`.
    /// Matching is exact after normalization, never by language:
    /// `/fr-CA/posts` does not silently serve `fr` content under
    /// a URL the application never minted.
    pub fn from_path(&self, path: &str) -> Option<(Locale, String)> {
        let rest = path.strip_prefix('/')?;
        let (segment, tail) = match rest.split_once('/') {
            Some((segment, tail)) => (segment, format!("/{tail}")),
            None => (rest, "/".to_owned()),
        };
        if segment.is_empty() {
            return None;
        }
        let locale = Locale::parse(segment).ok()?;
        let supported = self.supported.iter().find(|s| *s == &locale)?;
        Some((supported.clone(), tail))
    }

    /// The locale a cookie value names, when it is exactly a
    /// supported tag. Anything else is ignored.
    pub fn from_cookie(&self, value: Option<&str>) -> Option<Locale> {
        let locale = Locale::parse(value?.trim()).ok()?;
        self.supported.iter().find(|s| *s == &locale).cloned()
    }

    /// The best supported locale for an `Accept-Language` header.
    ///
    /// Ranges are read in quality order (`q` values, default 1);
    /// a range with `q=0` is a refusal and is never chosen, and
    /// `*` accepts the default unless the default was refused.
    /// Malformed entries are skipped, not fatal. The header is
    /// bounded: over [`MAX_ACCEPT_LANGUAGE_BYTES`] bytes it is
    /// ignored, and at most [`MAX_LANGUAGE_RANGES`] ranges read.
    pub fn from_accept_language(&self, header: Option<&str>) -> Option<Locale> {
        let header = header?;
        if header.len() > MAX_ACCEPT_LANGUAGE_BYTES {
            return None;
        }
        let mut ranges: Vec<(f32, usize, String)> = Vec::new();
        for (index, entry) in header.split(',').take(MAX_LANGUAGE_RANGES).enumerate() {
            let entry = entry.trim();
            if entry.is_empty() {
                continue;
            }
            let mut parts = entry.split(';');
            let tag = parts.next().unwrap_or("").trim();
            let mut quality = 1.0f32;
            let mut malformed = false;
            for param in parts {
                let param = param.trim();
                if let Some(value) = param.strip_prefix("q=") {
                    match value.parse::<f32>() {
                        Ok(parsed) if parsed.is_finite() => {
                            quality = parsed.clamp(0.0, 1.0);
                        }
                        _ => malformed = true,
                    }
                }
            }
            if malformed || tag.is_empty() {
                continue;
            }
            ranges.push((quality, index, tag.to_owned()));
        }
        // Highest quality first; header order breaks ties.
        ranges.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.1.cmp(&b.1))
        });

        let refused: Vec<String> = ranges
            .iter()
            .filter(|(quality, _, _)| *quality == 0.0)
            .map(|(_, _, tag)| tag.to_ascii_lowercase())
            .collect();
        let is_refused = |locale: &Locale| {
            refused.iter().any(|tag| {
                tag == "*"
                    || Locale::parse(tag).is_ok_and(|refused_locale| {
                        refused_locale == *locale
                            || refused_locale.language() == locale.language()
                                && refused_locale.parent().is_none()
                    })
            })
        };

        for (quality, _, tag) in &ranges {
            if *quality == 0.0 {
                continue;
            }
            if tag == "*" {
                if !is_refused(&self.default) {
                    return Some(self.default.clone());
                }
                if let Some(locale) = self.supported.iter().find(|s| !is_refused(s)) {
                    return Some(locale.clone());
                }
                continue;
            }
            if let Ok(requested) = Locale::parse(tag) {
                if let Some(matched) = self.match_supported(&requested) {
                    if !is_refused(&matched) {
                        return Some(matched);
                    }
                }
            }
        }
        None
    }

    /// Negotiate from every source, in priority order: path
    /// segment, cookie, `Accept-Language`, default. Pass `None`
    /// for a source the request does not carry.
    pub fn negotiate(
        &self,
        path: Option<&str>,
        cookie: Option<&str>,
        accept_language: Option<&str>,
    ) -> Negotiated {
        if let Some((locale, _)) = path.and_then(|path| self.from_path(path)) {
            return Negotiated {
                locale,
                source: LocaleSource::Path,
            };
        }
        if let Some(locale) = self.from_cookie(cookie) {
            return Negotiated {
                locale,
                source: LocaleSource::Cookie,
            };
        }
        if let Some(locale) = self.from_accept_language(accept_language) {
            return Negotiated {
                locale,
                source: LocaleSource::AcceptLanguage,
            };
        }
        Negotiated {
            locale: self.default.clone(),
            source: LocaleSource::Default,
        }
    }
}
