//! [`Tags`], the attach/detach/sync service. Type namespaces live
//! in [`TagTypes`](crate::TagTypes) and subject lookup by tag in
//! [`TaggedQuery`](crate::TaggedQuery); this service is the
//! per-subject side.

use laravel::db;

use crate::config::TagsConfig;
use crate::error::{TagsError, TagsResult};
use crate::store;
use crate::tag::{normalize_name, normalize_type, slugify, Subject, Tag};

/// The tags service: attach, detach, sync, toggle, list, rename,
/// delete.
///
/// Build it from configuration (the provider does), or directly
/// with [`Tags::new`] and the builder-style setters. Every method
/// takes an optional tag type: `None` means the configured default
/// type, `Some("")` means the untyped namespace explicitly, and
/// `Some("category")` names a namespace. Types never leak into
/// each other: syncing one type leaves the subject's other types
/// untouched.
#[derive(Debug, Clone)]
pub struct Tags {
    max_name_chars: usize,
    max_tags_per_subject: usize,
    default_type: String,
}

impl Default for Tags {
    fn default() -> Self {
        Self::new()
    }
}

impl Tags {
    /// A service with the safe defaults: 100-character names, at
    /// most 100 tags of one type per subject, untyped by default.
    #[must_use]
    pub fn new() -> Self {
        Self {
            max_name_chars: 100,
            max_tags_per_subject: 100,
            default_type: String::new(),
        }
    }

    /// Build from the config section, as the provider does.
    /// Out-of-range numbers are clamped to safe bounds rather than
    /// trusted.
    #[must_use]
    pub fn from_config(config: &TagsConfig) -> Self {
        Self {
            max_name_chars: config.max_name_chars.clamp(1, 255) as usize,
            max_tags_per_subject: config.max_tags_per_subject.clamp(1, 1_000) as usize,
            default_type: config.default_type.clone(),
        }
    }

    /// The longest tag name accepted, in characters (clamped to
    /// `1..=255`).
    #[must_use]
    pub fn max_name_chars(mut self, max: usize) -> Self {
        self.max_name_chars = max.clamp(1, 255);
        self
    }

    /// The most tags of one type one subject may hold (clamped to
    /// `1..=1000`).
    #[must_use]
    pub fn max_tags_per_subject(mut self, max: usize) -> Self {
        self.max_tags_per_subject = max.clamp(1, 1_000);
        self
    }

    /// The type calls use when they name none.
    #[must_use]
    pub fn default_type(mut self, tag_type: impl Into<String>) -> Self {
        self.default_type = tag_type.into();
        self
    }

