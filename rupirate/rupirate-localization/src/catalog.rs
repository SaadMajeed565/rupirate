//! Message catalogs and the translator that reads them.

use std::collections::HashMap;

use crate::error::{LocalizationError, LocalizationResult};
use crate::locale::{FallbackChain, Locale};
use crate::plurals::{PluralCategory, Plurals};

/// Longest catalog key accepted, in characters.
pub const MAX_KEY_CHARS: usize = 255;

/// Longest message accepted, in characters. A catalog entry is a
/// sentence, not a document.
pub const MAX_MESSAGE_CHARS: usize = 10_000;

/// Most entries one catalog may hold. Bounds the memory a
/// generated or imported catalog can claim.
pub const MAX_CATALOG_ENTRIES: usize = 100_000;

/// Most placeholders one translation call substitutes.
pub const MAX_REPLACEMENTS: usize = 64;

/// One catalog entry: a plain message, or a set of plural forms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// A single form for every count.
    Text(String),
    /// One form per plural category. `other` is required and is
    /// the fallback when the chosen category has no form.
    Plural {
        /// The zero form, where the language has one.
        zero: Option<String>,
        /// The one form.
        one: Option<String>,
        /// The two form, where the language has one.
        two: Option<String>,
        /// The few form.
        few: Option<String>,
        /// The many form.
        many: Option<String>,
        /// The catch-all form.
        other: String,
    },
}

impl Message {
    /// A plain message.
    pub fn text(value: impl Into<String>) -> Self {
        Self::Text(value.into())
    }

    /// A plural message from its `one` and `other` forms, the
    /// pair most languages need. Add the rest with the setters.
    pub fn plural(one: impl Into<String>, other: impl Into<String>) -> Self {
        Self::Plural {
            zero: None,
            one: Some(one.into()),
            two: None,
            few: None,
            many: None,
            other: other.into(),
        }
    }

    /// Set the zero form.
    pub fn zero(mut self, value: impl Into<String>) -> Self {
        self = self.into_plural();
        if let Self::Plural { zero, .. } = &mut self {
            *zero = Some(value.into());
        }
        self
    }

    /// Set the two form.
    pub fn two(mut self, value: impl Into<String>) -> Self {
        self = self.into_plural();
        if let Self::Plural { two, .. } = &mut self {
            *two = Some(value.into());
        }
        self
    }

    /// Set the few form.
    pub fn few(mut self, value: impl Into<String>) -> Self {
        self = self.into_plural();
        if let Self::Plural { few, .. } = &mut self {
            *few = Some(value.into());
        }
        self
    }

    /// Set the many form.
    pub fn many(mut self, value: impl Into<String>) -> Self {
        self = self.into_plural();
        if let Self::Plural { many, .. } = &mut self {
            *many = Some(value.into());
        }
        self
    }

    /// A plain message read as a plural message: its text becomes
    /// the `other` form. The category setters use this, so
    /// `Message::text("...").few("...")` works instead of silently
    /// dropping the few form.
    fn into_plural(self) -> Self {
        match self {
            Self::Text(value) => Self::Plural {
                zero: None,
                one: None,
                two: None,
                few: None,
                many: None,
                other: value,
            },
            plural => plural,
        }
    }

    /// The form for a category, falling back to `other` (and to
    /// `one` for a plain message read as a plural).
    fn form(&self, category: PluralCategory) -> &str {
        match self {
            Self::Text(value) => value,
            Self::Plural {
                zero,
                one,
                two,
                few,
                many,
                other,
            } => {
                let chosen = match category {
                    PluralCategory::Zero => zero,
                    PluralCategory::One => one,
                    PluralCategory::Two => two,
                    PluralCategory::Few => few,
                    PluralCategory::Many => many,
                    PluralCategory::Other => &None,
                };
                chosen.as_deref().unwrap_or(other)
            }
        }
    }

