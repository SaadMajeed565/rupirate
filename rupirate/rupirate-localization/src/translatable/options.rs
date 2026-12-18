//! [`TranslatableOptions`], the per-model rules: which fields are
//! translated, how reads fall back, and the write caps. Also
//! [`TranslationDefaults`], the injectable service that builds
//! options from configuration.

use std::collections::BTreeMap;

use laravel::db::Json;
use laravel::model::{Column, Model};

use crate::config::LocalizationConfig;
use crate::error::{LocalizationError, LocalizationResult};
use crate::locale::FallbackChain;

/// The stored shape of one translated field: locale tag to text,
/// as a JSON object in one column, the same shape upstream
/// `spatie/laravel-translatable` stores. Declare the model field as
/// `Json<TranslationMap>`.
pub type TranslationMap = BTreeMap<String, String>;

/// The default largest translation value one write may store, in
/// bytes (64 KiB: a long article body, not an upload).
pub const DEFAULT_MAX_VALUE_BYTES: usize = 65_536;

/// The default most locales one field may hold.
pub const DEFAULT_MAX_LOCALES_PER_FIELD: usize = 100;

/// The most translated fields one model may declare. A model past
/// this is translating its whole row, which is a different design.
pub const MAX_TRANSLATED_FIELDS: usize = 64;

/// One declared translated field: its column, by typed reference.
/// The column name comes from the typed [`Column`], never from a
/// caller-supplied string, so an attribute name in a request can
/// only ever select among the fields the model declared.
#[derive(Debug)]
pub struct TranslatedField<M> {
    column: Column<M, Json<TranslationMap>>,
}

impl<M> Clone for TranslatedField<M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for TranslatedField<M> {}

impl<M> TranslatedField<M> {
    /// The column's name, such as `title`.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.column.name()
    }

    pub(crate) fn column(&self) -> Column<M, Json<TranslationMap>> {
        self.column
    }
}

/// A model's translation rules.
///
/// Declare the translated fields with typed columns, then tune the
/// fallback and the caps:
///
/// ```ignore
/// fn translatable_options() -> TranslatableOptions<Self> {
///     TranslatableOptions::create()
///         .field(Post::title)
///         .field(Post::body)
///         .fallback_locale("en")
/// }
/// ```
///
/// The field list is an allowlist: only these attributes can be read
/// or written through this package, by name or otherwise. A
/// password-like field name (`password`, `api_token`, `secret`, and
/// friends) is refused as a programming error even when declared,
/// so a credential column can never become translatable by a copy
/// and paste mistake.
#[derive(Debug, Clone)]
pub struct TranslatableOptions<M> {
    fields: Vec<TranslatedField<M>>,
    fallback: FallbackChain,
    max_value_bytes: usize,
    max_locales_per_field: usize,
    invalid_fallback: Option<String>,
}

impl<M: Model> Default for TranslatableOptions<M> {
    fn default() -> Self {
        Self::create()
    }
}

impl<M: Model> TranslatableOptions<M> {
    /// Options with no fields yet, fallback to `en`, and the default
    /// caps. Add fields with [`field`](Self::field).
    #[must_use]
    pub fn create() -> Self {
        Self {
            fields: Vec::new(),
            // `en` is a valid locale by construction.
            fallback: FallbackChain::to("en").unwrap_or_default(),
            max_value_bytes: DEFAULT_MAX_VALUE_BYTES,
            max_locales_per_field: DEFAULT_MAX_LOCALES_PER_FIELD,
            invalid_fallback: None,
        }
    }

    /// Declare a translated field. The model field must be
    /// `Json<TranslationMap>` and the column a JSON column.
    #[must_use]
    pub fn field(mut self, column: Column<M, Json<TranslationMap>>) -> Self {
        self.fields.push(TranslatedField { column });
        self
    }

    /// Fall back to `locale` when a read misses. Replaces any
    /// fallback set before. An invalid locale is stored as a chain
    /// that fails validation on first use, so a typo in options
    /// surfaces as an error instead of silently changing behavior;
    /// prefer building the chain with [`FallbackChain::to`] when
    /// you want the error at declaration time.
    #[must_use]
    pub fn fallback_locale(mut self, locale: &str) -> Self {
        match FallbackChain::to(locale) {
            Ok(chain) => {
                self.fallback = chain;
                self.invalid_fallback = None;
            }
            Err(_) => {
                self.fallback = FallbackChain::new().disabled();
                self.invalid_fallback = Some(locale.chars().take(64).collect());
            }
        }
        self
    }

