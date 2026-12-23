//! Turning source text into a slug: the pure, database-free part.

use laravel::str::Str;

/// The default maximum slug length.
pub const DEFAULT_MAX_LENGTH: usize = 250;

/// Turns text into a URL slug.
///
/// A `Slugifier` is the text half of the package: it lowercases,
/// transliterates accents to ASCII (unless you turn that off), drops
/// punctuation, joins words with the separator, and caps the length.
/// It knows nothing about models or uniqueness; [`Slugs`](crate::Slugs)
/// and [`SlugOptions`](crate::SlugOptions) build on it.
///
/// The slug itself comes from the framework's `Str::slug_with`, so a
/// slug here reads the same as a slug anywhere else in Laravel Rust.
/// Transliteration uses the framework's `Str::ascii` first, because
/// the framework slug keeps accents (`café` stays `café`) while
/// a slug is expected to transliterate (`cafe`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slugifier {
    separator: String,
    max_length: usize,
    transliterate: bool,
}

impl Default for Slugifier {
    fn default() -> Self {
        Self {
            separator: "-".to_owned(),
            max_length: DEFAULT_MAX_LENGTH,
            transliterate: true,
        }
    }
}

impl Slugifier {
    /// A slugifier with the defaults: `-` separator, 250 characters,
    /// transliteration on.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Join words with `separator` instead of `-`. The separator must
    /// be one of `-`, `_`, or `.`; anything else is rejected when a
    /// slug is generated, because a separator such as `/` or a space
    /// would break the URL the slug lives in.
    #[must_use]
    pub fn with_separator(mut self, separator: impl Into<String>) -> Self {
        self.separator = separator.into();
        self
    }

    /// Cap slugs at `max_length` characters. A longer slug is cut at
    /// a separator boundary when one is near the end, so words are
    /// not sliced in half. `0` means the default cap, never an
    /// unlimited slug.
    #[must_use]
    pub fn with_max_length(mut self, max_length: usize) -> Self {
        self.max_length = if max_length == 0 {
            DEFAULT_MAX_LENGTH
        } else {
            max_length
        };
        self
    }

    /// Keep accents and other non-ASCII letters instead of
    /// transliterating them (`café` stays `café`). The framework slug
    /// keeps letters and digits as they are, so the result is still a
    /// valid slug, just not an ASCII one.
    #[must_use]
    pub fn without_transliteration(mut self) -> Self {
        self.transliterate = false;
        self
    }

    /// The separator words are joined with.
    #[must_use]
    pub fn separator(&self) -> &str {
        &self.separator
    }

    /// The maximum slug length in characters.
    #[must_use]
    pub fn max_length(&self) -> usize {
        self.max_length
    }

    /// Whether accents are transliterated to ASCII.
    #[must_use]
    pub fn transliterates(&self) -> bool {
        self.transliterate
    }

    /// Check the configuration, so a bad separator fails loudly
    /// instead of producing broken URLs.
    ///
    /// # Errors
    ///
    /// Fails when the separator is not `-`, `_`, or `.`.
    pub fn validate(&self) -> laravel::Result<()> {
        if matches!(self.separator.as_str(), "-" | "_" | ".") {
            Ok(())
        } else {
            Err(laravel::Error::msg(format!(
                "invalid slug separator: use `-`, `_`, or `.`"
            )))
        }
    }

    /// Slugify `source`. The result may be empty when the source has
    /// no letters or digits at all (for example `"!!!"`); callers
    /// decide what an empty slug means. See
    /// [`SlugOptions::fallback_slug`](crate::SlugOptions::fallback_slug).
    ///
    /// # Errors
    ///
    /// Fails when the separator is invalid.
    pub fn slugify(&self, source: &str) -> laravel::Result<String> {
        self.validate()?;
        if source.len() > 65_536 {
            return Err(laravel::Error::msg(
                "slug source is longer than 65536 bytes",
            ));
        }
        let text = if self.transliterate {
            // The framework's ASCII conversion expands emoji into
            // words (a globe becomes `earth-africa`), which would
            // turn an emoji-only title into a slug instead of the
            // fallback. Drop emoji and dingbats first; letters,
            // digits, and punctuation transliterate as before.
            let stripped: String = source
                .chars()
                .filter(|c| {
                    !matches!(*c,
                        '\u{1f000}'..='\u{1faff}'
                        | '\u{2600}'..='\u{27bf}'
                        | '\u{fe0f}'
                        | '\u{200d}')
                })
                .collect();
            stripped.ascii()
        } else {
            source.to_owned()
        };
        let slug = text.slug_with(&self.separator);
        Ok(self.truncate(&slug, self.max_length))
    }

    /// Cut `slug` to at most `max_length` characters, preferring a
    /// separator boundary in the last fifth of the kept text so a
    /// word is not sliced in half. `0` means the default cap. A
    /// trailing separator left by the cut is removed.
    #[must_use]
    pub fn truncate(&self, slug: &str, max_length: usize) -> String {
        let max_length = if max_length == 0 {
            DEFAULT_MAX_LENGTH
        } else {
            max_length
        };
        if slug.chars().count() <= max_length {
            return slug.to_owned();
        }
        let kept: String = slug.chars().take(max_length).collect();
        // Only back off to a boundary when one is reasonably close;
        // otherwise a single very long word keeps its full allowance.
        let boundary_floor = max_length - max_length / 5;
        let cut = kept
            .rfind(&self.separator)
            .filter(|index| kept[..*index].chars().count() >= boundary_floor)
            .map_or(kept.as_str(), |index| &kept[..index]);
        cut.trim_end_matches(&self.separator).to_owned()
    }
}
