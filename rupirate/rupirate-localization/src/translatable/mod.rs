//! Per-locale model attributes stored as JSON (the `translatable`
//! feature, formerly `rupirate-translatable`).
//!
//! A model declares its translated fields as `Json<TranslationMap>`
//! columns and implements [`Translatable`] with its
//! [`TranslatableOptions`] (declared
//! fields, [`FallbackChain`](crate::FallbackChain), write caps).
//! Reads and writes go through the explicit
//! [`Translations`] accessor -
//! `post.translations().get("title", "pt-BR")` - never magic
//! attribute access, so every read names its locale and the
//! fallback it wants. [`TranslatedQuery`]
//! scopes filter and order rows by a translation in the database.
//!
//! The [`Locale`] here is the same type negotiation
//! and catalogs use: the locale the middleware detects reads model
//! fields directly, with no re-parsing. Locales are validated
//! strictly because they become JSON keys and JSON path segments;
//! attributes are an allowlist because a request naming `password`
//! must never reach a column. In the shape of Spatie's
//! `laravel-translatable`, rebuilt on Laravel Rust's model and JSON
//! column primitives.

pub mod options;
pub mod query;
pub mod translations;

use std::collections::BTreeMap;
use std::future::Future;

use laravel::model::Model;

use crate::error::LocalizationResult;
use crate::locale::Locale;
use options::TranslatableOptions;
use query::TranslatedQuery;
use translations::{get_with_fallback, lookup, map_of, validate_model, Translations};

/// A model with per-locale attributes: a post whose title and body
/// exist in several languages, stored as one JSON object per field,
/// the shape upstream `spatie/laravel-translatable` uses.
///
/// Declare the fields as `Json<TranslationMap>` columns, implement
/// `translatable_options`, and read and write through the explicit
/// accessor. There is no magic attribute access: upstream's
/// `$post->title` returning the current locale's text is exactly the
/// ambiguity this port removes, so every read names its locale.
///
/// ```ignore
/// #[model]
/// pub struct Post {
///     pub id: i64,
///     pub title: Json<TranslationMap>,
///     pub body: Json<TranslationMap>,
/// }
///
/// impl Translatable for Post {
///     fn translatable_options() -> TranslatableOptions<Self> {
///         TranslatableOptions::create()
///             .field(Post::title)
///             .field(Post::body)
///             .fallback_locale("en")
///     }
/// }
///
/// post.translations().set("title", "pt-BR", "Ola")?;
/// post.translations().save().await?;
/// let title = post.translation("title", "pt-BR")?;
/// ```
///
/// Writes through a query (`update`, `insert`, `upsert`) write the
/// JSON columns as given and run no validation from this package.
/// Call [`validate_translations`](Translatable::validate_translations)
/// from an `updating` hook when rows can be written around the
/// accessor.
pub trait Translatable: Model {
    /// The model's translation rules: declared fields, fallback
    /// chain, and write caps.
    fn translatable_options() -> TranslatableOptions<Self>;

    /// The mutable accessor for this row's translations. Writes are
    /// in memory until [`Translations::save`].
    fn translations(&mut self) -> Translations<'_, Self> {
        Translations::new(self, Self::translatable_options())
    }

    /// The translation of `attribute` for `locale`, following the
    /// fallback chain. `None` when no locale in the chain has a
    /// non-empty translation.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    fn translation(&self, attribute: &str, locale: &str) -> LocalizationResult<Option<&str>> {
        let options = Self::translatable_options();
        let field = options.field_named(attribute)?;
        let locale = Locale::parse(locale)?;
        Ok(get_with_fallback(self, &options, field, &locale))
    }

    /// The translation stored for exactly `locale`: no fallback.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    fn translation_exact(&self, attribute: &str, locale: &str) -> LocalizationResult<Option<&str>> {
        let options = Self::translatable_options();
        let field = options.field_named(attribute)?;
        let locale = Locale::parse(locale)?;
        Ok(lookup(map_of(self, field), &locale))
    }

    /// Whether `attribute` has a non-empty translation reachable
    /// from `locale` through the fallback chain.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    fn has_translation(&self, attribute: &str, locale: &str) -> LocalizationResult<bool> {
        Ok(self.translation(attribute, locale)?.is_some())
    }

    /// Every declared attribute resolved for `locale`: the shape an
    /// API response wants.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale.
    fn translations_for_locale(
        &self,
        locale: &str,
    ) -> LocalizationResult<BTreeMap<&'static str, Option<String>>> {
        let options = Self::translatable_options();
        options.validate()?;
        let locale = Locale::parse(locale)?;
        let mut resolved = BTreeMap::new();
        for field in options.fields() {
            let value = get_with_fallback(self, &options, *field, &locale).map(str::to_owned);
            resolved.insert(field.name(), value);
        }
        Ok(resolved)
    }

    /// Check the stored data of every declared field. Call from an
    /// `updating` hook to refuse rows whose JSON was written around
    /// this package.
    ///
    /// # Errors
    ///
    /// Fails naming the first invalid stored key or oversized
    /// value.
    fn validate_translations(&self) -> LocalizationResult<()> {
        validate_model(self, &Self::translatable_options())
    }

    /// Persist this row's declared translation columns. The same as
    /// `self.translations().save().await`.
    ///
    /// # Errors
    ///
    /// Fails when the stored data is invalid, the row no longer
    /// exists, or the query fails.
    fn save_translations(&mut self) -> impl Future<Output = LocalizationResult<()>> + Send + '_ {
        async move { self.translations().save().await }
    }

    /// A query over this model with the translation scopes:
    /// `where_locale`, `where_translation`, `order_by_translation`,
    /// and friends. See [`TranslatedQuery`].
    fn translated() -> TranslatedQuery<Self> {
        TranslatedQuery::new(Self::translatable_options())
    }
}