    fn validate(&self) -> LocalizationResult<()> {
        let forms: Vec<&str> = match self {
            Self::Text(value) => vec![value],
            Self::Plural {
                zero,
                one,
                two,
                few,
                many,
                other,
            } => [zero, one, two, few, many]
                .into_iter()
                .flatten()
                .map(String::as_str)
                .chain(std::iter::once(other.as_str()))
                .collect(),
        };
        for form in forms {
            if form.is_empty()
                || form.chars().count() > MAX_MESSAGE_CHARS
                || form
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\t' | '\n'))
            {
                return Err(LocalizationError::InvalidMessage {
                    label: "catalog message",
                });
            }
        }
        Ok(())
    }
}

/// The messages for one locale: key to message, such as
/// `welcome.title` to `Welcome, :name`.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    entries: HashMap<String, Message>,
}

impl Catalog {
    /// An empty catalog.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add or replace one entry. Keys are dotted names such as
    /// `auth.failed`; a key is at most [`MAX_KEY_CHARS`]
    /// characters and carries no whitespace or control characters.
    pub fn insert(
        &mut self,
        key: impl Into<String>,
        message: Message,
    ) -> LocalizationResult<&mut Self> {
        let key = key.into();
        validate_key(&key)?;
        message.validate()?;
        if !self.entries.contains_key(&key) && self.entries.len() >= MAX_CATALOG_ENTRIES {
            return Err(LocalizationError::InvalidMessage {
                label: "catalog (too many entries)",
            });
        }
        self.entries.insert(key, message);
        Ok(self)
    }

    /// Add a plain-text entry.
    pub fn text(
        &mut self,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> LocalizationResult<&mut Self> {
        self.insert(key, Message::text(value))
    }

    /// How many entries the catalog holds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the catalog is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn get(&self, key: &str) -> Option<&Message> {
        self.entries.get(key)
    }
}

fn validate_key(key: &str) -> LocalizationResult<()> {
    if key.is_empty()
        || key.chars().count() > MAX_KEY_CHARS
        || key.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(LocalizationError::InvalidMessage {
            label: "catalog key",
        });
    }
    Ok(())
}

/// Message lookup with fallback: the requested locale, its
/// parents (`pt-BR` then `pt`), then the fallback locale and its
/// parents.
///
/// This is application-message translation, the `lang/` files of
/// PHP Laravel. Per-locale model attributes (the `translatable`
/// feature) resolve through the same [`FallbackChain`], keyed by
/// the same [`Locale`].
#[derive(Debug, Clone)]
pub struct Translator {
    catalogs: HashMap<Locale, Catalog>,
    fallback: Locale,
}

impl Translator {
    /// A translator whose last resort is `fallback`.
    pub fn new(fallback: Locale) -> Self {
        Self {
            catalogs: HashMap::new(),
            fallback,
        }
    }

    /// The fallback locale.
    pub fn fallback(&self) -> &Locale {
        &self.fallback
    }

    /// Add the catalog for one locale, replacing any earlier one.
    pub fn add_catalog(&mut self, locale: Locale, catalog: Catalog) -> &mut Self {
        self.catalogs.insert(locale, catalog);
        self
    }

    /// Whether any catalog in the fallback chain for `locale`
    /// holds `key`.
    pub fn has(&self, locale: &Locale, key: &str) -> bool {
        self.lookup(locale, key).is_some()
    }

    /// Translate `key` for `locale`, substituting `:name`
    /// placeholders from `replacements`.
    ///
    /// A missing key returns the key itself, as PHP Laravel does,
    /// so an untranslated string is visible in the interface
    /// instead of blank. Use [`Translator::try_translate`] when a
    /// missing key must be detected.
    ///
    /// Replacement values insert raw. Escape the result for HTML
    /// the way you escape any string that contains user input;
    /// the catalog text is yours, the values may not be.
    pub fn translate(&self, locale: &Locale, key: &str, replacements: &[(&str, &str)]) -> String {
        match self.try_translate(locale, key, replacements) {
            Some(value) => value,
            None => key.to_owned(),
        }
    }

