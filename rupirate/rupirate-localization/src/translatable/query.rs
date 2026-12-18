//! [`TranslatedQuery`], the query scopes: filter and order rows by
//! a translation, in the database, through the framework's JSON
//! path expressions.

use laravel::db::Builder;
use laravel::model::Model;

use crate::error::{LocalizationError, LocalizationResult};

/// The most locales one scope (or completeness check) may name.
/// Bounds the SQL one call can build; a longer list is a caller
/// bug, not a query.
pub const MAX_QUERY_LOCALES: usize = 100;
use super::options::{TranslatableOptions, TranslatedField};
use crate::locale::Locale;

/// A model query that knows the model's translated fields.
///
/// Get one from [`Translatable::translated`](crate::Translatable::translated),
/// chain the translation scopes, then keep building with the
/// framework builder through [`into_builder`](Self::into_builder),
/// or run it directly with [`get`](Self::get) and
/// [`first`](Self::first).
///
/// Every scope validates the attribute against the declared
/// allowlist and the locale against the strict locale shape before
/// building a JSON path, so neither can inject into the query. The
/// compared value is always a bound parameter. Scopes match the
/// exact locale stored in the column: fallback is a read-time
/// policy for one row, and a query scope that silently matched
/// fallback locales would return rows the caller did not ask for.
/// Query each locale you mean, or combine scopes.
///
/// ```ignore
/// let posts = Post::translated()
///     .where_locale("title", "pt")?
///     .where_translation("title", "pt", "Ola")?
///     .get()
///     .await?;
/// ```
pub struct TranslatedQuery<M: Model> {
    builder: Builder<M>,
    options: TranslatableOptions<M>,
}

impl<M: Model> TranslatedQuery<M> {
    pub(crate) fn new(options: TranslatableOptions<M>) -> Self {
        Self {
            builder: laravel::model::__query::<M>(),
            options,
        }
    }

    /// Start from an existing builder, so translation scopes compose
    /// with scopes the application already applied.
    pub fn from_builder(builder: Builder<M>, options: TranslatableOptions<M>) -> Self {
        Self { builder, options }
    }

    /// The framework builder, for everything this wrapper does not
    /// cover: further filters, pagination, aggregates.
    pub fn into_builder(self) -> Builder<M> {
        self.builder
    }

