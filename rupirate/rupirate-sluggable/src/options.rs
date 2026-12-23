//! Per-model slug rules: where the slug comes from, where it goes,
//! and when it is generated.

use std::sync::Arc;

use laravel::db::Condition;
use laravel::model::{Changes, Column, Draft, Model};

use crate::reserved::ReservedWords;
use crate::scope::SlugScope;
use crate::slugifier::Slugifier;
use crate::slugs::{unique_slug, validate_custom_slug, validate_model_column};

/// The column a slug is saved to: a `String` column, or an
/// `Option<String>` column when a missing slug must differ from an
/// empty one.
pub trait SlugDestination<M: Model>: Copy + Send + Sync + 'static {
    /// The destination column's name.
    fn column_name(&self) -> &'static str;
    /// The slug currently on the model, if any.
    fn get<'a>(&self, model: &'a M) -> Option<&'a str>;
    /// Save `slug` on the model.
    fn set(&self, model: &mut M, slug: String);
    /// The slug a create is about to insert, if it sets one.
    fn get_draft(&self, draft: &Draft<M>) -> Option<String>;
    /// Save `slug` into a create's draft.
    fn set_draft(&self, draft: &mut Draft<M>, slug: String);
    /// Whether an update changed the destination column.
    fn changed(&self, changes: &Changes<M>) -> bool;
    /// Whether the model already carries a slug worth protecting
    /// from overwrite. An empty `String` slug counts as missing; an
    /// `Option<String>` slug counts as present whenever it is
    /// `Some`, even `Some("")`.
    fn is_present(&self, model: &M) -> bool;
    /// Whether a create's draft already carries a slug worth
    /// protecting from overwrite.
    fn is_present_draft(&self, draft: &Draft<M>) -> bool;
}

impl<M: Model> SlugDestination<M> for Column<M, String> {
    fn column_name(&self) -> &'static str {
        self.name()
    }

    fn get<'a>(&self, model: &'a M) -> Option<&'a str> {
        // `Column::get`/`__get_mut` are the framework's accessors for
        // a typed column. They are hidden from the docs because
        // application code reads fields directly, but a generic
        // package has no field to read.
        let value = self.get(model);
        (!value.is_empty()).then_some(value.as_str())
    }

    fn set(&self, model: &mut M, slug: String) {
        *self.__get_mut(model) = slug;
    }

    fn get_draft(&self, draft: &Draft<M>) -> Option<String> {
        draft.get(*self).cloned()
    }

    fn set_draft(&self, draft: &mut Draft<M>, slug: String) {
        draft.set(*self, slug);
    }

    fn changed(&self, changes: &Changes<M>) -> bool {
        changes.has(*self)
    }

    fn is_present(&self, model: &M) -> bool {
        !self.get(model).trim().is_empty()
    }

    fn is_present_draft(&self, draft: &Draft<M>) -> bool {
        draft.get(*self).is_some_and(|slug| !slug.trim().is_empty())
    }
}

impl<M: Model> SlugDestination<M> for Column<M, Option<String>> {
    fn column_name(&self) -> &'static str {
        self.name()
    }

    fn get<'a>(&self, model: &'a M) -> Option<&'a str> {
        self.get(model).as_deref().filter(|slug| !slug.is_empty())
    }

    fn set(&self, model: &mut M, slug: String) {
        *self.__get_mut(model) = Some(slug);
    }

    fn get_draft(&self, draft: &Draft<M>) -> Option<String> {
        draft.get(*self).cloned().flatten()
    }

    fn set_draft(&self, draft: &mut Draft<M>, slug: String) {
        draft.set(*self, Some(slug));
    }

    fn changed(&self, changes: &Changes<M>) -> bool {
        changes.has(*self)
    }

    fn is_present(&self, model: &M) -> bool {
        self.get(model).is_some()
    }

    fn is_present_draft(&self, draft: &Draft<M>) -> bool {
        draft.get(*self).is_some_and(Option::is_some)
    }
}

