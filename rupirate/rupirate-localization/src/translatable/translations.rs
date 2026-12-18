//! [`Translations`], the per-model accessor: get, set, and forget
//! translations by attribute and locale, in memory, then persist
//! with [`Translations::save`].

use std::collections::BTreeMap;

use laravel::db::{Json, Values};
use laravel::model::Model;

use super::options::{TranslatableOptions, TranslatedField, TranslationMap};
use crate::error::{LocalizationError, LocalizationResult};
use crate::locale::Locale;

/// The translations of one model, borrowed mutably.
///
/// Get one from [`Translatable::translations`](crate::Translatable::translations).
/// Reads and writes here are in memory; nothing reaches the database
/// until [`save`](Self::save) (or until you persist the model
/// through the normal update API, which writes the JSON columns as
/// they stand). Writes validate before they apply: an invalid
/// locale, an undeclared attribute, or an oversized value changes
/// nothing.
///
/// ```ignore
/// let mut translations = post.translations();
/// translations.set("title", "pt-BR", "Ola")?;
/// assert_eq!(translations.get("title", "pt")?, None);
/// translations.save().await?;
/// ```
pub struct Translations<'a, M: Model> {
    model: &'a mut M,
    options: TranslatableOptions<M>,
}

impl<'a, M: Model> Translations<'a, M> {
    pub(crate) fn new(model: &'a mut M, options: TranslatableOptions<M>) -> Self {
        Self { model, options }
    }

    /// The options this accessor validates against.
    #[must_use]
    pub fn options(&self) -> &TranslatableOptions<M> {
        &self.options
    }

    /// The model, for reading other fields while the accessor is
    /// alive.
    #[must_use]
    pub fn model(&self) -> &M {
        self.model
    }

