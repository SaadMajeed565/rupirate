//! [`TaggedQuery`], subject lookup by tag: which posts carry any
//! of these tags, which carry all of them. Upstream's
//! `withAnyTags` / `withAllTags` scopes, returning subject ids the
//! application feeds into its own model query.

use std::collections::BTreeSet;

use laravel::db;

use crate::config::TagsConfig;
use crate::error::{TagsError, TagsResult};
use crate::store;
use crate::tags::Tags;

/// The most subject ids one lookup returns. A lookup matching
/// more is a listing page, not a filter; page the application
/// query instead.
pub const MAX_TAGGED_IDS: i64 = 10_000;

/// Subject lookup by tag, for one subject type at a time.
///
/// The subject type is named at construction, from server-side
/// data, so a request can choose tag names but never which model
/// type is being searched.
#[derive(Debug, Clone)]
pub struct TaggedQuery {
    tags: Tags,
    subject_type: String,
}

impl TaggedQuery {
    /// A lookup over subjects of `subject_type`, with the safe
    /// defaults.
    ///
    /// # Errors
    ///
    /// Fails when the subject type is malformed.
    pub fn new(subject_type: impl Into<String>) -> TagsResult<Self> {
        Self::with_tags(subject_type, Tags::new())
    }

    /// A lookup built from the config section, as the provider
    /// does for the default subject type the application names
    /// through [`for_subject_type`](Self::for_subject_type).
    #[must_use]
    pub fn from_config(config: &TagsConfig) -> Self {
        Self {
            tags: Tags::from_config(config),
            subject_type: String::new(),
        }
    }

    /// The same lookup, aimed at a subject type.
    ///
    /// # Errors
    ///
    /// Fails when the subject type is malformed.
    pub fn for_subject_type(&self, subject_type: impl Into<String>) -> TagsResult<Self> {
        Self::with_tags(subject_type, self.tags.clone())
    }

    fn with_tags(subject_type: impl Into<String>, tags: Tags) -> TagsResult<Self> {
        // Reuse the subject validation: a type that could never
        // be tagged can never be searched either.
        let subject = crate::tag::Subject::new(subject_type, 1)?;
        Ok(Self {
            tags,
            subject_type: subject.kind().to_owned(),
        })
    }

    /// Ids of subjects carrying any of `names` in one tag type,
    /// ascending, at most [`MAX_TAGGED_IDS`]. Names naming no tag
    /// match nothing; they are not created.
    ///
    /// # Errors
    ///
    /// Fails on an invalid name or type, and on an empty name
    /// list, which would match nothing and almost certainly means
    /// a caller bug.
    pub async fn ids_with_any(
        &self,
        names: &[&str],
        tag_type: Option<&str>,
    ) -> TagsResult<Vec<i64>> {
        self.require_subject_type()?;
        let tag_ids = self.resolve_tag_ids(names, tag_type).await?;
        let mut ids = BTreeSet::new();
        for tag_id in tag_ids {
            for id in self.subject_ids_for_tag(tag_id).await? {
                ids.insert(id);
                if ids.len() as i64 > MAX_TAGGED_IDS {
                    return Err(TagsError::TooManyResults {
                        max: MAX_TAGGED_IDS as usize,
                    });
                }
            }
        }
        Ok(ids.into_iter().collect())
    }