/// A column a slug can be generated from.
pub trait SlugSource<M: Model>: Copy + Send + Sync + 'static {
    /// The source column's name.
    fn column_name(&self) -> &'static str;
    /// The source value on a model, if it has one.
    fn value(&self, model: &M) -> Option<String>;
    /// The source value in a create's draft, if the create sets it.
    fn draft_value(&self, draft: &Draft<M>) -> Option<String>;
}

impl<M: Model> SlugSource<M> for Column<M, String> {
    fn column_name(&self) -> &'static str {
        self.name()
    }

    fn value(&self, model: &M) -> Option<String> {
        Some(self.get(model).clone())
    }

    fn draft_value(&self, draft: &Draft<M>) -> Option<String> {
        draft.get(*self).cloned()
    }
}

impl<M: Model> SlugSource<M> for Column<M, Option<String>> {
    fn column_name(&self) -> &'static str {
        self.name()
    }

    fn value(&self, model: &M) -> Option<String> {
        self.get(model).clone()
    }

    fn draft_value(&self, draft: &Draft<M>) -> Option<String> {
        draft.get(*self).cloned().flatten()
    }
}

/// The pending values of the row being saved, for custom source and
/// skip callbacks. The same view works on create (values from the
/// draft) and on update (values from the model), so one callback
/// covers both.
pub struct SourceFields<'a, M: Model> {
    inner: FieldsInner<'a, M>,
}

