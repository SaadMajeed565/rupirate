//! [`Locale`], the validated locale tag every other type is keyed
//! by, and [`FallbackChain`], the order locales are tried in when a
//! translation is missing.

use std::fmt;

use crate::error::{truncate, LocalizationError, LocalizationResult};

/// Longest locale tag accepted, in bytes. A real tag such as
/// `zh-Hant-TW` is far shorter; the cap keeps a hostile header
/// value from becoming a stored key.
pub const MAX_LOCALE_BYTES: usize = 35;

/// The most fallback locales one chain may carry, before parent
/// expansion. A chain longer than this is a configuration mistake,
/// and bounding it bounds the lookups one read can do.
pub const MAX_FALLBACK_LOCALES: usize = 10;

/// A validated, normalized locale tag: a language, an optional
/// script, an optional region, and optional variants, such as
/// `en`, `pt-BR`, `zh-Hant-TW`, or `de-DE-1996`.
///
/// This is the one locale type for the whole package: negotiation,
/// catalogs, localized URLs, and (with the `translatable` feature)
/// per-locale model attributes all key by it, so the locale a
/// request negotiates reads model fields directly.
///
/// Parsing accepts `-` or `_` separators and any letter case, and
/// normalizes to BCP 47 casing: language lowercase, script title
/// case, region uppercase, variants lowercase. `PT_br` and `pt-BR`
/// are the same locale and compare equal. Subtags must arrive in
/// BCP 47 order (language, script, region, variants); extensions
/// and private use (`en-US-u-ca-buddhist`, `en-x-private`) are
/// refused: this package carries application locales, not
/// extensions.
///
/// Validation is strict because a locale becomes a URL segment, a
/// cookie value, a catalog key, and a JSON key and path segment.
/// Anything with a slash, a dot, whitespace, quotes, or an
/// over-long part is refused, so a locale can never carry a path
/// traversal or break out of its segment or query.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(transparent)]
pub struct Locale(String);

impl Locale {
    /// Parse and normalize a locale tag.
    ///
    /// # Errors
    ///
    /// Fails with [`InvalidLocale`](LocalizationError::InvalidLocale)
    /// when the tag is empty, over [`MAX_LOCALE_BYTES`], or not in
    /// the accepted shape.
    pub fn parse(value: &str) -> LocalizationResult<Self> {
        let invalid = || LocalizationError::InvalidLocale {
            value: truncate(value),
        };
        if value.is_empty() || value.len() > MAX_LOCALE_BYTES {
            return Err(invalid());
        }
        let parts: Vec<&str> = value.split(['-', '_']).collect();
        if parts.iter().any(|part| part.is_empty()) {
            return Err(invalid());
        }
        let language = parts[0];
        if !(2..=3).contains(&language.len()) || !language.bytes().all(|b| b.is_ascii_alphabetic())
        {
            return Err(invalid());
        }
        let mut normalized = language.to_ascii_lowercase();
        // Subtags in BCP 47 order: an optional script, then an
        // optional region, then any number of variants. Once a
        // later kind appears, an earlier kind can no longer follow,
        // so `zh-TW-Hant` (region before script) is refused.
        let mut seen_script = false;
        let mut seen_region = false;
        let mut variants: Vec<String> = Vec::new();
        for part in &parts[1..] {
            if part.len() == 4
                && part.bytes().all(|b| b.is_ascii_alphabetic())
                && !seen_script
                && !seen_region
                && variants.is_empty()
            {
                // Script: four letters, title case, before region.
                seen_script = true;
                let lower = part.to_ascii_lowercase();
                let mut chars = lower.chars();
                let first = chars.next().unwrap().to_ascii_uppercase();
                normalized.push('-');
                normalized.push(first);
                normalized.push_str(chars.as_str());
            } else if ((part.len() == 2 && part.bytes().all(|b| b.is_ascii_alphabetic()))
                || (part.len() == 3 && part.bytes().all(|b| b.is_ascii_digit())))
                && !seen_region
                && variants.is_empty()
            {
                // Region: two letters or three digits, uppercase.
                seen_region = true;
                normalized.push('-');
                normalized.push_str(&part.to_ascii_uppercase());
            } else if is_variant(part) {
                // Variant: 5-8 alphanumeric, or 4 starting with a
                // digit (`1996`, `1901`), lowercase. A repeated
                // variant is not a well-formed tag.
                let variant = part.to_ascii_lowercase();
                if variants.contains(&variant) {
                    return Err(invalid());
                }
                normalized.push('-');
                normalized.push_str(&variant);
                variants.push(variant);
            } else {
                return Err(invalid());
            }
        }
        Ok(Self(normalized))
    }