    /// Attach tags to a subject, creating tags that do not exist
    /// yet. Attaching a tag the subject already holds is a no-op,
    /// and its position does not move. New tags append after the
    /// subject's current tags of that type, in the order given.
    /// Returns the subject's tags of that type after the attach,
    /// in position order.
    ///
    /// # Errors
    ///
    /// Fails on an invalid name or type, or when the result would
    /// pass the per-subject cap. Nothing is attached on failure:
    /// every name validates before any tag is created.
    pub async fn attach(
        &self,
        subject: &Subject,
        names: &[&str],
        tag_type: Option<&str>,
    ) -> TagsResult<Vec<Tag>> {
        let tag_type = self.resolve_type(tag_type)?;
        let wanted = self.validate_names(names)?;
        // The cap is checked before any tag is created, so a
        // refused attach leaves no orphan tags behind.
        let current = self.tags_for(subject, Some(&tag_type)).await?;
        let fresh_count = wanted
            .iter()
            .filter(|(_, slug)| !current.iter().any(|held| held.slug == *slug))
            .count();
        if current.len() + fresh_count > self.max_tags_per_subject {
            return Err(TagsError::TooManyTags {
                given: current.len() + fresh_count,
                max: self.max_tags_per_subject,
            });
        }
        let mut tags = Vec::with_capacity(wanted.len());
        for (name, slug) in &wanted {
            tags.push(store::find_or_create(name, slug, &tag_type).await?);
        }
        let (kind, subject_id) = (subject.kind(), subject.id());
        let now = laravel::now().timestamp();
        let wanted_ids: Vec<i64> = tags.iter().map(|tag| tag.id).collect();
        let max_tags = self.max_tags_per_subject;
        db::transaction(async |tx| {
            // Re-read what the subject holds inside the
            // transaction: the cap check above raced with other
            // attaches, and a tag attached concurrently is a
            // no-op here, not a unique-index error.
            let held: Vec<(i64,)> = db::query!(
                tx,
                "SELECT p.tag_id FROM taggables p JOIN tags t ON t.id = p.tag_id WHERE p.taggable_type = {kind} AND p.taggable_id = {subject_id} AND t.tag_type = {tag_type}"
            )
            .select_as::<(i64,)>()
            .await?;
            let held_ids: std::collections::HashSet<i64> =
                held.iter().map(|row| row.0).collect();
            let fresh_ids: Vec<i64> = wanted_ids
                .iter()
                .copied()
                .filter(|id| !held_ids.contains(id))
                .collect();
            if held_ids.len() + fresh_ids.len() > max_tags {
                return Err(laravel::Error::msg(format!(
                    "the subject would hold {} tags of this type; at most {max_tags} are allowed",
                    held_ids.len() + fresh_ids.len()
                )));
            }
            let rows: Vec<(Option<i64>,)> = db::query!(
                tx,
                "SELECT MAX(p.position) FROM taggables p JOIN tags t ON t.id = p.tag_id WHERE p.taggable_type = {kind} AND p.taggable_id = {subject_id} AND t.tag_type = {tag_type}"
            )
            .select_as::<(Option<i64>,)>()
            .await?;
            let mut position = rows.first().and_then(|row| row.0).unwrap_or(0);
            for tag_id in &fresh_ids {
                position = position.checked_add(1).ok_or_else(|| {
                    laravel::Error::msg("tag positions are exhausted for this subject")
                })?;
                // The unique index settles racing attaches of the
                // same tag: a duplicate pivot is refused by the
                // database rather than stored twice. Position is
                // deliberately not unique, so racing attaches of
                // different tags both land and order ties break by
                // tag id.
                db::query!(
                    tx,
                    "INSERT INTO taggables (tag_id, taggable_type, taggable_id, position, created_at) VALUES ({tag_id}, {kind}, {subject_id}, {position}, {now})"
                )
                .insert()
                .await?;
            }
            Ok(())
        })
        .await?;
        self.tags_for(subject, Some(&tag_type)).await
    }

    /// Detach tags from a subject by name. Names that name no tag,
    /// or a tag the subject does not hold, are ignored: detaching
    /// is idempotent and never creates tags. Returns how many
    /// pivots were removed.
    ///
    /// # Errors
    ///
    /// Fails on an invalid name or type. Nothing is detached on
    /// failure.
    pub async fn detach(
        &self,
        subject: &Subject,
        names: &[&str],
        tag_type: Option<&str>,
    ) -> TagsResult<usize> {
        let tag_type = self.resolve_type(tag_type)?;
        let wanted = self.validate_names(names)?;
        let mut tag_ids = Vec::new();
        for (_, slug) in &wanted {
            if let Some(tag) = store::find_by_slug(&tag_type, slug).await? {
                tag_ids.push(tag.id);
            }
        }
        let (kind, subject_id) = (subject.kind(), subject.id());
        let removed = db::transaction(async |tx| {
            let mut removed = 0_usize;
            for tag_id in &tag_ids {
                removed += db::query!(
                    tx,
                    "DELETE FROM taggables WHERE tag_id = {tag_id} AND taggable_type = {kind} AND taggable_id = {subject_id}"
                )
                .delete()
                .await? as usize;
            }
            Ok(removed)
        })
        .await?;
        Ok(removed)
    }