    /// Translate `key`, or `None` when no catalog in the chain
    /// holds it.
    pub fn try_translate(
        &self,
        locale: &Locale,
        key: &str,
        replacements: &[(&str, &str)],
    ) -> Option<String> {
        let (_, message) = self.lookup(locale, key)?;
        Some(substitute(
            message.form(PluralCategory::Other),
            replacements,
        ))
    }

    /// Translate `key` choosing the plural form for `count` in the
    /// locale whose catalog answered. `:count` is substituted
    /// automatically; pass it in `replacements` to override the
    /// formatting.
    pub fn trans_choice(
        &self,
        locale: &Locale,
        key: &str,
        count: i64,
        replacements: &[(&str, &str)],
    ) -> String {
        let Some((answered_in, message)) = self.lookup(locale, key) else {
            return key.to_owned();
        };
        let category = Plurals::category(&answered_in, count);
        // Cap cloned replacement bytes before cloning: substitute
        // truncates output at MAX_SUBSTITUTED_BYTES, so cloning a
        // multi-megabyte value (times 64) first is pure waste.
        let mut budget = MAX_SUBSTITUTED_BYTES;
        let mut all: Vec<(&str, String)> = Vec::new();
        for (k, v) in replacements.iter().take(MAX_REPLACEMENTS) {
            let mut cut = v.len().min(budget);
            while cut > 0 && !v.is_char_boundary(cut) {
                cut -= 1;
            }
            budget -= cut;
            all.push((*k, v[..cut].to_owned()));
        }
        if !all.iter().any(|(name, _)| *name == "count") {
            all.push(("count", count.to_string()));
        }
        let refs: Vec<(&str, &str)> = all.iter().map(|(k, v)| (*k, v.as_str())).collect();
        substitute(message.form(category), &refs)
    }

    /// The catalog entry that answers `key` for `locale`, and the
    /// locale it came from. The chain is the locale, its parents,
    /// the fallback, and the fallback's parents, without repeats.
    fn lookup(&self, locale: &Locale, key: &str) -> Option<(Locale, &Message)> {
        let chain = FallbackChain::to_locale(self.fallback.clone());
        for candidate in chain.resolve(locale) {
            if let Some(message) = self.catalogs.get(&candidate).and_then(|c| c.get(key)) {
                return Some((candidate, message));
            }
        }
        None
    }
}

/// Substitute `:name` placeholders in one pass. A replacement
/// value that itself contains `:other` is inserted literally and
/// never re-expanded, so user input cannot reach another
/// placeholder. A placeholder with no replacement stays as
/// written, visible instead of blank.
/// Most bytes one substituted message may produce. The template is
/// capped at catalog insert, but a replacement value is user input
/// and one placeholder may repeat thousands of times: without an
/// output cap that is a memory-amplification primitive.
pub const MAX_SUBSTITUTED_BYTES: usize = 100_000;

fn substitute(template: &str, replacements: &[(&str, &str)]) -> String {
    let replacements = &replacements[..replacements.len().min(MAX_REPLACEMENTS)];
    let mut output = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c != ':' {
            output.push(c);
            continue;
        }
        let mut name = String::new();
        while let Some(next) = chars.peek() {
            if next.is_ascii_alphanumeric() || *next == '_' {
                name.push(*next);
                chars.next();
            } else {
                break;
            }
        }
        if name.is_empty() {
            output.push(':');
            continue;
        }
        match replacements.iter().find(|(key, _)| *key == name) {
            Some((_, value)) => {
                let room = MAX_SUBSTITUTED_BYTES.saturating_sub(output.len());
                if value.len() <= room {
                    output.push_str(value);
                } else {
                    let mut cut = room.min(value.len());
                    while cut > 0 && !value.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    output.push_str(&value[..cut]);
                    return output;
                }
            }
            None => {
                output.push(':');
                output.push_str(&name);
            }
        }
        if output.len() >= MAX_SUBSTITUTED_BYTES {
            let mut cut = MAX_SUBSTITUTED_BYTES;
            while cut > 0 && !output.is_char_boundary(cut) {
                cut -= 1;
            }
            output.truncate(cut);
            return output;
        }
    }
    output
}