    /// The normalized tag, such as `pt-BR`. This is the form used
    /// in URLs, cookies, `Content-Language`, `hreflang`, and JSON
    /// keys.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The language subtag, such as `pt`.
    pub fn language(&self) -> &str {
        self.0.split('-').next().unwrap_or(&self.0)
    }

    /// The region subtag, such as `BR`, when present. Variants may
    /// follow it: `de-DE-1996` has region `DE`.
    pub fn region(&self) -> Option<&str> {
        self.0.split('-').skip(1).find(|part| {
            (part.len() == 2 && part.bytes().all(|b| b.is_ascii_alphabetic()))
                || (part.len() == 3 && part.bytes().all(|b| b.is_ascii_digit()))
        })
    }

    /// The parent locale with the last subtag dropped:
    /// `zh-Hant-TW` to `zh-Hant`, `de-DE-1996` to `de-DE`.
    /// `None` for a bare language. This is structural only;
    /// fallback walks [`ancestors`](Self::ancestors), which is
    /// script-aware for Chinese.
    pub fn parent(&self) -> Option<Self> {
        self.0
            .rsplit_once('-')
            .map(|(parent, _)| Self(parent.to_owned()))
    }

    /// The script subtag, such as `Hant`, when present.
    pub(crate) fn script(&self) -> Option<&str> {
        self.0
            .split('-')
            .nth(1)
            .filter(|part| part.len() == 4 && part.bytes().all(|b| b.is_ascii_alphabetic()))
    }

    /// Whether this is Traditional Chinese: an explicit `Hant`
    /// script, or a region that writes Traditional (`TW`, `HK`,
    /// `MO`) with no script named.
    pub(crate) fn is_traditional_chinese(&self) -> bool {
        self.language() == "zh"
            && (self.script() == Some("Hant")
                || (self.script().is_none() && matches!(self.region(), Some("TW" | "HK" | "MO"))))
    }

    /// The next fallback locale, script-aware for Chinese:
    /// `zh-TW`/`zh-HK`/`zh-MO` fall back to `zh-Hant`, and
    /// `zh-Hant` has no parent, because bare `zh` is Simplified
    /// Chinese. `zh-Hans-CN` falls back to `zh-Hans`, then `zh`.
    /// Every other locale drops its last subtag.
    pub(crate) fn fallback_parent(&self) -> Option<Self> {
        if self.language() == "zh" {
            if self.as_str() == "zh-Hant" {
                return None;
            }
            if self.script().is_none() && matches!(self.region(), Some("TW" | "HK" | "MO")) {
                return Some(Self("zh-Hant".to_owned()));
            }
        }
        self.parent()
    }

    /// This locale and each fallback parent, most specific
    /// first: `zh-Hant-TW`, `zh-Hant` (never bare `zh`, which is
    /// Simplified); `zh-TW`, `zh-Hant`; `pt-BR`, `pt`.
    pub fn ancestors(&self) -> Vec<Self> {
        let mut chain = vec![self.clone()];
        let mut current = self.clone();
        while let Some(parent) = current.fallback_parent() {
            chain.push(parent.clone());
            current = parent;
        }
        chain
    }

    /// Whether this locale is written right to left, by language:
    /// Arabic, Hebrew, Persian, Urdu, Pashto, Sindhi, Uyghur,
    /// Yiddish, and their close relatives.
    pub fn is_rtl(&self) -> bool {
        matches!(
            self.language(),
            "ar" | "he" | "fa" | "ur" | "ps" | "sd" | "ug" | "yi" | "dv" | "ks" | "ckb"
        )
    }

    /// The `dir` attribute value for this locale: `rtl` or `ltr`.
    pub fn direction(&self) -> &'static str {
        if self.is_rtl() {
            "rtl"
        } else {
            "ltr"
        }
    }
}

/// A BCP 47 variant subtag: 5-8 alphanumeric characters, or 4
/// starting with a digit. A 4-letter subtag is a script, never a
/// variant, which is what keeps `en-US-Latn` refused.
fn is_variant(part: &str) -> bool {
    part.bytes().all(|b| b.is_ascii_alphanumeric())
        && ((5..=8).contains(&part.len())
            || (part.len() == 4 && part.bytes().next().is_some_and(|b| b.is_ascii_digit())))
}

impl fmt::Display for Locale {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::str::FromStr for Locale {
    type Err = LocalizationError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value)
    }
}

impl<'de> serde::Deserialize<'de> for Locale {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// The locales tried, in order, when a translation is missing.
///
/// A read for `pt-BR` with a chain of `en` tries `pt-BR`, then its
/// parent `pt`, then `en` (and `en`'s parents, if it had any). The
/// chain is the application's fallback policy in one value: the
/// message [`Translator`](crate::Translator) resolves catalogs
/// through it, and a translatable model's options declare theirs
/// with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackChain {
    fallbacks: Vec<Locale>,
    enabled: bool,
}