    /// Detach every tag of one type from a subject. Other types
    /// are untouched. Returns how many pivots were removed.
    ///
    /// # Errors
    ///
    /// Fails on an invalid type.
    pub async fn detach_all(&self, subject: &Subject, tag_type: Option<&str>) -> TagsResult<usize> {
        let tag_type = self.resolve_type(tag_type)?;
        let (kind, subject_id) = (subject.kind(), subject.id());
        let removed = db::query!(
            "DELETE FROM taggables WHERE taggable_type = {kind} AND taggable_id = {subject_id} AND tag_id IN (SELECT id FROM tags WHERE tag_type = {tag_type})"
        )
        .delete()
        .await?;
        Ok(removed as usize)
    }

    /// Replace a subject's tags of one type with exactly `names`,
    /// in the order given (positions renumber from 1). Other types
    /// are untouched. Syncing an empty list clears that type.
    /// Returns the subject's tags of that type after the sync.
    ///
    /// The replacement runs in one transaction, so a failure
    /// mid-sync leaves the previous set in place.
    ///
    /// # Errors
    ///
    /// Fails on an invalid name or type, or when the list passes
    /// the per-subject cap. Nothing changes on failure.
    pub async fn sync(
        &self,
        subject: &Subject,
        names: &[&str],
        tag_type: Option<&str>,
    ) -> TagsResult<Vec<Tag>> {
        let tag_type = self.resolve_type(tag_type)?;
        let wanted = self.validate_names(names)?;
        if wanted.len() > self.max_tags_per_subject {
            return Err(TagsError::TooManyTags {
                given: wanted.len(),
                max: self.max_tags_per_subject,
            });
        }
        let mut tag_ids = Vec::with_capacity(wanted.len());
        for (name, slug) in &wanted {
            tag_ids.push(store::find_or_create(name, slug, &tag_type).await?.id);
        }
        let (kind, subject_id) = (subject.kind(), subject.id());
        let now = laravel::now().timestamp();
        db::transaction(async |tx| {
            db::query!(
                tx,
                "DELETE FROM taggables WHERE taggable_type = {kind} AND taggable_id = {subject_id} AND tag_id IN (SELECT id FROM tags WHERE tag_type = {tag_type})"
            )
            .delete()
            .await?;
            for (index, tag_id) in tag_ids.iter().enumerate() {
                let position = index as i64 + 1;
                db::query!(
                    tx,
                    "INSERT INTO taggables (tag_id, taggable_type, taggable_id, position, created_at) VALUES ({tag_id}, {kind}, {subject_id}, {position}, {now})"
                )
                .insert()
                .await?;
            }
            Ok(())
        })
        .await?;
        self.tags_for(subject, Some(&tag_type)).await
    }

    /// Toggle one tag on a subject: attach it when absent, detach
    /// it when held. Returns whether the subject holds the tag
    /// after the call.
    ///
    /// # Errors
    ///
    /// Fails on an invalid name or type, or when attaching would
    /// pass the per-subject cap.
    pub async fn toggle(
        &self,
        subject: &Subject,
        name: &str,
        tag_type: Option<&str>,
    ) -> TagsResult<bool> {
        if self.has(subject, name, tag_type).await? {
            self.detach(subject, &[name], tag_type).await?;
            Ok(false)
        } else {
            self.attach(subject, &[name], tag_type).await?;
            Ok(true)
        }
    }

    /// A subject's tags. With a type, only that type, in position
    /// order. With `None` here the default type applies, like
    /// every other method; pass `Some("")` for untyped. Use
    /// [`all_tags_for`](Self::all_tags_for) for every type at once.
    ///
    /// # Errors
    ///
    /// Fails on an invalid type.
    pub async fn tags_for(
        &self,
        subject: &Subject,
        tag_type: Option<&str>,
    ) -> TagsResult<Vec<Tag>> {
        let tag_type = self.resolve_type(tag_type)?;
        let (kind, subject_id) = (subject.kind(), subject.id());
        Ok(db::query!(
            "SELECT t.id, t.name, t.slug, t.tag_type, t.order_column, t.created_at, t.updated_at FROM tags t JOIN taggables p ON p.tag_id = t.id WHERE p.taggable_type = {kind} AND p.taggable_id = {subject_id} AND t.tag_type = {tag_type} ORDER BY p.position ASC, t.id ASC"
        )
        .select_as::<Tag>()
        .await?)
    }