    /// Rows whose `attribute` has a non-empty translation for
    /// exactly `locale`. Upstream's `whereLocale`.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    pub fn where_locale(self, attribute: &str, locale: &str) -> LocalizationResult<Self> {
        let (field, locale) = self.resolve(attribute, locale)?;
        Ok(self.filter_present(field, &locale))
    }

    /// Rows whose `attribute` has a non-empty translation for any
    /// of `locales`. Upstream's `whereLocales`.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute, and
    /// on an empty locale list (which would match nothing and
    /// almost certainly means a caller bug).
    pub fn where_locales(self, attribute: &str, locales: &[&str]) -> LocalizationResult<Self> {
        let field = self.options.field_named(attribute)?;
        if locales.is_empty() || locales.len() > MAX_QUERY_LOCALES {
            return Err(LocalizationError::InvalidConfiguration(format!(
                "where_locales needs between 1 and {MAX_QUERY_LOCALES} locales"
            )));
        }
        let mut parsed: Vec<Locale> = Vec::new();
        for raw in locales {
            let locale = Locale::parse(raw)?;
            if !parsed.contains(&locale) {
                parsed.push(locale);
            }
        }
        // OR of present-checks, built as one condition so the rest
        // of the query still ANDs against the whole group.
        let mut condition = present_condition(field, &parsed[0]);
        for locale in &parsed[1..] {
            condition |= present_condition(field, locale);
        }
        Ok(Self {
            builder: self.builder.filter(condition),
            options: self.options,
        })
    }

    /// Rows whose `attribute` has no translation, or an empty one,
    /// for exactly `locale`: the untranslated-work queue.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    pub fn where_missing_locale(self, attribute: &str, locale: &str) -> LocalizationResult<Self> {
        let (field, locale) = self.resolve(attribute, locale)?;
        let path = field.column().path(locale.as_str());
        Ok(Self {
            builder: self.builder.filter(path.clone().is_null() | path.eq("")),
            options: self.options,
        })
    }

    /// Rows whose `attribute` translation for `locale` equals
    /// `value`. Upstream's `whereTranslation`.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    pub fn where_translation(
        self,
        attribute: &str,
        locale: &str,
        value: &str,
    ) -> LocalizationResult<Self> {
        let (field, locale) = self.resolve(attribute, locale)?;
        self.check_search_value(attribute, value)?;
        let path = field.column().path(locale.as_str());
        Ok(Self {
            builder: self.builder.filter(path.eq(value.to_owned())),
            options: self.options,
        })
    }

    /// Rows whose `attribute` translation for `locale` contains
    /// `needle`, as a substring. The needle is escaped before it
    /// becomes a `LIKE` pattern, so `%` and `_` in it match
    /// literally instead of acting as wildcards. Case sensitivity
    /// follows the database's `LIKE`.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    pub fn where_translation_contains(
        self,
        attribute: &str,
        locale: &str,
        needle: &str,
    ) -> LocalizationResult<Self> {
        let (field, locale) = self.resolve(attribute, locale)?;
        self.check_search_value(attribute, needle)?;
        let path = field.column().path(locale.as_str());
        Ok(Self {
            // The framework's `contains` escapes `%` and `_` in
            // the needle with the driver's escape character, so
            // they match literally on SQLite too, where LIKE has
            // no default escape.
            builder: self.builder.filter(path.contains(needle)),
            options: self.options,
        })
    }

    /// Order by the `attribute` translation for `locale`,
    /// ascending. Rows without that locale sort by the database's
    /// NULL ordering. Upstream's `orderByTranslation`.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    pub fn order_by_translation(self, attribute: &str, locale: &str) -> LocalizationResult<Self> {
        let (field, locale) = self.resolve(attribute, locale)?;
        let path = field.column().path(locale.as_str());
        Ok(Self {
            builder: self
                .builder
                .order_by(path.asc())
                .order_by(laravel::db::col(M::META.key.name()).asc()),
            options: self.options,
        })
    }

    /// Order by the `attribute` translation for `locale`,
    /// descending.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    pub fn order_by_translation_desc(
        self,
        attribute: &str,
        locale: &str,
    ) -> LocalizationResult<Self> {
        let (field, locale) = self.resolve(attribute, locale)?;
        let path = field.column().path(locale.as_str());
        Ok(Self {
            builder: self
                .builder
                .order_by(path.desc())
                .order_by(laravel::db::col(M::META.key.name()).desc()),
            options: self.options,
        })
    }

    /// Run the query and return every matching row.
    ///
    /// # Errors
    ///
    /// Fails when the query fails.
    pub async fn get(self) -> LocalizationResult<Vec<M>> {
        Ok(self.builder.get().await?)
    }

    /// Run the query and return the first matching row, if any.
    ///
    /// # Errors
    ///
    /// Fails when the query fails.
    pub async fn first(self) -> LocalizationResult<Option<M>> {
        Ok(self.builder.first().await?)
    }

    /// A search value longer than the write cap can never match a
    /// translation this package stored, and bounding it bounds the
    /// parameter one call can push into a query.
    fn check_search_value(&self, attribute: &str, value: &str) -> LocalizationResult<()> {
        if value.len() > self.options.value_byte_cap() || value.contains('\0') {
            return Err(LocalizationError::ValueTooLarge {
                attribute: attribute.to_owned(),
                bytes: value.len(),
                max: self.options.value_byte_cap(),
            });
        }
        Ok(())
    }

    fn resolve(
        &self,
        attribute: &str,
        locale: &str,
    ) -> LocalizationResult<(TranslatedField<M>, Locale)> {
        let field = self.options.field_named(attribute)?;
        let locale = Locale::parse(locale)?;
        Ok((field, locale))
    }

    fn filter_present(self, field: TranslatedField<M>, locale: &Locale) -> Self {
        Self {
            builder: self.builder.filter(present_condition(field, locale)),
            options: self.options,
        }
    }
}

/// The condition for a present, non-empty translation at `locale`.
/// The locale is validated before it reaches the JSON path, and the
/// path itself is built by the framework from the typed column.
fn present_condition<M: Model>(
    field: TranslatedField<M>,
    locale: &Locale,
) -> laravel::db::Condition {
    let path = field.column().path(locale.as_str());
    !path.clone().is_null() & path.ne("")
}
