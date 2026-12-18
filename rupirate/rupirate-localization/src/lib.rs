//! Localization - the app in more than one language: message
//! catalogs, locale negotiation, localized URLs, and per-locale
//! model attributes.
//!
//! [`Translator`] reads message [`Catalog`]s with placeholder
//! substitution, CLDR [`Plurals`], and a [`FallbackChain`]
//! (`pt-BR`, then `pt`, then the fallback locale).
//! [`LocaleNegotiator`] chooses the current locale from the URL
//! segment, the locale cookie, and `Accept-Language`, always
//! against a supported allowlist. [`LocalizedRoutes`] prefixes
//! paths with their locale, switches locale, and builds
//! `hreflang` [`Alternate`]s. The [`detect_locale`] middleware
//! ties negotiation into a request and stores a [`CurrentLocale`]
//! extension. [`Localization`] assembles all three over one
//! allowlist so they cannot drift apart.
//!
//! With the `translatable` feature, models carry per-locale
//! attributes stored as JSON: a model implements `Translatable`
//! with its `TranslatableOptions`, and reads and writes go
//! through the explicit `Translations` accessor, resolved through
//! the same [`FallbackChain`]. The feature pulls in the framework
//! database layer; without it this crate touches no database.
//!
//! One [`Locale`] type keys everything, so the locale the
//! middleware negotiates is the locale catalogs answer in and
//! model fields are read in, with no re-parsing between them.
//! This is `mcamara/laravel-localization`, PHP Laravel's `lang/`
//! files, and `spatie/laravel-translatable` as one package,
//! rebuilt natively in Rust.

pub mod catalog;
pub mod config;
pub mod error;
pub mod locale;
pub mod localization;
pub mod middleware;
pub mod negotiator;
pub mod plurals;
pub mod provider;
pub mod routes;
#[cfg(feature = "translatable")]
pub mod translatable;

pub use catalog::{
    Catalog, Message, Translator, MAX_CATALOG_ENTRIES, MAX_KEY_CHARS, MAX_MESSAGE_CHARS,
    MAX_REPLACEMENTS,
};
pub use config::LocalizationConfig;
pub use error::{LocalizationError, LocalizationResult};
pub use locale::{FallbackChain, Locale, MAX_FALLBACK_LOCALES, MAX_LOCALE_BYTES};
pub use localization::Localization;
pub use middleware::{detect_locale, detect_locale_with, CurrentLocale};
pub use negotiator::{
    LocaleNegotiator, LocaleSource, Negotiated, MAX_ACCEPT_LANGUAGE_BYTES, MAX_LANGUAGE_RANGES,
};
pub use plurals::{PluralCategory, Plurals};
pub use provider::LocalizationServiceProvider;
pub use routes::{Alternate, LocalizedRoutes};
#[cfg(feature = "translatable")]
pub use translatable::options::{
    TranslatableOptions, TranslatedField, TranslationDefaults, TranslationMap,
    DEFAULT_MAX_LOCALES_PER_FIELD, DEFAULT_MAX_VALUE_BYTES, MAX_TRANSLATED_FIELDS,
};
#[cfg(feature = "translatable")]
pub use translatable::query::{TranslatedQuery, MAX_QUERY_LOCALES};
#[cfg(feature = "translatable")]
pub use translatable::translations::Translations;
#[cfg(feature = "translatable")]
pub use translatable::Translatable;
