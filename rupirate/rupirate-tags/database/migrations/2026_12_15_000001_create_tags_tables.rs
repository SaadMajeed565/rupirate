use laravel::db::Transaction;

/// The `tags` and `taggables` tables.
///
/// A tag's identity is `(tag_type, slug)`, unique in the database
/// so racing creators cannot store one tag twice. `tag_type` is
/// the empty string for untyped tags, never NULL, because NULLs do
/// not collide in a unique index and the untyped namespace would
/// leak duplicates. `taggables` is the polymorphic pivot: a tag,
/// a subject type and id, and the tag's position on that subject.
/// Its unique index settles racing attaches of the same tag.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("tags", |table| {
            table.id();
            table.string("name");
            table.string("slug");
            table.string("tag_type");
            table.big_integer("order_column");
            table.timestamps();
            table.unique(["tag_type", "slug"]);
            table.index(["tag_type", "order_column", "slug"]);
        })
        .await?;

    tx.schema()
        .create("taggables", |table| {
            table.big_integer("tag_id");
            table.string("taggable_type");
            table.big_integer("taggable_id");
            table.big_integer("position");
            table.timestamp("created_at");
            table.unique(["tag_id", "taggable_type", "taggable_id"]);
            table.index(["taggable_type", "taggable_id", "position"]);
            table.index(["tag_id"]);
        })
        .await
}