    /// The translation of `attribute` for `locale`, following the
    /// fallback chain: the exact locale, its parents, then the
    /// declared fallbacks. `None` when no locale in the chain has a
    /// non-empty translation. An empty stored string counts as
    /// missing here, so a blank translation falls back instead of
    /// rendering blank; use [`get_exact`](Self::get_exact) to see
    /// the stored value as it stands.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    pub fn get(&self, attribute: &str, locale: &str) -> LocalizationResult<Option<&str>> {
        let field = self.options.field_named(attribute)?;
        let locale = Locale::parse(locale)?;
        Ok(get_with_fallback(self.model, &self.options, field, &locale))
    }

    /// The translation stored for exactly `locale`: no parents, no
    /// fallback chain, and an empty string is returned as stored.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    pub fn get_exact(&self, attribute: &str, locale: &str) -> LocalizationResult<Option<&str>> {
        let field = self.options.field_named(attribute)?;
        let locale = Locale::parse(locale)?;
        Ok(lookup(map_of(self.model, field), &locale))
    }

    /// The translation for `locale` with fallback, or `default`
    /// when the chain finds nothing.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    pub fn get_or<'b>(
        &'b self,
        attribute: &str,
        locale: &str,
        default: &'b str,
    ) -> LocalizationResult<&'b str> {
        Ok(self.get(attribute, locale)?.unwrap_or(default))
    }

    /// Whether `attribute` has a non-empty translation reachable
    /// from `locale` through the fallback chain.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    pub fn has(&self, attribute: &str, locale: &str) -> LocalizationResult<bool> {
        Ok(self.get(attribute, locale)?.is_some())
    }

    /// Whether exactly `locale` is stored for `attribute`, even as
    /// an empty string.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    pub fn has_exact(&self, attribute: &str, locale: &str) -> LocalizationResult<bool> {
        Ok(self.get_exact(attribute, locale)?.is_some())
    }

    /// Every stored translation of `attribute`, keyed by normalized
    /// locale. Stored keys that are not valid locales are left out:
    /// they are data that bypassed this package, and
    /// [`validate`](Self::validate) reports them.
    ///
    /// # Errors
    ///
    /// Fails on an undeclared attribute.
    pub fn all(&self, attribute: &str) -> LocalizationResult<BTreeMap<String, String>> {
        let field = self.options.field_named(attribute)?;
        Ok(normalized_map(map_of(self.model, field)))
    }

    /// The locales stored for `attribute`, normalized and sorted.
    ///
    /// # Errors
    ///
    /// Fails on an undeclared attribute.
    pub fn locales(&self, attribute: &str) -> LocalizationResult<Vec<Locale>> {
        Ok(self
            .all(attribute)?
            .keys()
            .filter_map(|key| Locale::parse(key).ok())
            .collect())
    }

    /// Which of `locales` have no exact non-empty translation for
    /// `attribute`: the completeness check behind a translation
    /// dashboard. Fallback does not count here; a `pt-BR` reader
    /// served by `pt` still shows `pt-BR` as missing, which is the
    /// point of the report.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale in the list or an undeclared
    /// attribute.
    pub fn missing_locales(
        &self,
        attribute: &str,
        locales: &[&str],
    ) -> LocalizationResult<Vec<Locale>> {
        if locales.len() > super::query::MAX_QUERY_LOCALES {
            return Err(LocalizationError::InvalidConfiguration(format!(
                "at most {} locales may be checked at once",
                super::query::MAX_QUERY_LOCALES
            )));
        }
        let field = self.options.field_named(attribute)?;
        let map = map_of(self.model, field);
        let mut missing = Vec::new();
        for raw in locales {
            let locale = Locale::parse(raw)?;
            match lookup(map, &locale) {
                Some(value) if !value.is_empty() => {}
                _ => {
                    if !missing.contains(&locale) {
                        missing.push(locale);
                    }
                }
            }
        }
        Ok(missing)
    }

    /// Every declared attribute resolved for `locale` through the
    /// fallback chain: the shape an API response or a template
    /// wants. Attributes with no reachable translation map to
    /// `None`.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale.
    pub fn for_locale(
        &self,
        locale: &str,
    ) -> LocalizationResult<BTreeMap<&'static str, Option<String>>> {
        self.options.validate()?;
        let locale = Locale::parse(locale)?;
        let mut resolved = BTreeMap::new();
        for field in self.options.fields() {
            let value =
                get_with_fallback(self.model, &self.options, *field, &locale).map(str::to_owned);
            resolved.insert(field.name(), value);
        }
        Ok(resolved)
    }

    /// Set the translation of `attribute` for `locale`, in memory.
    /// The locale is normalized before storage, and any stored key
    /// that names the same locale under different casing is
    /// replaced, so a field never holds both `en` and `EN`.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale, an undeclared attribute, a value
    /// over the byte cap or carrying a NUL byte, or a write that
    /// would pass the per-field locale cap. Nothing changes on
    /// failure.
    pub fn set(&mut self, attribute: &str, locale: &str, value: &str) -> LocalizationResult<()> {
        self.set_many(attribute, [(locale, value)])
    }

    /// Set several locales of one attribute at once, atomically:
    /// every entry validates before any applies, so a batch with
    /// one bad locale writes nothing.
    ///
    /// # Errors
    ///
    /// Fails the same way [`set`](Self::set) does, and on a locale
    /// named twice in the batch.
    pub fn set_many<'b>(
        &mut self,
        attribute: &str,
        entries: impl IntoIterator<Item = (&'b str, &'b str)>,
    ) -> LocalizationResult<()> {
        let field = self.options.field_named(attribute)?;
        let mut parsed: Vec<(Locale, String)> = Vec::new();
        for (raw_locale, value) in entries {
            let locale = Locale::parse(raw_locale)?;
            check_value(&self.options, attribute, value)?;
            if parsed.iter().any(|(seen, _)| *seen == locale) {
                return Err(LocalizationError::DuplicateLocale {
                    locale: locale.to_string(),
                });
            }
            parsed.push((locale, value.to_owned()));
            // Bound the batch while it is read: distinct entries
            // past the cap can never fit, so a hostile iterator
            // cannot grow memory (or the duplicate scan) without
            // limit before the cap check below.
            if parsed.len() > self.options.locale_cap() {
                return Err(LocalizationError::TooManyLocales {
                    attribute: attribute.to_owned(),
                    given: parsed.len(),
                    max: self.options.locale_cap(),
                });
            }
        }
        // The cap counts the locales the field would hold after the
        // write, with same-locale keys under other casings merged.
        // Count raw stored keys too: garbage keys that bypassed
        // this package still occupy the column, so they count
        // against the cap instead of letting a write grow past it.
        let mut resulting: Vec<String> = map_of(self.model, field)
            .keys()
            .map(|key| {
                Locale::parse(key)
                    .map(|locale| locale.to_string())
                    .unwrap_or_else(|_| key.clone())
            })
            .collect();
        resulting.sort();
        resulting.dedup();
        for (locale, _) in &parsed {
            let key = locale.to_string();
            if !resulting.contains(&key) {
                resulting.push(key);
            }
        }
        if resulting.len() > self.options.locale_cap() {
            return Err(LocalizationError::TooManyLocales {
                attribute: attribute.to_owned(),
                given: resulting.len(),
                max: self.options.locale_cap(),
            });
        }
        let map = map_of_mut(self.model, field);
        for (locale, value) in parsed {
            remove_locale(map, &locale);
            map.insert(locale.to_string(), value);
        }
        Ok(())
    }

    /// Replace every translation of `attribute` with `entries`,
    /// atomically. Upstream's `setTranslations`.
    ///
    /// # Errors
    ///
    /// Fails the same way [`set_many`](Self::set_many) does.
    /// Nothing changes on failure.
    pub fn replace<'b>(
        &mut self,
        attribute: &str,
        entries: impl IntoIterator<Item = (&'b str, &'b str)>,
    ) -> LocalizationResult<()> {
        let field = self.options.field_named(attribute)?;
        let mut parsed: Vec<(Locale, String)> = Vec::new();
        for (raw_locale, value) in entries {
            let locale = Locale::parse(raw_locale)?;
            check_value(&self.options, attribute, value)?;
            if parsed.iter().any(|(seen, _)| *seen == locale) {
                return Err(LocalizationError::DuplicateLocale {
                    locale: locale.to_string(),
                });
            }
            parsed.push((locale, value.to_owned()));
            if parsed.len() > self.options.locale_cap() {
                return Err(LocalizationError::TooManyLocales {
                    attribute: attribute.to_owned(),
                    given: parsed.len(),
                    max: self.options.locale_cap(),
                });
            }
        }
        if parsed.len() > self.options.locale_cap() {
            return Err(LocalizationError::TooManyLocales {
                attribute: attribute.to_owned(),
                given: parsed.len(),
                max: self.options.locale_cap(),
            });
        }
        let map = map_of_mut(self.model, field);
        map.clear();
        for (locale, value) in parsed {
            map.insert(locale.to_string(), value);
        }
        Ok(())
    }

    /// Remove the translation of `attribute` for exactly `locale`.
    /// Returns whether one was stored. Parent and fallback locales
    /// are untouched.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale or an undeclared attribute.
    pub fn forget(&mut self, attribute: &str, locale: &str) -> LocalizationResult<bool> {
        let field = self.options.field_named(attribute)?;
        let locale = Locale::parse(locale)?;
        Ok(remove_locale(map_of_mut(self.model, field), &locale))
    }

    /// Remove every translation of `attribute`. Returns how many
    /// locales were stored.
    ///
    /// # Errors
    ///
    /// Fails on an undeclared attribute.
    pub fn forget_all(&mut self, attribute: &str) -> LocalizationResult<usize> {
        let field = self.options.field_named(attribute)?;
        let map = map_of_mut(self.model, field);
        let count = map.len();
        map.clear();
        Ok(count)
    }

    /// Remove `locale` from every declared attribute: retiring a
    /// language from one row. Returns how many attributes held it.
    ///
    /// # Errors
    ///
    /// Fails on an invalid locale.
    pub fn forget_locale(&mut self, locale: &str) -> LocalizationResult<usize> {
        self.options.validate()?;
        let locale = Locale::parse(locale)?;
        let mut removed = 0;
        for field in self.options.fields().to_vec() {
            if remove_locale(map_of_mut(self.model, field), &locale) {
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// Check the stored data of every declared field: keys are
    /// valid locales, values are within the caps, no field holds
    /// more locales than allowed. Call this from an `updating` hook
    /// to refuse rows whose JSON was written around this package.
    ///
    /// # Errors
    ///
    /// Fails with
    /// [`InvalidStoredData`](LocalizationError::InvalidStoredData)
    /// naming the first problem found.
    pub fn validate(&self) -> LocalizationResult<()> {
        validate_model(self.model, &self.options)
    }

    /// Persist every declared field's translations to the row, by
    /// key, in one update. Only the declared JSON columns are
    /// written; other fields on the model are untouched, and no
    /// model hooks run (this is a query update, the same as the
    /// framework's mass update). `updated_at` is set by the
    /// framework when the model has one.
    ///
    /// # Errors
    ///
    /// Fails when the stored data is invalid, when the row no
    /// longer exists, or when the query fails.
    pub async fn save(&mut self) -> LocalizationResult<()> {
        self.validate()?;
        let mut values = Values::new();
        for field in self.options.fields() {
            // Canonicalize keys on the way out, so a row written
            // around this package comes back with normalized keys.
            let canonical = normalized_map(map_of(self.model, *field));
            values = values.set(field.name(), Json(canonical));
        }
        let key = M::META.key.get(self.model).clone();
        let changed = laravel::model::__query::<M>()
            .filter(M::META.key.eq(key.clone()))
            .update_values(values)
            .await?;
        if changed == 0 {
            // Some drivers report 0 for an update that writes the
            // values already stored, so confirm the row is really
            // gone before refusing.
            let exists = laravel::model::__query::<M>()
                .filter(M::META.key.eq(key.clone()))
                .first()
                .await?
                .is_some();
            if !exists {
                return Err(LocalizationError::RowMissing {
                    key: key.to_string(),
                });
            }
        }
        // Keep the in-memory model in step with what was written.
        for field in self.options.fields().to_vec() {
            let canonical = normalized_map(map_of(self.model, field));
            *map_of_mut(self.model, field) = canonical;
        }
        Ok(())
    }
}

/// The stored-data checks behind [`Translations::validate`], shared
/// with the trait's read-only entry point.
pub(crate) fn validate_model<M: Model>(
    model: &M,
    options: &TranslatableOptions<M>,
) -> LocalizationResult<()> {
    options.validate()?;
    for field in options.fields() {
        let map = map_of(model, *field);
        if map.len() > options.locale_cap() {
            return Err(LocalizationError::InvalidStoredData(format!(
                "`{}` holds {} locales; at most {} are allowed",
                field.name(),
                map.len(),
                options.locale_cap()
            )));
        }
        let mut seen: Vec<String> = Vec::new();
        for (key, value) in map {
            if let Ok(locale) = Locale::parse(key) {
                let normalized = locale.to_string();
                if seen.contains(&normalized) {
                    return Err(LocalizationError::InvalidStoredData(format!(
                        "`{}` holds locale `{normalized}` under more than one key",
                        field.name()
                    )));
                }
                seen.push(normalized);
            }
            if Locale::parse(key).is_err() {
                return Err(LocalizationError::InvalidStoredData(format!(
                    "`{}` holds the invalid locale key `{}`",
                    field.name(),
                    key.chars().take(64).collect::<String>()
                )));
            }
            if value.len() > options.value_byte_cap() || value.contains('\0') {
                return Err(LocalizationError::InvalidStoredData(format!(
                    "the `{}` translation for `{key}` is over the value cap",
                    field.name()
                )));
            }
        }
    }
    Ok(())
}

pub(crate) fn map_of<M: Model>(model: &M, field: TranslatedField<M>) -> &TranslationMap {
    &field.column().get(model).0
}

pub(crate) fn map_of_mut<M: Model>(
    model: &mut M,
    field: TranslatedField<M>,
) -> &mut TranslationMap {
    &mut field.column().__get_mut(model).0
}

/// The stored value for exactly `locale`, matching keys by parsed
/// equality so a stored `EN` answers a read for `en`.
pub(crate) fn lookup<'m>(map: &'m TranslationMap, locale: &Locale) -> Option<&'m str> {
    if let Some(value) = map.get(locale.as_str()) {
        return Some(value);
    }
    map.iter()
        .find(|(key, _)| Locale::parse(key).ok().as_ref() == Some(locale))
        .map(|(_, value)| value.as_str())
}

