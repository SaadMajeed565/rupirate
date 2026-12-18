//! Shared row access for the tag services. Every query binds its
//! values; no caller input ever becomes SQL text.

use laravel::db;

use crate::error::TagsResult;
use crate::tag::Tag;

/// One tag by id.
pub(crate) async fn find(id: i64) -> TagsResult<Option<Tag>> {
    Ok(db::query!("SELECT id, name, slug, tag_type, order_column, created_at, updated_at FROM tags WHERE id = {id}")
        .select_one_as::<Tag>()
        .await?)
}

/// One tag by its identity: type and slug.
pub(crate) async fn find_by_slug(tag_type: &str, slug: &str) -> TagsResult<Option<Tag>> {
    Ok(db::query!("SELECT id, name, slug, tag_type, order_column, created_at, updated_at FROM tags WHERE tag_type = {tag_type} AND slug = {slug}")
        .select_one_as::<Tag>()
        .await?)
}

/// Find a tag by identity, creating it when absent. Racing
/// creators are settled by the unique index: the loser re-reads
/// the winner's row instead of failing the caller's attach.
pub(crate) async fn find_or_create(name: &str, slug: &str, tag_type: &str) -> TagsResult<Tag> {
    if let Some(tag) = find_by_slug(tag_type, slug).await? {
        return Ok(tag);
    }
    let now = laravel::now().timestamp();
    let inserted = db::query!(
        "INSERT INTO tags (name, slug, tag_type, order_column, created_at, updated_at) VALUES ({name}, {slug}, {tag_type}, 0, {now}, {now}) RETURNING id"
    )
    .insert_returning_id()
    .await;
    match inserted {
        Ok(Some(id)) => find(id).await?.ok_or_else(|| {
            crate::error::TagsError::Database(laravel::Error::msg(
                "tag row disappeared after insert",
            ))
        }),
        // A concurrent creator won the unique index between the
        // read and the insert. Its row is the tag.
        Ok(None) | Err(_) => find_by_slug(tag_type, slug).await?.ok_or_else(|| {
            crate::error::TagsError::Database(laravel::Error::msg(
                "tag insert failed and no existing tag was found",
            ))
        }),
    }
}

/// Clamp a caller-supplied page size to `1..=1000`.
pub(crate) fn clamp_limit(limit: i64) -> i64 {
    limit.clamp(1, 1_000)
}

/// Clamp a caller-supplied offset to a sane range.
pub(crate) fn clamp_offset(offset: i64) -> i64 {
    offset.clamp(0, 1_000_000)
}
