//! The `Slugs` service: slugify text and make slugs unique, without
//! a model in sight.

use laravel::db::{col, Condition};
use laravel::model::Model;

use crate::config::SluggableConfig;
use crate::reserved::ReservedWords;
use crate::slugifier::Slugifier;

/// How many suffixed candidates uniqueness tries before giving up.
/// A table with a thousand rows fighting over one slug has a data
/// problem, not a slug problem, so generation fails loudly instead
/// of scanning forever.
pub const MAX_UNIQUE_ATTEMPTS: u32 = 1_000;

/// Slug generation as a service, for code that needs a slug outside a
/// model save: a preview in an admin form, a slug for an imported
/// row, a check before offering a custom slug.
///
/// The provider registers one `Slugs` built from
/// [`SluggableConfig`]; inject it where you need it. Models do not
/// use this service: their [`SlugOptions`](crate::SlugOptions) carry
/// their own settings, so two models can slugify differently.
#[derive(Debug, Clone)]
pub struct Slugs {
    slugifier: Slugifier,
    reserved: ReservedWords,
}

impl Default for Slugs {
    fn default() -> Self {
        Self::new(Slugifier::default(), ReservedWords::defaults())
    }
}

impl Slugs {
    /// A service with the given slugifier and reserved words. The
    /// reserved words are slugified with the slugifier, so the
    /// reserved forms match the slugs the service produces (the
    /// dotted default `robots.txt` reserves `robotstxt` when the
    /// separator is `_`). An invalid separator leaves the set as
    /// given; slugifying then fails loudly instead.
    #[must_use]
    pub fn new(slugifier: Slugifier, reserved: ReservedWords) -> Self {
        let reserved = reserved.slugified(&slugifier).unwrap_or(reserved);
        Self {
            slugifier,
            reserved,
        }
    }

    /// A service built from the package configuration.
    ///
    /// # Errors
    ///
    /// Fails when the configured separator is invalid or a configured
    /// reserved word cannot be slugified.
    pub fn from_config(config: &SluggableConfig) -> laravel::Result<Self> {
        let mut slugifier = Slugifier::new()
            .with_separator(config.separator.clone())
            .with_max_length(config.max_length);
        if !config.transliterate {
            slugifier = slugifier.without_transliteration();
        }
        slugifier.validate()?;
        let mut reserved = if config.reserved_defaults {
            ReservedWords::defaults()
        } else {
            ReservedWords::none()
        };
        let extra: Vec<&str> = config
            .reserved
            .split(',')
            .map(str::trim)
            .filter(|word| !word.is_empty())
            .collect();
        reserved = reserved.reserve_slugified(&slugifier, extra)?;
        Ok(Self::new(slugifier, reserved))
    }

    /// The slugifier this service uses.
    #[must_use]
    pub fn slugifier(&self) -> &Slugifier {
        &self.slugifier
    }

    /// The reserved words this service refuses to hand out.
    #[must_use]
    pub fn reserved(&self) -> &ReservedWords {
        &self.reserved
    }

    /// Slugify `source` without checking uniqueness or reserved
    /// words. The result may be empty when the source has no letters
    /// or digits.
    ///
    /// # Errors
    ///
    /// Fails when the separator is invalid.
    pub fn slugify(&self, source: &str) -> laravel::Result<String> {
        self.slugifier.slugify(source)
    }

    /// Whether `slug` is a reserved word.
    #[must_use]
    pub fn is_reserved(&self, slug: &str) -> bool {
        self.reserved.contains(slug)
    }

    /// The first available form of `base` for model `M`'s slug
    /// column: `base` itself when it is free and not reserved,
    /// otherwise `base-2`, `base-3`, and so on. `exclude_key` keeps
    /// a model's own row from colliding with itself on update.
    ///
    /// `base` is used as given, not slugified: pass the output of
    /// [`Slugs::slugify`], or a custom slug the user typed. The
    /// column name must be one of the model's columns.
    ///
    /// # Errors
    ///
    /// Fails when the column is not a column of `M`, when `base` is
    /// empty, when no candidate is free within
    /// [`MAX_UNIQUE_ATTEMPTS`], or when the query fails.
    pub async fn unique<M: Model>(
        &self,
        base: &str,
        column: &str,
        exclude_key: Option<&M::Key>,
    ) -> laravel::Result<String> {
        validate_model_column::<M>(column)?;
        unique_slug::<M>(
            &self.slugifier,
            &self.reserved,
            base,
            column,
            exclude_key,
            &[],
        )
        .await
    }
}