    /// Ids of subjects carrying every one of `names` in one tag
    /// type, ascending. A name naming no tag makes the answer
    /// empty, because no subject can carry a tag that does not
    /// exist.
    ///
    /// # Errors
    ///
    /// Fails on an invalid name or type, and on an empty name
    /// list.
    pub async fn ids_with_all(
        &self,
        names: &[&str],
        tag_type: Option<&str>,
    ) -> TagsResult<Vec<i64>> {
        self.require_subject_type()?;
        let wanted = self.tags.validate_names(names)?;
        if wanted.is_empty() {
            return Err(TagsError::InvalidName);
        }
        let tag_type = self.tags.resolve_type(tag_type)?;
        let mut tag_ids = Vec::with_capacity(wanted.len());
        for (_, slug) in &wanted {
            match store::find_by_slug(&tag_type, slug).await? {
                Some(tag) => tag_ids.push(tag.id),
                None => return Ok(Vec::new()),
            }
        }
        let mut ids: Option<BTreeSet<i64>> = None;
        for tag_id in tag_ids {
            let found: BTreeSet<i64> = self
                .subject_ids_for_tag(tag_id)
                .await?
                .into_iter()
                .collect();
            ids = Some(match ids {
                None => found,
                Some(current) => current.intersection(&found).copied().collect(),
            });
            if ids.as_ref().is_some_and(BTreeSet::is_empty) {
                break;
            }
        }
        Ok(ids.unwrap_or_default().into_iter().collect())
    }

    /// Ids of subjects carrying at least one tag of one type,
    /// ascending, at most [`MAX_TAGGED_IDS`]. Subtract from your
    /// own listing for an untagged queue; this package does not
    /// know your model table, so it cannot enumerate untagged
    /// rows for you.
    ///
    /// # Errors
    ///
    /// Fails on an invalid type.
    pub async fn ids_tagged(&self, tag_type: Option<&str>) -> TagsResult<Vec<i64>> {
        self.require_subject_type()?;
        let tag_type = self.tags.resolve_type(tag_type)?;
        let kind = &self.subject_type;
        let limit = MAX_TAGGED_IDS + 1;
        let rows: Vec<(i64,)> = db::query!(
            "SELECT DISTINCT p.taggable_id FROM taggables p JOIN tags t ON t.id = p.tag_id WHERE p.taggable_type = {kind} AND t.tag_type = {tag_type} ORDER BY p.taggable_id ASC LIMIT {limit}"
        )
        .select_as::<(i64,)>()
        .await?;
        if rows.len() as i64 > MAX_TAGGED_IDS {
            return Err(TagsError::TooManyResults {
                max: MAX_TAGGED_IDS as usize,
            });
        }
        Ok(rows.into_iter().map(|row| row.0).collect())
    }

    /// How many subjects carry any of `names` in one tag type.
    ///
    /// # Errors
    ///
    /// Fails on an invalid name or type, and on an empty list.
    pub async fn count_with_any(
        &self,
        names: &[&str],
        tag_type: Option<&str>,
    ) -> TagsResult<usize> {
        Ok(self.ids_with_any(names, tag_type).await?.len())
    }

    fn require_subject_type(&self) -> TagsResult<()> {
        if self.subject_type.is_empty() {
            return Err(TagsError::InvalidSubject);
        }
        Ok(())
    }

    async fn resolve_tag_ids(
        &self,
        names: &[&str],
        tag_type: Option<&str>,
    ) -> TagsResult<Vec<i64>> {
        self.require_subject_type()?;
        let wanted = self.tags.validate_names(names)?;
        if wanted.is_empty() {
            return Err(TagsError::InvalidName);
        }
        let tag_type = self.tags.resolve_type(tag_type)?;
        let mut tag_ids = Vec::new();
        for (_, slug) in &wanted {
            if let Some(tag) = store::find_by_slug(&tag_type, slug).await? {
                tag_ids.push(tag.id);
            }
        }
        Ok(tag_ids)
    }

    async fn subject_ids_for_tag(&self, tag_id: i64) -> TagsResult<Vec<i64>> {
        let kind = &self.subject_type;
        let limit = MAX_TAGGED_IDS + 1;
        let rows: Vec<(i64,)> = db::query!(
            "SELECT taggable_id FROM taggables WHERE tag_id = {tag_id} AND taggable_type = {kind} ORDER BY taggable_id ASC LIMIT {limit}"
        )
        .select_as::<(i64,)>()
        .await?;
        Ok(rows.into_iter().map(|row| row.0).collect())
    }
}