    /// Use an explicit fallback chain, for several fallback locales
    /// or a disabled chain.
    #[must_use]
    pub fn fallback_chain(mut self, chain: FallbackChain) -> Self {
        self.fallback = chain;
        self.invalid_fallback = None;
        self
    }

    /// Turn fallback off: reads try the exact locale only.
    #[must_use]
    pub fn without_fallback(mut self) -> Self {
        self.fallback = FallbackChain::new().disabled();
        self.invalid_fallback = None;
        self
    }

    /// Cap one translation value at `bytes`. `0` is refused at
    /// validation time.
    #[must_use]
    pub fn max_value_bytes(mut self, bytes: usize) -> Self {
        self.max_value_bytes = bytes;
        self
    }

    /// Cap the locales one field may hold at `count`. `0` is
    /// refused at validation time.
    #[must_use]
    pub fn max_locales_per_field(mut self, count: usize) -> Self {
        self.max_locales_per_field = count;
        self
    }

    /// The declared fields, in declaration order.
    #[must_use]
    pub fn fields(&self) -> &[TranslatedField<M>] {
        &self.fields
    }

    /// The declared attribute names, in declaration order.
    #[must_use]
    pub fn attribute_names(&self) -> Vec<&'static str> {
        self.fields.iter().map(|field| field.name()).collect()
    }

    /// The fallback chain reads resolve through.
    #[must_use]
    pub fn fallback(&self) -> &FallbackChain {
        &self.fallback
    }

    /// The value byte cap.
    #[must_use]
    pub fn value_byte_cap(&self) -> usize {
        self.max_value_bytes
    }

    /// The per-field locale cap.
    #[must_use]
    pub fn locale_cap(&self) -> usize {
        self.max_locales_per_field
    }

    /// Check the options are consistent. Every operation runs this
    /// first; call it yourself in a test or at boot to catch a bad
    /// declaration early.
    ///
    /// # Errors
    ///
    /// Fails with
    /// [`InvalidConfiguration`](LocalizationError::InvalidConfiguration) when no
    /// field is declared, a field is declared twice, the key or a
    /// timestamp column is declared, a password-like field is
    /// declared, or a cap is zero.
    pub fn validate(&self) -> LocalizationResult<()> {
        let invalid = |message: String| LocalizationError::InvalidConfiguration(message);
        if self.fields.is_empty() {
            return Err(invalid(
                "no translatable fields are declared; add them with .field(..)".to_owned(),
            ));
        }
        if self.fields.len() > MAX_TRANSLATED_FIELDS {
            return Err(invalid(format!(
                "at most {MAX_TRANSLATED_FIELDS} fields may be translated"
            )));
        }
        if let Some(locale) = &self.invalid_fallback {
            return Err(invalid(format!(
                "the fallback locale `{locale}` is not a valid locale"
            )));
        }
        if self.max_value_bytes == 0 {
            return Err(invalid(
                "the value byte cap is 0; check max_value_bytes".to_owned(),
            ));
        }
        if self.max_locales_per_field == 0 {
            return Err(invalid(
                "the per-field locale cap is 0; check max_locales_per_field".to_owned(),
            ));
        }
        let mut seen: Vec<&str> = Vec::new();
        for field in &self.fields {
            let name = field.name();
            if seen.contains(&name) {
                return Err(invalid(format!(
                    "field `{name}` is declared translatable twice"
                )));
            }
            seen.push(name);
            if name == M::META.key.name() {
                return Err(invalid(format!(
                    "the key column `{name}` cannot be translated"
                )));
            }
            if name == "created_at" || name == "updated_at" {
                return Err(invalid(format!(
                    "the timestamp column `{name}` cannot be translated"
                )));
            }
            if is_sensitive_name(name) {
                return Err(invalid(format!(
                    "field `{name}` looks like a credential and cannot be translated"
                )));
            }
            if !M::META.columns.iter().any(|column| column.name == name) {
                return Err(invalid(format!(
                    "field `{name}` is not a column of {}",
                    M::META.name
                )));
            }
        }
        Ok(())
    }

    /// The declared field named `attribute`, or a refusal. This is
    /// the allowlist check every by-name operation runs.
    ///
    /// # Errors
    ///
    /// Fails with
    /// [`UnknownAttribute`](LocalizationError::UnknownAttribute)
    /// when the model never declared the attribute, and with
    /// [`InvalidConfiguration`](LocalizationError::InvalidConfiguration) when
    /// the options themselves are inconsistent.
    pub fn field_named(&self, attribute: &str) -> LocalizationResult<TranslatedField<M>> {
        self.validate()?;
        self.fields
            .iter()
            .find(|field| field.name() == attribute)
            .copied()
            .ok_or_else(|| LocalizationError::UnknownAttribute {
                attribute: attribute.chars().take(128).collect(),
            })
    }
}