    /// A subject's tags across every type, ordered by type, then
    /// position, then tag id.
    pub async fn all_tags_for(&self, subject: &Subject) -> TagsResult<Vec<Tag>> {
        let (kind, subject_id) = (subject.kind(), subject.id());
        Ok(db::query!(
            "SELECT t.id, t.name, t.slug, t.tag_type, t.order_column, t.created_at, t.updated_at FROM tags t JOIN taggables p ON p.tag_id = t.id WHERE p.taggable_type = {kind} AND p.taggable_id = {subject_id} ORDER BY t.tag_type ASC, p.position ASC, t.id ASC"
        )
        .select_as::<Tag>()
        .await?)
    }

    /// Whether a subject holds a tag, by name, in one type. A name
    /// naming no tag is simply not held.
    ///
    /// # Errors
    ///
    /// Fails on an invalid name or type.
    pub async fn has(
        &self,
        subject: &Subject,
        name: &str,
        tag_type: Option<&str>,
    ) -> TagsResult<bool> {
        let tag_type = self.resolve_type(tag_type)?;
        let name = normalize_name(name, self.max_name_chars)?;
        let slug = slugify(&name);
        let Some(tag) = store::find_by_slug(&tag_type, &slug).await? else {
            return Ok(false);
        };
        let (kind, subject_id, tag_id) = (subject.kind(), subject.id(), tag.id);
        let rows: Vec<(i64,)> = db::query!(
            "SELECT COUNT(*) FROM taggables WHERE tag_id = {tag_id} AND taggable_type = {kind} AND taggable_id = {subject_id}"
        )
        .select_as::<(i64,)>()
        .await?;
        Ok(rows.first().is_some_and(|row| row.0 > 0))
    }

    /// How many tags of one type a subject holds.
    ///
    /// # Errors
    ///
    /// Fails on an invalid type.
    pub async fn count_for(&self, subject: &Subject, tag_type: Option<&str>) -> TagsResult<i64> {
        let tag_type = self.resolve_type(tag_type)?;
        let (kind, subject_id) = (subject.kind(), subject.id());
        let rows: Vec<(i64,)> = db::query!(
            "SELECT COUNT(*) FROM taggables p JOIN tags t ON t.id = p.tag_id WHERE p.taggable_type = {kind} AND p.taggable_id = {subject_id} AND t.tag_type = {tag_type}"
        )
        .select_as::<(i64,)>()
        .await?;
        Ok(rows.first().map_or(0, |row| row.0))
    }

    /// One tag by name in one type, when it exists. Never creates.
    ///
    /// # Errors
    ///
    /// Fails on an invalid name or type.
    pub async fn find(&self, name: &str, tag_type: Option<&str>) -> TagsResult<Option<Tag>> {
        let tag_type = self.resolve_type(tag_type)?;
        let name = normalize_name(name, self.max_name_chars)?;
        store::find_by_slug(&tag_type, &slugify(&name)).await
    }

    /// One tag by name in one type, creating it when absent.
    /// Upstream's `findOrCreate`.
    ///
    /// # Errors
    ///
    /// Fails on an invalid name or type.
    pub async fn find_or_create(&self, name: &str, tag_type: Option<&str>) -> TagsResult<Tag> {
        let tag_type = self.resolve_type(tag_type)?;
        let name = normalize_name(name, self.max_name_chars)?;
        store::find_or_create(&name, &slugify(&name), &tag_type).await
    }

