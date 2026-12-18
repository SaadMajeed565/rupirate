//! Shared row access for the comment services. Every query binds
//! its values; no caller input ever becomes SQL text.

use laravel::db;

use crate::comment::Comment;
use crate::error::CommentsResult;

/// One comment by id, whatever its status, deleted or not.
pub(crate) async fn find(id: i64) -> CommentsResult<Option<Comment>> {
    Ok(db::query!(
        "SELECT id, commentable_type, commentable_id, author_type, author_id, author_name, parent_id, body, status, depth, approved_at, edited_at, deleted_at, created_at, updated_at FROM comments WHERE id = {id}"
    )
    .select_one_as::<Comment>()
    .await?)
}

/// Clamp a caller-supplied page size to `1..=1000`.
pub(crate) fn clamp_limit(limit: i64) -> i64 {
    limit.clamp(1, 1_000)
}

/// Clamp a caller-supplied offset to a sane range.
pub(crate) fn clamp_offset(offset: i64) -> i64 {
    offset.clamp(0, 1_000_000)
}
