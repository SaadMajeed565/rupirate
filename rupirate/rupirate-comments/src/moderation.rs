//! The moderator side: the pending queue and the status state
//! machine. Who counts as a moderator is the application's call;
//! this service assumes the caller already checked, the same way
//! an admin controller checks a role before it runs.

use laravel::db;

use crate::comment::{Comment, CommentStatus};
use crate::error::{CommentsError, CommentsResult};
use crate::store;

/// Moderation operations over stored comments.
#[derive(Debug, Clone, Copy, Default)]
pub struct Moderation;

impl Moderation {
    /// A moderation service. It is stateless; every operation
    /// reads the row it moves.
    pub fn new() -> Self {
        Self
    }

    /// The pending queue, oldest first, paged. The limit is
    /// clamped to `1..=1000`. Soft-deleted comments stay out of
    /// the queue.
    pub async fn queue(&self, limit: i64, offset: i64) -> CommentsResult<Vec<Comment>> {
        self.by_status(CommentStatus::Pending, limit, offset).await
    }

    /// Comments in one status, oldest first, paged, excluding
    /// soft-deleted rows.
    pub async fn by_status(
        &self,
        status: CommentStatus,
        limit: i64,
        offset: i64,
    ) -> CommentsResult<Vec<Comment>> {
        let status = status.as_str();
        let (limit, offset) = (store::clamp_limit(limit), store::clamp_offset(offset));
        Ok(db::query!(
            "SELECT id, commentable_type, commentable_id, author_type, author_id, author_name, parent_id, body, status, depth, approved_at, edited_at, deleted_at, created_at, updated_at FROM comments WHERE status = {status} AND deleted_at IS NULL ORDER BY id ASC LIMIT {limit} OFFSET {offset}"
        )
        .select_as::<Comment>()
        .await?)
    }

    /// How many comments wait in the pending queue.
    pub async fn pending_count(&self) -> CommentsResult<i64> {
        let rows: Vec<(i64,)> = db::query!(
            "SELECT COUNT(*) FROM comments WHERE status = 'pending' AND deleted_at IS NULL"
        )
        .select_as::<(i64,)>()
        .await?;
        Ok(rows.first().map(|row| row.0).unwrap_or(0))
    }

    /// Approve a comment. Returns whether anything changed;
    /// approving an already approved comment is a no-op.
    pub async fn approve(&self, id: i64) -> CommentsResult<bool> {
        self.transition(id, CommentStatus::Approved).await
    }

    /// Reject a comment: turned away, kept for the record.
    pub async fn reject(&self, id: i64) -> CommentsResult<bool> {
        self.transition(id, CommentStatus::Rejected).await
    }

    /// Mark a comment as spam.
    pub async fn mark_spam(&self, id: i64) -> CommentsResult<bool> {
        self.transition(id, CommentStatus::Spam).await
    }

    /// Send a comment back to the pending queue, from approved
    /// (unapprove), rejected, or spam. This is the only way out
    /// of spam: it must pass review again before it can appear.
    pub async fn send_to_review(&self, id: i64) -> CommentsResult<bool> {
        self.transition(id, CommentStatus::Pending).await
    }

    /// Move a comment to a status the state machine allows. See
    /// [`CommentStatus`] for the allowed moves. A soft-deleted
    /// comment must be restored before it can move.
    pub async fn transition(&self, id: i64, to: CommentStatus) -> CommentsResult<bool> {
        let comment = store::find(id)
            .await?
            .ok_or(CommentsError::NotFound { id })?;
        if comment.is_deleted() {
            return Err(CommentsError::AlreadyDeleted { id });
        }
        let from = comment.status().ok_or_else(|| {
            CommentsError::Database(laravel::Error::msg("comment has an unknown status"))
        })?;
        if from == to {
            return Ok(false);
        }
        if !from.can_transition_to(to) {
            return Err(CommentsError::InvalidTransition { from, to });
        }
        let now = laravel::now().timestamp();
        let status = to.as_str();
        let from_status = from.as_str();
        // The status in the WHERE clause makes the move atomic
        // against a racing moderator: if the row moved first,
        // this update matches nothing and reports no change
        // instead of overwriting the other decision.
        let changed = if to == CommentStatus::Approved {
            db::query!(
                "UPDATE comments SET status = {status}, approved_at = {now}, updated_at = {now} WHERE id = {id} AND status = {from_status} AND deleted_at IS NULL"
            )
            .update()
            .await?
        } else if from == CommentStatus::Approved {
            db::query!(
                "UPDATE comments SET status = {status}, approved_at = NULL, updated_at = {now} WHERE id = {id} AND status = {from_status} AND deleted_at IS NULL"
            )
            .update()
            .await?
        } else {
            db::query!(
                "UPDATE comments SET status = {status}, updated_at = {now} WHERE id = {id} AND status = {from_status} AND deleted_at IS NULL"
            )
            .update()
            .await?
        };
        Ok(changed > 0)
    }

    /// Undo a soft delete. The comment returns to whatever status
    /// it held when deleted.
    pub async fn restore(&self, id: i64) -> CommentsResult<Comment> {
        let comment = store::find(id)
            .await?
            .ok_or(CommentsError::NotFound { id })?;
        if !comment.is_deleted() {
            return Err(CommentsError::NotDeleted { id });
        }
        let now = laravel::now().timestamp();
        db::query!("UPDATE comments SET deleted_at = NULL, updated_at = {now} WHERE id = {id}")
            .update()
            .await?;
        store::find(id).await?.ok_or(CommentsError::NotFound { id })
    }

    /// Hard-delete a comment and its reactions. Replies keep
    /// their stored parent id and are promoted to the root in
    /// thread reads. This is the erasure path (a privacy request,
    /// illegal content); ordinary deletion is the soft delete on
    /// [`Comments`](crate::Comments). Returns whether a row was
    /// removed.
    pub async fn purge(&self, id: i64) -> CommentsResult<bool> {
        db::query!("DELETE FROM comment_reactions WHERE comment_id = {id}")
            .delete()
            .await?;
        let removed = db::query!("DELETE FROM comments WHERE id = {id}")
            .delete()
            .await?;
        Ok(removed > 0)
    }
}