enum FieldsInner<'a, M: Model> {
    Draft(&'a Draft<M>),
    Model(&'a M),
}

impl<'a, M: Model> SourceFields<'a, M> {
    pub(crate) fn draft(draft: &'a Draft<M>) -> Self {
        Self {
            inner: FieldsInner::Draft(draft),
        }
    }

    pub(crate) fn model(model: &'a M) -> Self {
        Self {
            inner: FieldsInner::Model(model),
        }
    }

    /// The pending value of `column`, or `None` when a create does
    /// not set it or an `Option` column is `None`.
    #[must_use]
    pub fn get<S: SlugSource<M>>(&self, column: S) -> Option<String> {
        match self.inner {
            FieldsInner::Draft(draft) => column.draft_value(draft),
            FieldsInner::Model(model) => column.value(model),
        }
    }
}

/// One source column, stored as its name plus a reader over the
/// pending values, so `String` and `Option<String>` columns share
/// one list.
type SourceReader<M> = Arc<dyn Fn(&SourceFields<'_, M>) -> Option<String> + Send + Sync>;

struct SourceRule<M: Model> {
    name: &'static str,
    value: SourceReader<M>,
}

impl<M: Model> SourceRule<M> {
    fn column_name(&self) -> &'static str {
        self.name
    }

    fn value(&self, fields: &SourceFields<'_, M>) -> Option<String> {
        (self.value)(fields)
    }
}

type SourceCallback<M> = Arc<dyn Fn(&SourceFields<'_, M>) -> String + Send + Sync>;
type SkipCallback<M> = Arc<dyn Fn(&SourceFields<'_, M>) -> bool + Send + Sync>;

/// The slug rules for one model.
///
/// Build them in the model's [`Sluggable::slug_options`]
/// (crate::Sluggable::slug_options) and call
/// [`SlugOptions::creating`] and [`SlugOptions::updating`] from the
/// model's `Hooks`:
///
/// ```ignore
/// impl Sluggable for Post {
///     type Destination = Column<Post, String>;
///
///     fn slug_options() -> SlugOptions<Self, Self::Destination> {
///         SlugOptions::create(Post::slug)
///             .generate_slugs_from(Post::title)
///     }
/// }
///
/// impl Hooks for Post {
///     async fn creating(post: &mut Draft<Self>) -> laravel::Result<()> {
///         Post::slug_options().creating(post).await
///     }
///
///     async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
///         Post::slug_options().updating(self, changes).await
///     }
/// }
/// ```
///
/// The defaults: slugs are generated on create from the source
/// columns, made unique across the table with `-2`, `-3` suffixes,
/// reserved route words (`admin`, `login`, ...) are refused, accents
/// are transliterated, and slugs are capped at 250 characters. An
/// update does not regenerate the slug unless you ask for it with
/// [`SlugOptions::generate_slugs_on_update`], so URLs stay stable
/// when a title is edited. A slug you set yourself is kept as typed
/// and only made unique.
pub struct SlugOptions<M: Model, D: SlugDestination<M>> {
    destination: D,
    sources: Vec<SourceRule<M>>,
    source_callback: Option<SourceCallback<M>>,
    skip_callback: Option<SkipCallback<M>>,
    slugifier: Slugifier,
    reserved: ReservedWords,
    extra_reserved: Vec<String>,
    scope: Option<SlugScope<M>>,
    generate_on_create: bool,
    generate_on_update: bool,
    prevent_overwrite: bool,
    allow_duplicates: bool,
    fallback: Option<Option<String>>,
}

impl<M: Model, D: SlugDestination<M>> SlugOptions<M, D> {
    /// Slug rules saving to `destination`, such as `Post::slug`.
    /// Add at least one source with
    /// [`SlugOptions::generate_slugs_from`] or
    /// [`SlugOptions::generate_slugs_using`].
    #[must_use]
    pub fn create(destination: D) -> Self {
        Self {
            destination,
            sources: Vec::new(),
            source_callback: None,
            skip_callback: None,
            slugifier: Slugifier::default(),
            reserved: ReservedWords::defaults(),
            extra_reserved: Vec::new(),
            scope: None,
            generate_on_create: true,
            generate_on_update: false,
            prevent_overwrite: false,
            allow_duplicates: false,
            fallback: None,
        }
    }

    /// Generate slugs from `column`. Call it once per source column;
    /// the values are joined with a space in call order, so
    /// `first_name` then `last_name` slugs `Ada Lovelace` to
    /// `ada-lovelace`. A source column a create does not set, or an
    /// `Option` column that is `None`, contributes nothing.
    #[must_use]
    pub fn generate_slugs_from<S: SlugSource<M>>(mut self, column: S) -> Self {
        self.sources.push(SourceRule {
            name: column.column_name(),
            value: Arc::new(move |fields| fields.get(column)),
        });
        self
    }

    /// Generate slugs from a callback over the pending values,
    /// instead of plain columns:
    ///
    /// ```ignore
    /// .generate_slugs_using(|fields| {
    ///     format!(
    ///         "{} {}",
    ///         fields.get(Post::title).unwrap_or_default(),
    ///         fields.get(Post::subtitle).unwrap_or_default(),
    ///     )
    /// })
    /// ```
    ///
    /// The callback replaces the source columns. On update with
    /// [`SlugOptions::generate_slugs_on_update`], the slug
    /// regenerates on every update, because the package cannot tell
    /// which columns the callback read.
    #[must_use]
    pub fn generate_slugs_using(
        mut self,
        callback: impl Fn(&SourceFields<'_, M>) -> String + Send + Sync + 'static,
    ) -> Self {
        self.source_callback = Some(Arc::new(callback));
        self
    }

    /// Join slug words with `separator` (`-`, `_`, or `.`) instead
    /// of `-`. The uniqueness suffix uses the same separator.
    #[must_use]
    pub fn using_separator(mut self, separator: impl Into<String>) -> Self {
        self.slugifier = self.slugifier.with_separator(separator);
        self
    }

    /// Cap slugs at `max_length` characters, suffix included. The
    /// default is 250. `0` means the default cap, never unlimited.
    #[must_use]
    pub fn slugs_should_be_no_longer_than(mut self, max_length: usize) -> Self {
        self.slugifier = self.slugifier.with_max_length(max_length);
        self
    }

    /// Keep accents instead of transliterating them (`café` stays
    /// `café`).
    #[must_use]
    pub fn without_transliteration(mut self) -> Self {
        self.slugifier = self.slugifier.without_transliteration();
        self
    }

    /// Allow duplicate slugs: no uniqueness check and no suffixes.
    /// Reserved words are still refused and suffixed.
    #[must_use]
    pub fn allow_duplicate_slugs(mut self) -> Self {
        self.allow_duplicates = true;
        self
    }

    /// Never overwrite a slug that is already there. Generation is
    /// skipped whenever the destination carries a value, even when
    /// the source changed. A slug you set yourself in the same save
    /// is still made unique.
    #[must_use]
    pub fn prevent_overwrite(mut self) -> Self {
        self.prevent_overwrite = true;
        self
    }

    /// Do not generate a slug on create. A slug set on the create
    /// itself is still made unique and checked against reserved
    /// words.
    #[must_use]
    pub fn do_not_generate_slugs_on_create(mut self) -> Self {
        self.generate_on_create = false;
        self
    }

    /// Regenerate the slug on update when a source column changed.
    /// Off by default, so editing a title keeps the URL stable.
    /// Clearing the slug on an update always regenerates it.
    #[must_use]
    pub fn generate_slugs_on_update(mut self) -> Self {
        self.generate_on_update = true;
        self
    }

    /// Do not regenerate the slug on update. This is the default;
    /// call it to say so explicitly. A slug you set yourself on the
    /// update is still made unique.
    #[must_use]
    pub fn do_not_generate_slugs_on_update(mut self) -> Self {
        self.generate_on_update = false;
        self
    }

    /// Skip generation for saves where `callback` returns true, for
    /// example drafts that are not published yet. The callback sees
    /// the pending values. A slug set explicitly in a skipped save
    /// is left exactly as typed, with no uniqueness check.
    #[must_use]
    pub fn skip_generate_when(
        mut self,
        callback: impl Fn(&SourceFields<'_, M>) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.skip_callback = Some(Arc::new(callback));
        self
    }

    /// Replace the reserved words with `reserved`.
    #[must_use]
    pub fn reserved_words(mut self, reserved: ReservedWords) -> Self {
        self.reserved = reserved;
        self
    }

    /// Reserve extra words on top of the defaults. Each word is
    /// slugified first, so `"Admin Panel"` reserves `admin-panel`.
    /// Words that slugify to nothing are ignored. The words are
    /// slugified when the slug is generated, with the separator the
    /// options end up with, so calling this before
    /// [`SlugOptions::using_separator`] reserves the same words as
    /// calling it after.
    #[must_use]
    pub fn reserve(mut self, words: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        self.extra_reserved
            .extend(words.into_iter().map(|word| word.as_ref().to_owned()));
        self
    }

    /// The reserved words in force: the configured set plus the
    /// extra words slugified with the final separator.
    fn effective_reserved(&self) -> laravel::Result<ReservedWords> {
        // Slugify the whole set with the final separator, not just
        // the extras: the dotted defaults (`robots.txt`) and words
        // reserved as text must reserve the form generation
        // actually produces (`robotstxt` with a `_` separator).
        self.reserved
            .slugified(&self.slugifier)?
            .reserve_slugified(&self.slugifier, self.extra_reserved.iter())
    }

    /// Stop reserving `word`, for example to hand out `about` as a
    /// page slug.
    #[must_use]
    pub fn allow_reserved(mut self, word: &str) -> Self {
        self.reserved = self.reserved.allow(word);
        // An extra word reserved earlier that slugifies to `word`
        // is allowed back too, so call order does not matter.
        let slugifier = self.slugifier.clone();
        self.extra_reserved.retain(|extra| {
            slugifier
                .slugify(extra)
                .map_or(true, |slug| slug != word.to_lowercase())
        });
        self
    }

    /// Make slugs unique only within `scope`, such as one tenant,
    /// instead of across the whole table. Pair it with a unique
    /// index on the scope columns plus the slug column.
    #[must_use]
    pub fn unique_within(mut self, scope: SlugScope<M>) -> Self {
        self.scope = Some(scope);
        self
    }

    /// Use `fallback` as the slug source when the real source
    /// slugifies to nothing (a title of `"!!!"`, say). The fallback
    /// is slugified and made unique like any slug. Without this,
    /// the model's morph name is the fallback (`post`, `post-2`,
    /// ...), so a slug is never empty.
    #[must_use]
    pub fn fallback_slug(mut self, fallback: impl Into<String>) -> Self {
        self.fallback = Some(Some(fallback.into()));
        self
    }

    /// Fail the save when the source slugifies to nothing, instead
    /// of using a fallback slug.
    #[must_use]
    pub fn no_fallback(mut self) -> Self {
        self.fallback = Some(None);
        self
    }

    /// The destination column's name.
    #[must_use]
    pub fn destination_column(&self) -> &'static str {
        self.destination.column_name()
    }

    /// The destination column itself.
    #[must_use]
    pub fn destination(&self) -> D {
        self.destination
    }

    /// The slugifier these options use.
    #[must_use]
    pub fn slugifier(&self) -> &Slugifier {
        &self.slugifier
    }

    /// Check the options: a valid separator, a destination and
    /// sources that are real columns of the model, and at least one
    /// source. Saving runs this check first; call it yourself to
    /// fail at boot instead.
    ///
    /// # Errors
    ///
    /// Fails with a message naming the problem.
    pub fn validate(&self) -> laravel::Result<()> {
        self.slugifier.validate()?;
        validate_model_column::<M>(self.destination.column_name())?;
        for source in &self.sources {
            validate_model_column::<M>(source.column_name())?;
        }
        if let Some(scope) = &self.scope {
            for column in scope.columns() {
                validate_model_column::<M>(column)?;
            }
        }
        if self.sources.is_empty() && self.source_callback.is_none() {
            return Err(laravel::Error::msg(format!(
                "slug options for model `{}` have no source: \
                 call generate_slugs_from or generate_slugs_using",
                M::META.name
            )));
        }
        Ok(())
    }

    /// Generate the slug for a create. Call this from the model's
    /// `Hooks::creating`.
    ///
    /// # Errors
    ///
    /// Fails when the options are invalid, the source slugifies to
    /// nothing and no fallback is allowed, no unique slug is free,
    /// or the uniqueness query fails. An error stops the insert.
    pub async fn creating(&self, draft: &mut Draft<M>) -> laravel::Result<()> {
        self.validate()?;
        let fields = SourceFields::draft(draft);
        if self.skips(&fields) {
            return Ok(());
        }
        let scope = self.scope_conditions_draft(draft)?;
        if let Some(explicit) = self.destination.get_draft(draft) {
            if !explicit.trim().is_empty() {
                let slug = self.uniquify(&explicit, None, &scope).await?;
                self.destination.set_draft(draft, slug);
                return Ok(());
            }
            if self.prevent_overwrite && self.destination.is_present_draft(draft) {
                return Ok(());
            }
        }
        if !self.generate_on_create {
            return Ok(());
        }
        let slug = self.generate(&fields, None, &scope).await?;
        self.destination.set_draft(draft, slug);
        Ok(())
    }

    /// Maintain the slug for an update. Call this from the model's
    /// `Hooks::updating`.
    ///
    /// A slug changed by the update itself is kept as typed and made
    /// unique, ignoring the model's own row. A cleared slug
    /// regenerates from the source. Otherwise the slug regenerates
    /// only when [`SlugOptions::generate_slugs_on_update`] is on and
    /// a source column changed.
    ///
    /// # Errors
    ///
    /// Fails like [`SlugOptions::creating`]. An error stops the
    /// update.
    pub async fn updating(&self, model: &mut M, changes: &Changes<M>) -> laravel::Result<()> {
        self.validate()?;
        let fields = SourceFields::model(model);
        if self.skips(&fields) {
            return Ok(());
        }
        let key = M::META.key.get(model).clone();
        let scope = self.scope_conditions_model(model);
        if self.destination.changed(changes) {
            match self.destination.get(model) {
                Some(explicit) if !explicit.trim().is_empty() => {
                    let explicit = explicit.to_owned();
                    let slug = self.uniquify(&explicit, Some(&key), &scope).await?;
                    self.destination.set(model, slug);
                    return Ok(());
                }
                _ => {
                    // Clearing the slug asks for a fresh one.
                    let slug = self.generate(&fields, Some(&key), &scope).await?;
                    self.destination.set(model, slug);
                    return Ok(());
                }
            }
        }
        if self.prevent_overwrite && self.destination.is_present(model) {
            return Ok(());
        }
        if !self.generate_on_update {
            return Ok(());
        }
        let source_changed = self.source_callback.is_some()
            || self
                .sources
                .iter()
                .any(|source| changes.columns().any(|name| name == source.column_name()));
        if !source_changed {
            return Ok(());
        }
        let slug = self.generate(&fields, Some(&key), &scope).await?;
        self.destination.set(model, slug);
        Ok(())
    }

    /// Force a fresh slug from the source onto `model`, bypassing
    /// the create/update switches, `prevent_overwrite`, and the skip
    /// callback. The model is not saved; persist it with the normal
    /// update API. Returns the slug that was set.
    ///
    /// # Errors
    ///
    /// Fails like [`SlugOptions::creating`].
    pub async fn generate_slug(&self, model: &mut M) -> laravel::Result<String> {
        self.validate()?;
        let fields = SourceFields::model(model);
        let key = M::META.key.get(model).clone();
        let scope = self.scope_conditions_model(model);
        let slug = self.generate(&fields, Some(&key), &scope).await?;
        self.destination.set(model, slug.clone());
        Ok(slug)
    }

    fn skips(&self, fields: &SourceFields<'_, M>) -> bool {
        self.skip_callback
            .as_ref()
            .is_some_and(|callback| callback(fields))
    }

    fn scope_conditions_draft(&self, draft: &Draft<M>) -> laravel::Result<Vec<Condition>> {
        match &self.scope {
            Some(scope) => scope.conditions_for_draft(draft),
            None => Ok(Vec::new()),
        }
    }

    fn scope_conditions_model(&self, model: &M) -> Vec<Condition> {
        match &self.scope {
            Some(scope) => scope.conditions_for_model(model),
            None => Vec::new(),
        }
    }

    /// Slugify the source text and make the result unique.
    async fn generate(
        &self,
        fields: &SourceFields<'_, M>,
        exclude_key: Option<&M::Key>,
        scope: &[Condition],
    ) -> laravel::Result<String> {
        let source = match &self.source_callback {
            Some(callback) => callback(fields),
            None => self
                .sources
                .iter()
                .filter_map(|source| source.value(fields))
                .collect::<Vec<_>>()
                .join(" "),
        };
        let mut slug = self.slugifier.slugify(&source)?;
        if slug.is_empty() {
            slug = self.fallback_slug_text()?;
        }
        self.uniquify(&slug, exclude_key, scope).await
    }

    fn fallback_slug_text(&self) -> laravel::Result<String> {
        let fallback = match &self.fallback {
            None => M::META.morph.to_owned(),
            Some(Some(fallback)) => fallback.clone(),
            Some(None) => {
                return Err(laravel::Error::msg(format!(
                    "slug source for model `{}` slugifies to nothing \
                     and no fallback slug is allowed",
                    M::META.name
                )));
            }
        };
        let slug = self.slugifier.slugify(&fallback)?;
        if slug.is_empty() {
            return Err(laravel::Error::msg(format!(
                "fallback slug `{fallback}` for model `{}` slugifies to nothing",
                M::META.name
            )));
        }
        Ok(slug)
    }

    /// Make `base` unique, or only refuse reserved words when
    /// duplicates are allowed.
    async fn uniquify(
        &self,
        base: &str,
        exclude_key: Option<&M::Key>,
        scope: &[Condition],
    ) -> laravel::Result<String> {
        validate_custom_slug(base)?;
        let reserved = self.effective_reserved()?;
        if self.allow_duplicates {
            let separator = self.slugifier.separator();
            let mut candidate = self.slugifier.truncate(base, self.slugifier.max_length());
            let mut attempt = 2_u32;
            while reserved.contains(&candidate) {
                let suffix = format!("{separator}{attempt}");
                let room = match self.slugifier.max_length() {
                    0 => 0,
                    max if max > suffix.chars().count() => max - suffix.chars().count(),
                    _ => {
                        return Err(laravel::Error::msg(format!(
                            "slug maximum length {} leaves no room for a suffix",
                            self.slugifier.max_length()
                        )));
                    }
                };
                candidate = format!("{}{suffix}", self.slugifier.truncate(base, room));
                attempt += 1;
                if attempt > crate::slugs::MAX_UNIQUE_ATTEMPTS {
                    return Err(laravel::Error::msg(format!("no unreserved slug found")));
                }
            }
            return Ok(candidate);
        }
        unique_slug::<M>(
            &self.slugifier,
            &reserved,
            base,
            self.destination.column_name(),
            exclude_key,
            scope,
        )
        .await
    }
}
