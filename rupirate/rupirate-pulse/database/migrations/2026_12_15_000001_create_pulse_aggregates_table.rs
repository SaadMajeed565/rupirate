use laravel::db::Transaction;

/// The `pulse_aggregates` table: one row per minute bucket,
/// signal kind, and sanitized key, incremented at flush time.
/// Aggregating at write time keeps storage bounded by distinct
/// keys times minutes kept, never by requests served.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("pulse_aggregates", |table| {
            table.id();
            table.big_integer("bucket_start");
            table.string("kind");
            table.string("entry_key");
            table.big_integer("count");
            table.big_integer("total_duration_ms");
            table.big_integer("max_duration_ms");
            table.timestamps();
            table.unique(["bucket_start", "kind", "entry_key"]);
            table.index(["bucket_start"]);
            table.index(["kind", "bucket_start"]);
        })
        .await
}