/// Whether a column name looks like a credential. Segment-based, so
/// `password_hash` and `api_token` match while `shipping` (which
/// merely contains `pin`) does not.
fn is_sensitive_name(name: &str) -> bool {
    const SEGMENTS: &[&str] = &[
        "password",
        "passwd",
        "secret",
        "token",
        "credential",
        "credentials",
        "otp",
        "private",
        "hash",
        "auth",
        "session",
        "cookie",
        "salt",
        "bearer",
    ];
    let lower = name.to_ascii_lowercase();
    lower.split('_').any(|segment| SEGMENTS.contains(&segment))
        || lower == "api_key"
        || lower == "apikey"
}

/// Translation defaults as a service, for code that builds options
/// at runtime instead of declaring them on a model: an admin screen
/// editing several models the same way, an import placing
/// translations as it creates rows.
///
/// The provider registers one `TranslationDefaults` built from
/// [`LocalizationConfig`]; inject it where you need it. Models do
/// not use this service: their options carry their own settings, so
/// two models can fall back differently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslationDefaults {
    fallback_locale: String,
    max_value_bytes: usize,
    max_locales_per_field: usize,
}

impl Default for TranslationDefaults {
    fn default() -> Self {
        Self {
            fallback_locale: "en".to_owned(),
            max_value_bytes: DEFAULT_MAX_VALUE_BYTES,
            max_locales_per_field: DEFAULT_MAX_LOCALES_PER_FIELD,
        }
    }
}

impl TranslationDefaults {
    /// A service with the given defaults. An empty `fallback_locale`
    /// means no fallback locale (parents still apply).
    #[must_use]
    pub fn new(
        fallback_locale: impl Into<String>,
        max_value_bytes: usize,
        max_locales_per_field: usize,
    ) -> Self {
        Self {
            fallback_locale: fallback_locale.into(),
            max_value_bytes,
            max_locales_per_field,
        }
    }

    /// A service built from the package configuration.
    #[must_use]
    pub fn from_config(config: &LocalizationConfig) -> Self {
        Self::new(
            config.translatable_fallback_locale.clone(),
            config.translatable_max_value_bytes,
            config.translatable_max_locales,
        )
    }

    /// The configured fallback locale, possibly empty.
    #[must_use]
    pub fn fallback_locale(&self) -> &str {
        &self.fallback_locale
    }

    /// Options for model `M` carrying this service's defaults. Add
    /// fields with `.field(..)` on the result.
    ///
    /// # Errors
    ///
    /// Fails when the configured fallback locale is not a valid
    /// locale, so a configuration typo surfaces instead of silently
    /// changing reads.
    pub fn options<M: Model>(&self) -> LocalizationResult<TranslatableOptions<M>> {
        if self.max_value_bytes == 0 || self.max_locales_per_field == 0 {
            return Err(LocalizationError::InvalidConfiguration(
                "translation default caps must not be 0; check the configuration".to_owned(),
            ));
        }
        let chain = if self.fallback_locale.is_empty() {
            FallbackChain::new()
        } else {
            FallbackChain::to(&self.fallback_locale)?
        };
        Ok(TranslatableOptions::create()
            .fallback_chain(chain)
            .max_value_bytes(self.max_value_bytes)
            .max_locales_per_field(self.max_locales_per_field))
    }
}