impl Default for FallbackChain {
    fn default() -> Self {
        Self {
            fallbacks: Vec::new(),
            enabled: true,
        }
    }
}

impl FallbackChain {
    /// A chain with no fallback locales. Parent expansion still
    /// applies: `pt-BR` falls back to `pt`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A chain falling back to one locale, usually the application's
    /// default language.
    ///
    /// # Errors
    ///
    /// Fails when `locale` is not a valid locale.
    pub fn to(locale: &str) -> LocalizationResult<Self> {
        Self::new().with_fallback(locale)
    }

    /// A chain falling back to an already-parsed locale.
    pub(crate) fn to_locale(locale: Locale) -> Self {
        Self {
            fallbacks: vec![locale],
            enabled: true,
        }
    }

    /// Append a fallback locale. Duplicates (after normalization)
    /// are ignored, so building a chain from overlapping config
    /// values is safe.
    ///
    /// # Errors
    ///
    /// Fails when `locale` is invalid, or when the chain already
    /// holds [`MAX_FALLBACK_LOCALES`] locales.
    pub fn with_fallback(mut self, locale: &str) -> LocalizationResult<Self> {
        let locale = Locale::parse(locale)?;
        if !self.fallbacks.contains(&locale) {
            if self.fallbacks.len() >= MAX_FALLBACK_LOCALES {
                return Err(LocalizationError::InvalidConfiguration(format!(
                    "a fallback chain holds at most {MAX_FALLBACK_LOCALES} locales"
                )));
            }
            self.fallbacks.push(locale);
        }
        Ok(self)
    }

    /// Append several fallback locales, in order.
    ///
    /// # Errors
    ///
    /// Fails on the first invalid locale or when the chain is full.
    /// Nothing is appended on failure: the whole list validates
    /// before the chain changes.
    pub fn with_fallbacks<'a>(
        self,
        locales: impl IntoIterator<Item = &'a str>,
    ) -> LocalizationResult<Self> {
        let parsed: Vec<Locale> = locales
            .into_iter()
            .map(Locale::parse)
            .collect::<LocalizationResult<_>>()?;
        // Apply to a copy so a failure midway (the chain filling
        // up) leaves the caller's chain untouched.
        let mut next = self.clone();
        for locale in parsed {
            next = next.with_fallback(locale.as_str())?;
        }
        Ok(next)
    }

    /// Turn fallback off: a read tries the exact locale only, not
    /// even its parent. Upstream's `useFallback(false)`.
    #[must_use]
    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }

    /// Whether fallback (parents and chain) applies to reads.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// The declared fallback locales, before parent expansion.
    #[must_use]
    pub fn fallbacks(&self) -> &[Locale] {
        &self.fallbacks
    }

    /// The full ordered list a read for `requested` tries: the
    /// locale, its parents, then each fallback and its parents,
    /// deduplicated, most specific first. With fallback disabled,
    /// the list is the requested locale alone.
    #[must_use]
    pub fn resolve(&self, requested: &Locale) -> Vec<Locale> {
        if !self.enabled {
            return vec![requested.clone()];
        }
        let mut resolved: Vec<Locale> = Vec::new();
        for locale in std::iter::once(requested).chain(self.fallbacks.iter()) {
            for ancestor in locale.ancestors() {
                if !resolved.contains(&ancestor) {
                    resolved.push(ancestor);
                }
            }
        }
        resolved
    }
}

/// Parse a comma-separated locale list from configuration, such as
/// `en,fr,pt-BR`. Duplicates collapse, keeping first occurrence
/// order. An empty list or a bad tag is a configuration error,
/// caught at startup.
pub(crate) fn parse_locale_list(value: &str) -> LocalizationResult<Vec<Locale>> {
    let mut locales: Vec<Locale> = Vec::new();
    for part in value.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let locale = Locale::parse(part).map_err(|_| {
            LocalizationError::InvalidConfiguration(format!(
                "`{}` is not a valid locale tag",
                truncate(part)
            ))
        })?;
        if !locales.contains(&locale) {
            locales.push(locale);
        }
    }
    if locales.is_empty() {
        return Err(LocalizationError::InvalidConfiguration(
            "the supported locale list is empty".to_owned(),
        ));
    }
    Ok(locales)
}

