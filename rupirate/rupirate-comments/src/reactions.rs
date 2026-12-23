//! Reactions on comments: `like`, `heart`, and any other short
//! token your interface offers. One row per person per reaction,
//! toggled on and off.

use laravel::db;

use crate::comment::Author;
use crate::config::CommentsConfig;
use crate::error::{CommentsError, CommentsResult};
use crate::store;

/// Longest reaction name accepted, in characters.
pub const MAX_REACTION_CHARS: usize = 32;

/// Most distinct reactions one author may hold on one comment.
/// Bounds the rows one account can create per comment.
pub const MAX_REACTIONS_PER_AUTHOR: usize = 10;

/// What a toggle did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionOutcome {
    /// The reaction was added.
    Added,
    /// The reaction was already there and is now removed.
    Removed,
}

/// One reaction and how many people hold it on a comment.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ReactionSummary {
    /// The reaction token, such as `like`.
    pub reaction: String,
    /// How many authors hold it.
    pub count: i64,
}

/// The reactions service.
#[derive(Debug, Clone, Copy)]
pub struct Reactions {
    enabled: bool,
}

impl Reactions {
    /// A reactions service, enabled.
    pub fn new() -> Self {
        Self { enabled: true }
    }

    /// Build from the config section, as the provider does.
    pub fn from_config(config: &CommentsConfig) -> Self {
        Self {
            enabled: config.reactions,
        }
    }

    /// Whether reactions are enabled.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Toggle one author's reaction on a visible comment: add it
    /// when absent, remove it when present.
    ///
    /// Only a registered author can react. A guest name proves
    /// nothing, so guest reactions would be one person voting
    /// under a hundred names. The comment must be visible;
    /// reacting to a pending or deleted comment is refused the
    /// same way reading one is.
    pub async fn toggle(
        &self,
        comment_id: i64,
        author: &Author,
        reaction: &str,
    ) -> CommentsResult<ReactionOutcome> {
        let (kind, author_id) = self.registered(author)?;
        let kind = kind.as_str();
        let reaction = validate_reaction(reaction)?;
        let comment = store::find(comment_id)
            .await?
            .filter(|comment| comment.is_visible())
            .ok_or(CommentsError::NotFound { id: comment_id })?;

        let existing: Vec<(i64,)> = db::query!(
            "SELECT id FROM comment_reactions WHERE comment_id = {comment_id} AND author_type = {kind} AND author_id = {author_id} AND reaction = {reaction}"
        )
        .select_as::<(i64,)>()
        .await?;
        if let Some((row_id,)) = existing.first() {
            db::query!("DELETE FROM comment_reactions WHERE id = {row_id}")
                .delete()
                .await?;
            return Ok(ReactionOutcome::Removed);
        }

        let held: Vec<(i64,)> = db::query!(
            "SELECT COUNT(*) FROM comment_reactions WHERE comment_id = {comment_id} AND author_type = {kind} AND author_id = {author_id}"
        )
        .select_as::<(i64,)>()
        .await?;
        if held.first().map(|row| row.0).unwrap_or(0) as usize >= MAX_REACTIONS_PER_AUTHOR {
            return Err(CommentsError::TooManyReactions {
                max: MAX_REACTIONS_PER_AUTHOR,
            });
        }

        let now = laravel::now().timestamp();
        let _ = comment;
        // The unique index is the backstop: two racing toggles
        // that both saw no row cannot both insert. On error,
        // re-check: if the row now exists, the reaction is added
        // (a racing toggle, or this insert committed before a
        // lost connection and the framework retry hit the unique
        // index) — report Added, not a false failure.
        let inserted = db::query!(
            "INSERT INTO comment_reactions (comment_id, author_type, author_id, reaction, created_at, updated_at) VALUES ({comment_id}, {kind}, {author_id}, {reaction}, {now}, {now})"
        )
        .insert()
        .await;
        if let Err(error) = inserted {
            let exists: Vec<(i64,)> = db::query!(
                "SELECT COUNT(*) FROM comment_reactions WHERE comment_id = {comment_id} AND author_type = {kind} AND author_id = {author_id} AND reaction = {reaction}"
            )
            .select_as::<(i64,)>()
            .await?;
            if exists.first().map(|row| row.0).unwrap_or(0) == 0 {
                return Err(error.into());
            }
        }
        Ok(ReactionOutcome::Added)
    }

