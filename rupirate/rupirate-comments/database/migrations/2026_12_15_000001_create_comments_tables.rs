use laravel::db::Transaction;

/// The `comments` and `comment_reactions` tables.
///
/// A comment points polymorphically at what it comments on
/// (`commentable_type` / `commentable_id`) and at its author
/// (`author_type` / `author_id`); a guest comment carries only
/// `author_name`. `parent_id` threads replies, `status` is the
/// moderation state, and `deleted_at` is the soft delete.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("comments", |table| {
            table.id();
            table.string("commentable_type");
            table.big_integer("commentable_id");
            table.string("author_type").nullable();
            table.big_integer("author_id").nullable();
            table.string("author_name").nullable();
            table.big_integer("parent_id").nullable();
            table.text("body");
            table.string("status");
            table.big_integer("depth");
            table.timestamp("approved_at").nullable();
            table.timestamp("edited_at").nullable();
            table.timestamp("deleted_at").nullable();
            table.timestamps();
            table.index(["commentable_type", "commentable_id", "status"]);
            table.index(["parent_id"]);
            table.index(["author_type", "author_id"]);
            table.index(["status", "created_at"]);
        })
        .await?;

    tx.schema()
        .create("comment_reactions", |table| {
            table.id();
            table.big_integer("comment_id");
            table.string("author_type");
            table.big_integer("author_id");
            table.string("reaction");
            table.timestamps();
            // One row per person per reaction per comment, enforced
            // by the database so racing toggles cannot double-count.
            table.unique(["comment_id", "author_type", "author_id", "reaction"]);
            table.index(["comment_id", "reaction"]);
        })
        .await
}
