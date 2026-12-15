use laravel::db::Transaction;

/// The `media` table: one row per attached file, polymorphic over the
/// owning model (`model_type` / `model_id`, like Spatie Media Library).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("media", |table| {
            table.id();
            table.string("model_type");
            table.big_integer("model_id");
            table.string("collection_name");
            table.string("name");
            table.string("file_name");
            table.string("mime_type").nullable();
            table.string("disk");
            table.big_integer("size");
            table.text("conversions").nullable();
            table.integer("order_column").default(0);
            table.timestamps();
            table.index(["model_type", "model_id", "collection_name"]);
        })
        .await
}