    /// Remove one author's reaction, if present. Returns whether
    /// a row was removed.
    pub async fn remove(
        &self,
        comment_id: i64,
        author: &Author,
        reaction: &str,
    ) -> CommentsResult<bool> {
        let (kind, author_id) = self.registered(author)?;
        let kind = kind.as_str();
        let reaction = validate_reaction(reaction)?;
        let removed = db::query!(
            "DELETE FROM comment_reactions WHERE comment_id = {comment_id} AND author_type = {kind} AND author_id = {author_id} AND reaction = {reaction}"
        )
        .delete()
        .await?;
        Ok(removed > 0)
    }

    /// Whether one author holds a reaction on a comment.
    pub async fn has(
        &self,
        comment_id: i64,
        author: &Author,
        reaction: &str,
    ) -> CommentsResult<bool> {
        let (kind, author_id) = self.registered(author)?;
        let kind = kind.as_str();
        let reaction = validate_reaction(reaction)?;
        let rows: Vec<(i64,)> = db::query!(
            "SELECT COUNT(*) FROM comment_reactions WHERE comment_id = {comment_id} AND author_type = {kind} AND author_id = {author_id} AND reaction = {reaction}"
        )
        .select_as::<(i64,)>()
        .await?;
        Ok(rows.first().map(|row| row.0).unwrap_or(0) > 0)
    }

    /// Reaction counts on a comment, most-held first, then by
    /// name so the order is stable.
    pub async fn summary(&self, comment_id: i64) -> CommentsResult<Vec<ReactionSummary>> {
        if !self.enabled {
            return Err(CommentsError::ReactionsDisabled);
        }
        // Counts on a pending, rejected, spam, or deleted comment
        // are not public information: refuse like `toggle` does.
        store::find(comment_id)
            .await?
            .filter(|comment| comment.is_visible())
            .ok_or(CommentsError::NotFound { id: comment_id })?;
        let rows: Vec<(String, i64)> = db::query!(
            "SELECT reaction, COUNT(*) FROM comment_reactions WHERE comment_id = {comment_id} GROUP BY reaction ORDER BY COUNT(*) DESC, reaction ASC"
        )
        .select_as::<(String, i64)>()
        .await?;
        Ok(rows
            .into_iter()
            .map(|(reaction, count)| ReactionSummary { reaction, count })
            .collect())
    }

    /// The registered identity behind an author, or the refusal a
    /// guest or a disabled service gets.
    fn registered(&self, author: &Author) -> CommentsResult<(String, i64)> {
        if !self.enabled {
            return Err(CommentsError::ReactionsDisabled);
        }
        author.validate()?;
        match author {
            Author::Registered { kind, id } => Ok((kind.trim().to_owned(), *id)),
            Author::Guest { .. } => Err(CommentsError::GuestsNotAllowed),
        }
    }
}

impl Default for Reactions {
    fn default() -> Self {
        Self::new()
    }
}

/// A reaction is a short lowercase token: letters, digits, `-`,
/// and `_`, starting with a letter. Free-form reaction text would
/// be a second, unmoderated comment channel rendered beside the
/// first.
fn validate_reaction(reaction: &str) -> CommentsResult<&str> {
    let valid = !reaction.is_empty()
        && reaction.chars().count() <= MAX_REACTION_CHARS
        && reaction
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase())
        && reaction
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if valid {
        Ok(reaction)
    } else {
        Err(CommentsError::InvalidReaction)
    }
}