/// Validate a supported list and its default: non-empty, and the
/// default is one of the supported locales. Returns the
/// deduplicated list.
pub(crate) fn validate_supported(
    supported: Vec<Locale>,
    default: &Locale,
) -> LocalizationResult<Vec<Locale>> {
    let mut deduped: Vec<Locale> = Vec::new();
    for locale in supported {
        if !deduped.contains(&locale) {
            deduped.push(locale);
        }
    }
    if deduped.is_empty() {
        return Err(LocalizationError::InvalidConfiguration(
            "the supported locale list is empty".to_owned(),
        ));
    }
    if !deduped.contains(default) {
        return Err(LocalizationError::InvalidConfiguration(format!(
            "the default locale `{default}` is not in the supported list"
        )));
    }
    Ok(deduped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_follows_bcp47_casing() {
        assert_eq!(Locale::parse("EN").unwrap().as_str(), "en");
        assert_eq!(Locale::parse("pt_br").unwrap().as_str(), "pt-BR");
        assert_eq!(Locale::parse("ZH-hant-tw").unwrap().as_str(), "zh-Hant-TW");
        assert_eq!(Locale::parse("es-419").unwrap().as_str(), "es-419");
        // A variant subtag, as stored model translations may carry.
        assert_eq!(Locale::parse("de-DE-1996").unwrap().as_str(), "de-DE-1996");
        assert_eq!(
            Locale::parse("sl-ROZAJ-biske").unwrap().as_str(),
            "sl-rozaj-biske"
        );
    }

    #[test]
    fn parents_strip_one_subtag_at_a_time() {
        let locale = Locale::parse("zh-Hant-TW").unwrap();
        assert_eq!(locale.language(), "zh");
        assert_eq!(locale.parent().unwrap().as_str(), "zh-Hant");
        assert_eq!(
            locale
                .ancestors()
                .iter()
                .map(|l| l.as_str().to_owned())
                .collect::<Vec<_>>(),
            vec!["zh-Hant-TW", "zh-Hant"]
        );
        assert!(Locale::parse("en").unwrap().parent().is_none());
        // Region is found even when a variant follows it, and the
        // parent of a variant tag is the region tag.
        let variant = Locale::parse("de-DE-1996").unwrap();
        assert_eq!(variant.region(), Some("DE"));
        assert_eq!(variant.parent().unwrap().as_str(), "de-DE");
    }

    #[test]
    fn traditional_chinese_never_falls_back_to_simplified() {
        let chain = |tag: &str| {
            Locale::parse(tag)
                .unwrap()
                .ancestors()
                .iter()
                .map(|l| l.as_str().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(chain("zh-TW"), vec!["zh-TW", "zh-Hant"]);
        assert_eq!(chain("zh-HK"), vec!["zh-HK", "zh-Hant"]);
        assert_eq!(chain("zh-MO"), vec!["zh-MO", "zh-Hant"]);
        assert_eq!(chain("zh-Hant"), vec!["zh-Hant"]);
        assert_eq!(chain("zh-Hans-CN"), vec!["zh-Hans-CN", "zh-Hans", "zh"]);
        assert_eq!(chain("zh-CN"), vec!["zh-CN", "zh"]);
        // A configured fallback still applies after the script chain.
        let resolved: Vec<String> = FallbackChain::to("en")
            .unwrap()
            .resolve(&Locale::parse("zh-TW").unwrap())
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(resolved, vec!["zh-TW", "zh-Hant", "en"]);
    }

    #[test]
    fn hostile_locales_are_refused() {
        for raw in [
            "",
            "e",
            "english",
            "en->title",
            "en.title",
            "en/title",
            "en title",
            "en' OR '1'='1",
            "en\"",
            "*",
            "en-*",
            "en-x-private",
            "en-US-u-ca-buddhist",
            "-en",
            "en-",
            "en--US",
            "123",
            "en-ü",
            // Out of BCP 47 order or not a real subtag kind: the
            // permissive grammar this replaces accepted these.
            "zh-TW-Hant",
            "en-US-Latn",
            "en-12",
            "en-foo",
            "de-DE-1996-1996",
        ] {
            assert!(Locale::parse(raw).is_err(), "{raw:?} must be refused");
        }
        assert!(Locale::parse(&"a".repeat(36)).is_err());
    }

    #[test]
    fn chain_resolves_parents_then_fallbacks_without_duplicates() {
        let chain = FallbackChain::to("en").unwrap();
        let resolved: Vec<String> = chain
            .resolve(&Locale::parse("pt-BR").unwrap())
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(resolved, vec!["pt-BR", "pt", "en"]);

        // Requesting the fallback itself does not duplicate it.
        let resolved: Vec<String> = chain
            .resolve(&Locale::parse("en-US").unwrap())
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(resolved, vec!["en-US", "en"]);

        let disabled = FallbackChain::to("en").unwrap().disabled();
        assert_eq!(disabled.resolve(&Locale::parse("pt-BR").unwrap()).len(), 1);
    }
}
