use laravel::db::Transaction;

/// The `health_check_results` table: one row per check per
/// recorded run. Messages arrive already sanitized and truncated;
/// metadata is not stored. Storage is bounded by checks times
/// runs kept, and `health:prune` bounds the history.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("health_check_results", |table| {
            table.id();
            table.big_integer("checked_at");
            table.string("name");
            table.string("status");
            table.string("message").nullable();
            table.big_integer("duration_ms");
            table.timestamps();
            table.index(["name", "checked_at"]);
            table.index(["checked_at"]);
        })
        .await
}
