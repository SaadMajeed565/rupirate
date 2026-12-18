//! [`TagTypes`], the namespace side: which types exist, how much
//! each holds, and retiring or renaming a whole namespace. Kept
//! apart from [`Tags`](crate::Tags) so the per-subject service
//! stays one concept.

use laravel::db;

use crate::config::TagsConfig;
use crate::error::TagsResult;
use crate::tag::{normalize_type, Tag};
use crate::tags::Tags;

/// One tag type and how much it holds.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TagTypeSummary {
    /// The type namespace; empty is the untyped namespace.
    pub tag_type: String,
    /// How many tags exist in the type.
    pub tags: i64,
    /// How many pivots point at tags of the type.
    pub attachments: i64,
}

/// The tag-types service: list namespaces, count them, rename or
/// delete a whole namespace.
#[derive(Debug, Clone)]
pub struct TagTypes {
    tags: Tags,
}

impl Default for TagTypes {
    fn default() -> Self {
        Self::new()
    }
}

impl TagTypes {
    /// A service with the safe defaults.
    #[must_use]
    pub fn new() -> Self {
        Self { tags: Tags::new() }
    }

    /// Build from the config section, as the provider does.
    #[must_use]
    pub fn from_config(config: &TagsConfig) -> Self {
        Self {
            tags: Tags::from_config(config),
        }
    }

    /// Every type that holds at least one tag, with its tag and
    /// attachment counts, ordered by type name. The untyped
    /// namespace appears as the empty string.
    pub async fn list(&self) -> TagsResult<Vec<TagTypeSummary>> {
        let rows: Vec<(String, i64, i64)> = db::query!(
            "SELECT t.tag_type, COUNT(DISTINCT t.id), COUNT(p.tag_id) FROM tags t LEFT JOIN taggables p ON p.tag_id = t.id GROUP BY t.tag_type ORDER BY t.tag_type ASC"
        )
        .select_as::<(String, i64, i64)>()
        .await?;
        Ok(rows
            .into_iter()
            .map(|(tag_type, tags, attachments)| TagTypeSummary {
                tag_type,
                tags,
                attachments,
            })
            .collect())
    }

    /// How many tags exist in one type. `None` means the
    /// configured default type.
    ///
    /// # Errors
    ///
    /// Fails on an invalid type.
    pub async fn count(&self, tag_type: Option<&str>) -> TagsResult<i64> {
        let tag_type = self.tags.resolve_type(tag_type)?;
        let rows: Vec<(i64,)> = db::query!("SELECT COUNT(*) FROM tags WHERE tag_type = {tag_type}")
            .select_as::<(i64,)>()
            .await?;
        Ok(rows.first().map_or(0, |row| row.0))
    }

    /// Every tag of one type in display order, paged. The same
    /// read as [`Tags::all`], here for namespace screens.
    ///
    /// # Errors
    ///
    /// Fails on an invalid type.
    pub async fn tags(
        &self,
        tag_type: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> TagsResult<Vec<Tag>> {
        self.tags.all(tag_type, limit, offset).await
    }

    /// Rename a whole namespace: every tag of `from` becomes a tag
    /// of `to`, pivots included. Refused when a slug exists in
    /// both types, because the rename would collide two tags into
    /// one identity; merge those tags first. Returns how many
    /// tags moved.
    ///
    /// # Errors
    ///
    /// Fails on an invalid type, or on a slug collision between
    /// the two types. Nothing moves on failure.
    pub async fn rename_type(&self, from: &str, to: &str) -> TagsResult<usize> {
        let from = normalize_type(from)?;
        let to = normalize_type(to)?;
        if from == to {
            return Ok(0);
        }
        let collisions: Vec<(String,)> = db::query!(
            "SELECT a.slug FROM tags a JOIN tags b ON b.slug = a.slug AND b.tag_type = {to} WHERE a.tag_type = {from} ORDER BY a.slug ASC LIMIT 1"
        )
        .select_as::<(String,)>()
        .await?;
        if let Some((slug,)) = collisions.into_iter().next() {
            return Err(crate::error::TagsError::SlugTaken { slug });
        }
        let now = laravel::now().timestamp();
        let moved = db::query!(
            "UPDATE tags SET tag_type = {to}, updated_at = {now} WHERE tag_type = {from}"
        )
        .update()
        .await?;
        Ok(moved as usize)
    }

    /// Delete a whole namespace: its tags and every pivot pointing
    /// at them, in one transaction. Returns how many tags were
    /// deleted.
    ///
    /// # Errors
    ///
    /// Fails on an invalid type.
    pub async fn delete_type(&self, tag_type: &str) -> TagsResult<usize> {
        let tag_type = normalize_type(tag_type)?;
        let deleted = db::transaction(async |tx| {
            db::query!(
                tx,
                "DELETE FROM taggables WHERE tag_id IN (SELECT id FROM tags WHERE tag_type = {tag_type})"
            )
            .delete()
            .await?;
            let removed =
                db::query!(tx, "DELETE FROM tags WHERE tag_type = {tag_type}")
                    .delete()
                    .await?;
            Ok(removed as usize)
        })
        .await?;
        Ok(deleted)
    }
}
