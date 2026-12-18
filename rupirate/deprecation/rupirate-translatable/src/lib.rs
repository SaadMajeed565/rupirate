//! Deprecated: use `rupirate-localization` instead.
//!
//! Per-locale model attributes merged into
//! [`rupirate-localization`](https://crates.io/crates/rupirate-localization)
//! 0.2.0 behind its `translatable` feature, on one `Locale` type.
//! This final 0.2.0 release is a re-export shim; the types are the
//! survivor's own. `TranslatableConfig`, `TranslatableError`,
//! `TranslatableResult` and `TranslatableServiceProvider` are
//! deprecated aliases of the `Localization*` names.
//!
//! ```toml
//! # Before
//! rupirate-translatable = "0.2"
//!
//! # After
//! rupirate-localization = { version = "0.2", features = ["translatable"] }
//! ```
//!
//! Through the facade, `localization_translatable` replaces
//! `translatable`.

#[deprecated(
    since = "0.2.0",
    note = "rupirate-translatable merged into rupirate-localization 0.2.0 (translatable feature); use rupirate_localization"
)]
pub use rupirate_localization::{
    FallbackChain, Locale, Translatable, TranslatableOptions, TranslatedField, TranslatedQuery,
    TranslationDefaults, TranslationMap, Translations, DEFAULT_MAX_LOCALES_PER_FIELD,
    DEFAULT_MAX_VALUE_BYTES, MAX_FALLBACK_LOCALES, MAX_LOCALE_BYTES, MAX_QUERY_LOCALES,
    MAX_TRANSLATED_FIELDS,
};

#[deprecated(since = "0.2.0", note = "use rupirate_localization::LocalizationConfig")]
pub use rupirate_localization::LocalizationConfig as TranslatableConfig;

#[deprecated(since = "0.2.0", note = "use rupirate_localization::LocalizationError")]
pub use rupirate_localization::LocalizationError as TranslatableError;

#[deprecated(since = "0.2.0", note = "use rupirate_localization::LocalizationResult")]
pub use rupirate_localization::LocalizationResult as TranslatableResult;

#[deprecated(
    since = "0.2.0",
    note = "use rupirate_localization::LocalizationServiceProvider"
)]
pub use rupirate_localization::LocalizationServiceProvider as TranslatableServiceProvider;