/// The fallback-resolved value: first non-empty translation along
/// the chain.
pub(crate) fn get_with_fallback<'m, M: Model>(
    model: &'m M,
    options: &TranslatableOptions<M>,
    field: TranslatedField<M>,
    locale: &Locale,
) -> Option<&'m str> {
    let map = map_of(model, field);
    for candidate in options.fallback().resolve(locale) {
        if let Some(value) = lookup(map, &candidate) {
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

/// The map with keys normalized and invalid keys dropped. When two
/// stored keys name one locale (`en` and `EN`), the exact
/// normalized key wins, matching [`lookup`].
pub(crate) fn normalized_map(map: &TranslationMap) -> TranslationMap {
    let mut normalized = TranslationMap::new();
    // Two passes: exact keys first, so they win over casing variants.
    for pass in 0..2 {
        for (key, value) in map {
            if let Ok(locale) = Locale::parse(key) {
                let exact = key == locale.as_str();
                if (pass == 0) == exact {
                    normalized
                        .entry(locale.to_string())
                        .or_insert_with(|| value.clone());
                }
            }
        }
    }
    normalized
}

/// Remove every key naming `locale`, under any casing. Returns
/// whether anything was removed.
fn remove_locale(map: &mut TranslationMap, locale: &Locale) -> bool {
    let before = map.len();
    map.retain(|key, _| Locale::parse(key).ok().as_ref() != Some(locale));
    map.len() != before
}

fn check_value<M: Model>(
    options: &TranslatableOptions<M>,
    attribute: &str,
    value: &str,
) -> LocalizationResult<()> {
    if value.len() > options.value_byte_cap() || value.contains('\0') {
        return Err(LocalizationError::ValueTooLarge {
            attribute: attribute.to_owned(),
            bytes: value.len(),
            max: options.value_byte_cap(),
        });
    }
    Ok(())
}