/// Check that `column` is a real column of `M`. Column names reach
/// the query builder as identifiers, so they are only ever taken from
/// typed model columns and re-checked here against the model's own
/// column list.
pub(crate) fn validate_model_column<M: Model>(column: &str) -> laravel::Result<()> {
    if M::META.columns.iter().any(|field| field.name == column) {
        Ok(())
    } else {
        Err(laravel::Error::msg(format!(
            "`{column}` is not a column of model `{}`",
            M::META.name
        )))
    }
}

/// Find the first free candidate for `base` in `M`'s table.
///
/// Candidates are `base`, then `base{separator}2`, `3`, ... Reserved
/// words count as taken. The base is shortened when a suffix would
/// push the candidate past the maximum length, so a finished slug
/// never exceeds the cap.
///
/// This is a check-then-write: two creates racing with the same
/// title can both see the slug as free. Put a unique index on the
/// slug column (scoped columns included) so the loser fails instead
/// of duplicating; see the documentation.
pub(crate) async fn unique_slug<M: Model>(
    slugifier: &Slugifier,
    reserved: &ReservedWords,
    base: &str,
    column: &str,
    exclude_key: Option<&M::Key>,
    scope: &[Condition],
) -> laravel::Result<String> {
    if base.is_empty() {
        return Err(laravel::Error::msg(
            "cannot make an empty slug unique: slugify the source first, \
             or set a fallback slug",
        ));
    }
    validate_custom_slug(base)?;
    let separator = slugifier.separator();
    for attempt in 1..=MAX_UNIQUE_ATTEMPTS {
        let candidate = if attempt == 1 {
            slugifier.truncate(base, slugifier.max_length())
        } else {
            let suffix = format!("{separator}{attempt}");
            let room = match slugifier.max_length() {
                0 => 0,
                max if max > suffix.chars().count() => max - suffix.chars().count(),
                _ => {
                    return Err(laravel::Error::msg(format!(
                        "slug maximum length {} leaves no room for a uniqueness suffix",
                        slugifier.max_length()
                    )));
                }
            };
            format!("{}{suffix}", slugifier.truncate(base, room))
        };
        if candidate.is_empty() {
            return Err(laravel::Error::msg(
                "slug became empty after applying the maximum length",
            ));
        }
        if reserved.contains(&candidate) {
            continue;
        }
        if !slug_taken::<M>(column, &candidate, exclude_key, scope).await? {
            return Ok(candidate);
        }
    }
    Err(laravel::Error::msg(format!(
        "no unique slug found after {MAX_UNIQUE_ATTEMPTS} attempts"
    )))
}

/// Refuse a hand-typed slug that cannot safely live in a URL or
/// a path: whitespace, separators, dot segments, markup, query
/// and fragment punctuation, quotes, bidi/zero-width formatting,
/// and control characters. Typed slugs keep their case; they may
/// not traverse, inject, or spoof another slug.
pub(crate) fn validate_custom_slug(base: &str) -> laravel::Result<()> {
    let trimmed = base.trim();
    if trimmed.is_empty()
        || trimmed != base
        || trimmed.starts_with('.')
        || trimmed.ends_with('.')
        || trimmed.contains("..")
        || base.chars().count() > 1024
        || base.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{061c}')
                || matches!(
                    c,
                    '/' | '\\' | '<' | '>' | '"' | '\'' | '`' | '?' | '#' | '%'
                        | '&' | '=' | '+' | ';' | ':' | '@' | '[' | ']' | '{' | '}'
                        | '|' | '^' | '~'
                )
        })
    {
        return Err(laravel::Error::msg(
            "the slug contains characters that cannot live in a URL slug",
        ));
    }
    Ok(())
}

/// Whether any row in scope already holds `candidate`, ignoring the
/// excluded row (the model being updated).
async fn slug_taken<M: Model>(
    column: &str,
    candidate: &str,
    exclude_key: Option<&M::Key>,
    scope: &[Condition],
) -> laravel::Result<bool> {
    let mut query = match M::META.connection {
        Some(name) => laravel::db::connection(name)?.table(M::META.table),
        None => laravel::db::table(M::META.table),
    };
    let mut condition = col(column).eq(candidate.to_owned());
    for scoped in scope {
        condition &= scoped.clone();
    }
    if let Some(key) = exclude_key {
        condition &= col(M::META.key.name()).ne(key.clone());
    }
    query = query.filter(condition);
    query.exists().await
}