    /// Every tag of one type, in display order (`order_column`,
    /// then slug), paged. The limit is clamped to `1..=1000`.
    ///
    /// # Errors
    ///
    /// Fails on an invalid type.
    pub async fn all(
        &self,
        tag_type: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> TagsResult<Vec<Tag>> {
        let tag_type = self.resolve_type(tag_type)?;
        let (limit, offset) = (store::clamp_limit(limit), store::clamp_offset(offset));
        Ok(db::query!(
            "SELECT id, name, slug, tag_type, order_column, created_at, updated_at FROM tags WHERE tag_type = {tag_type} ORDER BY order_column ASC, slug ASC, id ASC LIMIT {limit} OFFSET {offset}"
        )
        .select_as::<Tag>()
        .await?)
    }

    /// Rename a tag. The slug follows the new name, so subjects
    /// keep the tag under its new identity. Renaming into a slug
    /// another tag of the same type already holds is refused:
    /// merge explicitly instead.
    ///
    /// # Errors
    ///
    /// Fails on an invalid name, a missing tag, or a slug
    /// collision in the same type.
    pub async fn rename(&self, id: i64, new_name: &str) -> TagsResult<Tag> {
        let name = normalize_name(new_name, self.max_name_chars)?;
        let slug = slugify(&name);
        let tag = store::find(id)
            .await?
            .ok_or(TagsError::TagNotFound { id })?;
        if let Some(other) = store::find_by_slug(&tag.tag_type, &slug).await? {
            if other.id != id {
                return Err(TagsError::SlugTaken { slug });
            }
        }
        let now = laravel::now().timestamp();
        let updated = db::query!(
            "UPDATE tags SET name = {name}, slug = {slug}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await;
        if let Err(error) = updated {
            // A racing rename or create may have taken the slug
            // between the check and the update; report the
            // collision as the refusal it is.
            if let Some(other) = store::find_by_slug(&tag.tag_type, &slug).await? {
                if other.id != id {
                    return Err(TagsError::SlugTaken { slug });
                }
            }
            return Err(error.into());
        }
        store::find(id).await?.ok_or(TagsError::TagNotFound { id })
    }

    /// Set a tag's display order among its type. Lower first.
    ///
    /// # Errors
    ///
    /// Fails when no tag with this id exists.
    pub async fn set_order(&self, id: i64, order: i64) -> TagsResult<Tag> {
        let now = laravel::now().timestamp();
        let changed = db::query!(
            "UPDATE tags SET order_column = {order}, updated_at = {now} WHERE id = {id}"
        )
        .update()
        .await?;
        if changed == 0 {
            return Err(TagsError::TagNotFound { id });
        }
        store::find(id).await?.ok_or(TagsError::TagNotFound { id })
    }

    /// Delete a tag and every pivot pointing at it, in one
    /// transaction. Returns whether the tag existed.
    pub async fn delete(&self, id: i64) -> TagsResult<bool> {
        let existed = db::transaction(async |tx| {
            db::query!(tx, "DELETE FROM taggables WHERE tag_id = {id}")
                .delete()
                .await?;
            let removed = db::query!(tx, "DELETE FROM tags WHERE id = {id}")
                .delete()
                .await?;
            Ok(removed > 0)
        })
        .await?;
        Ok(existed)
    }

    /// The type a call operates in: the named type, or the
    /// configured default when the call names none.
    pub(crate) fn resolve_type(&self, tag_type: Option<&str>) -> TagsResult<String> {
        normalize_type(tag_type.unwrap_or(&self.default_type))
    }

    /// Validate a batch of names before anything is written:
    /// normalized, deduplicated by slug (first spelling wins), and
    /// bounded, so a hostile list cannot grow work without limit.
    pub(crate) fn validate_names(&self, names: &[&str]) -> TagsResult<Vec<(String, String)>> {
        if names.len() > self.max_tags_per_subject {
            return Err(TagsError::TooManyTags {
                given: names.len(),
                max: self.max_tags_per_subject,
            });
        }
        let mut wanted: Vec<(String, String)> = Vec::with_capacity(names.len());
        for raw in names {
            let name = normalize_name(raw, self.max_name_chars)?;
            let slug = slugify(&name);
            if !wanted.iter().any(|(_, seen)| *seen == slug) {
                wanted.push((name, slug));
            }
        }
        Ok(wanted)
    }
}
