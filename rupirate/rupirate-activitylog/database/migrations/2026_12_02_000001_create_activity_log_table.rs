use laravel::db::AnyTransaction;

/// The `activity_log` table: one row per logged activity, with the
/// subject and causer stored polymorphically, like Spatie Activitylog.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("activity_log", |table| {
            table.id();
            table.string("log_name").nullable();
            table.text("description");
            table.string("subject_type").nullable();
            table.big_integer("subject_id").nullable();
            table.string("causer_type").nullable();
            table.big_integer("causer_id").nullable();
            table.json("properties").nullable();
            table.string("event").nullable();
            table.string("batch_uuid").nullable();
            table.timestamps();
            table.index(["subject_type", "subject_id"]);
            table.index(["causer_type", "causer_id"]);
            table.index(["log_name"]);
            table.index(["event"]);
            table.index(["batch_uuid"]);
            // `activitylog:clean` deletes by `created_at`, so the cutoff
            // lookup does not scan the whole table.
            table.index(["created_at"]);
        })
        .await
}
