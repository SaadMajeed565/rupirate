use laravel::db::Transaction;

/// The settings table: one row per key, values as JSON text.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("settings", |table| {
            table.id();
            table.string("key").unique();
            table.text("value");
        })
        .await
}
